//! Runs single instructions on a few inputs, and compares the results with those of
//! many patterns at once. The random tester does the same for one rule, more
//! carefully, but takes too long for millions of them.
use std::{cell::RefCell, collections::HashMap};

use isa_spec::{
    evaluator::{
        EvalError, Fault, PreparedInstruction, ReadState, WriteSet, evaluate_with_endianness,
    },
    instruction_semantics::{Expr, constant},
    isa_specification::{ArchitecturalRegister, DecodeIndex},
    machine::word_to_bits,
    semantic_matching::BitWord,
    syntax::OperandKind,
};
use model::{TargetModel, places::selector};
use rules::{
    Node, Operand, Place, RESULT, Step,
    number::{Constants, Number},
    operation::Meaning,
    select::operand_value,
    test::is_mistake_of_rule,
    tree::{Access, Side, Source, describe},
};

use crate::{
    code::{byte, bytes},
    instructions::{Choice, label},
    numbers::named_numbers,
    pattern::{CONSTANTS, Pattern, REGISTERS, Shape},
};

/// Values of the pattern's registers. Every operation is defined for most of them.
/// Addresses are aligned in some, and small second operands are distances.
pub const SAMPLES: [[u32; REGISTERS.len()]; 16] = [
    [0x8234_5678, 7, 5, 0x0bad_cafe],
    [0x1234_5678, 0x9abc_def0, 0x7654_3210, 0xfedc_ba98],
    [0x0000_1000, 0xffff_8081, 9, 0x1111_2222],
    [0xffff_fff0, 3, 2, 3],
    [0x7fff_fffc, 0x7fff_fffe, 40, 0x8000_0001],
    [0x8000_0000, 0x0000_001f, 1, 0x7fff_ffff],
    [5, 5, 16, 77],
    [0x00ff_ff84, 0x8000_0004, 0xffff_ffff, 0],
    [0, 12, 20, 0x5555_5555],
    [0xffff_ffff, 1, 31, 4],
    [1, 0, 32, 0x9999_9999],
    [0, 0, 0, 1],
    [0x0001_8004, 24, 8, 0xaaaa_5555],
    [0xdead_beef, 0xffff_ffff, 0x8000_0000, 0x0123_4567],
    [0xffff_fffe, 2, 0xffff_fffe, 0x1357_9bdf],
    [2, 0xffff_fffe, 2, 0x0246_8ace],
];

/// Bits of a number in an instruction, as far as it has so many.
pub const FIELDS: [u64; SAMPLES.len()] = [
    5,
    0x5a5a_5a5a,
    1,
    12,
    31,
    0x1234_5678,
    2,
    0,
    0x8765_4321,
    8,
    u64::MAX,
    16,
    0x0f0f_1337,
    24,
    30,
    0x7fff_ffff_ffff_ffff,
];

/// How many of the samples choose the number in the instruction, from `FIELDS`. The
/// others choose the constant, from `DISTANCES`.
const CHOSEN_FIELDS: usize = SAMPLES.len();

/// Constants for which shifts are defined, whatever the instruction makes of them.
/// These are all of them, see [`Pattern::has_distance`].
const DISTANCES: u32 = 32;

/// Where the instruction is.
pub const ADDRESS: u32 = 0x0010_0000;

/// What an instruction or a pattern does.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Outcome {
    Value(u32),
    /// Every byte with its address, sorted.
    Store(Vec<(u32, u8)>),
    Branch(bool),
}

/// What a pattern does for one input.
#[derive(Clone)]
pub enum Expected {
    Outcome(Outcome),
    /// An instruction must not do anything undefined, but can give any result.
    AnyResult,
    /// An instruction may do anything.
    Anything,
}

/// Registers with values, and memory with contents that depend only on the address.
#[derive(Clone, Default)]
pub struct World {
    registers: Vec<(ArchitecturalRegister, u32)>,
    /// The selectors of those to which an instruction gives a value that the ISA does not
    /// say. Whoever wants the value must look here first.
    unknown: RefCell<Vec<BitWord>>,
}

impl World {
    fn set(&mut self, register: ArchitecturalRegister, value: u32) {
        match self.registers.iter_mut().find(|(r, _)| *r == register) {
            Some((_, old)) => *old = value,
            None => self.registers.push((register, value)),
        }
    }

    fn find(&self, name: BitWord) -> Result<(ArchitecturalRegister, u32), Fault> {
        let mut registers = self.registers.iter();
        let found = registers.find(|(register, _)| selector(*register) == name);
        found.copied().ok_or(Fault::Unmapped)
    }
}

impl ReadState for World {
    fn read_register(&self, selector: BitWord) -> Result<BitWord, Fault> {
        let (register, value) = self.find(selector)?;
        Ok(BitWord::new(value.into(), register.width.into()))
    }

    fn register_width(&self, selector: BitWord) -> Result<u16, Fault> {
        Ok(self.find(selector)?.0.width.into())
    }

    fn unknown_value(&self, selector: BitWord) -> Result<BitWord, Fault> {
        self.unknown.borrow_mut().push(selector);
        self.read_register(selector)
    }

    fn read_byte(&self, address: u128) -> Result<u8, Fault> {
        Ok(byte(address as u32))
    }

    fn check_store(&self, _address: u128) -> Result<(), Fault> {
        Ok(())
    }
}

/// The leaves of a pattern for one input.
pub struct Leaves<'t> {
    pub model: &'t TargetModel<'t>,
    pub registers: &'t [u32],
    pub constants: &'t [u32],
    pub symbol: u32,
}

impl Leaves<'_> {
    fn calculate(&self, expression: &Expr) -> Result<u128, EvalError> {
        let endianness = self.model.machine.data_endianness;
        let value = evaluate_with_endianness(expression, &World::default(), endianness)?;
        Ok(value.value)
    }
}

impl Source for Leaves<'_> {
    type Error = EvalError;

    fn leaf(&mut self, leaf: &Node) -> Result<Expr, EvalError> {
        let find = |names: &[&str], name: &str| {
            let index = names.iter().position(|known| *known == name);
            index.expect("patterns only use these names")
        };
        let value = match leaf {
            Node::Register(name) => self.registers[find(&REGISTERS, name)],
            Node::Constant(name) => self.constants[find(&CONSTANTS, name)],
            Node::Number(Number::Literal(number)) => *number as u32,
            // Nothing is calculated from the label itself.
            Node::Label(_) => 0,
            Node::Symbol(_) => self.symbol,
            _ => unreachable!("patterns with other leaves are not run"),
        };
        Ok(constant(value.into(), 32))
    }

    fn access(&mut self, _access: &Access) -> Result<(), EvalError> {
        Ok(())
    }

    fn shorten(&mut self, value: Expr) -> Result<Expr, EvalError> {
        let width = value.expr_width().expect("operations have correct widths");
        Ok(constant(self.calculate(&value)?, width))
    }
}

/// A register of its own for each operand, with its number in the operand.
/// `None` if there are too few.
pub fn assign(
    model: &TargetModel,
    step: &Step,
) -> Option<Vec<Option<(i64, ArchitecturalRegister)>>> {
    let facts = &model.instructions[step.form].operands;
    let mut used = vec![];
    let operands = step.operands.iter().zip(facts);
    let assigned = operands.map(|(operand, facts)| {
        let Some(place) = operand.register() else {
            return Some(None);
        };
        let mut named = facts.registers.iter().copied();
        let found = named.find(|(_, register)| match place {
            Place::Fixed(fixed) => register == fixed,
            Place::Virtual(_) => model.is_allocatable(*register) && !used.contains(register),
        })?;
        used.push(found.1);
        Some(Some(found))
    });
    assigned.collect()
}

pub struct Trials<'m> {
    model: &'m TargetModel<'m>,
    decoder: DecodeIndex<'m>,
    /// What each pattern of a shape does, by the number of the sample and the
    /// constants.
    expected: HashMap<(Shape, usize, Vec<u32>), Vec<Expected>>,
    /// Instructions of the last form, by their bits.
    prepared: HashMap<u64, Option<PreparedInstruction>>,
    form: usize,
}

impl<'m> Trials<'m> {
    pub fn new(model: &'m TargetModel<'m>) -> Self {
        Self {
            model,
            decoder: model.machine.isa.decode_index(),
            expected: HashMap::new(),
            prepared: HashMap::new(),
            form: 0,
        }
    }

    /// The patterns for which the instruction does not do something else. They must be
    /// all of this shape, in the same order each time.
    pub fn possible<'p>(
        &mut self,
        shape: Shape,
        chosen: &[&Choice],
        step: &Step,
        condition: Option<&Number>,
        patterns: &[(usize, &'p Pattern)],
    ) -> Vec<(usize, &'p Pattern)> {
        let form = step.form;
        if form != self.form {
            self.prepared.clear();
            self.form = form;
        }
        let Some(registers) = assign(self.model, step) else {
            return patterns.to_vec();
        };
        let mut is_possible = vec![true; patterns.len()];
        let mut is_compared = vec![false; patterns.len()];
        // Without constants, the other samples would be the same again.
        let count = match shape.constants {
            0 => CHOSEN_FIELDS,
            _ => CHOSEN_FIELDS + DISTANCES as usize,
        };
        for sample in 0..count {
            let Some(constants) = self.constants(shape, chosen, form, sample) else {
                continue;
            };
            let values = values(sample, &constants);
            let Some(word) = self.encode(step, &registers, condition, &constants, sample) else {
                continue;
            };
            let Ok(actual) = self.run(step, &registers, word, &values) else {
                // The evaluator cannot say what it does.
                return patterns.to_vec();
            };
            let model = self.model;
            // LLVM leaves out a shift by 0, and nearly every instruction can do it.
            let is_nonzero = constants.first() != Some(&0);
            let key = (shape, sample, constants);
            let expected = self.expected.entry(key).or_insert_with_key(|key| {
                let all = patterns.iter().map(|(_, pattern)| {
                    let leaves = Leaves {
                        model,
                        registers: &values,
                        constants: &key.2,
                        // Rules with a symbol are not tried here.
                        symbol: 0,
                    };
                    expected(&pattern.node, leaves)
                });
                all.collect()
            });
            let states = is_possible.iter_mut().zip(&mut is_compared);
            for ((is_possible, is_compared), expected) in states.zip(expected) {
                *is_compared |= is_nonzero && matches!(expected, Expected::Outcome(_));
                *is_possible &= match (&actual, expected) {
                    (_, Expected::Anything) => true,
                    (None, _) => false,
                    (Some(_), Expected::AnyResult) => true,
                    (Some(actual), Expected::Outcome(expected)) => actual == expected,
                };
            }
            if !is_possible.contains(&true) {
                break;
            }
        }
        let states = is_possible.into_iter().zip(is_compared);
        let possible = patterns.iter().zip(states).filter(|(pattern, state)| {
            let ((_, pattern), (is_possible, is_compared)) = (pattern, *state);
            // If no distance but 0 has a result, the rule is useless.
            is_possible && (is_compared || !pattern.has_distance)
        });
        possible.map(|(pattern, _)| *pattern).collect()
    }

    /// The constants for a sample, chosen so that the instruction can hold them.
    fn constants(
        &self,
        shape: Shape,
        chosen: &[&Choice],
        form: usize,
        sample: usize,
    ) -> Option<Vec<u32>> {
        if let Some(first) = sample.checked_sub(CHOSEN_FIELDS) {
            // The others are small, because some operations need a small sum.
            let others = (1..shape.constants).map(|index| (first + index) % 7 + 1);
            let all = [first].into_iter().chain(others);
            return Some(all.map(|distance| distance as u32).collect());
        }
        let mut constants = vec![None; shape.constants];
        let operands = &self.model.syntax.forms[form].operands;
        for (choice, operand) in chosen.iter().zip(operands) {
            let Some((index, template)) = &choice.template else {
                continue;
            };
            let field = FIELDS[(sample + 3 * index) % FIELDS.len()];
            let mut value = operand
                .decode(field & ((1 << operand.bits.len()) - 1))
                .ok()?;
            if matches!(operand.operand.kind, OperandKind::Names(_)) {
                let prefix = &self.model.syntax.syntax.immediate_prefix;
                let mut numbers = named_numbers(operand, prefix);
                value = numbers.find(|(known, _)| *known == value)?.1;
            }
            let noise = SAMPLES[sample][0];
            constants[*index].get_or_insert(template.constant_for(value, noise));
        }
        constants.into_iter().collect()
    }

    /// The bits of the instruction, or `None` if the rule does not apply.
    fn encode(
        &self,
        step: &Step,
        registers: &[Option<(i64, ArchitecturalRegister)>],
        condition: Option<&Number>,
        constants: &[u32],
        sample: usize,
    ) -> Option<u64> {
        let signed = constants.iter().map(|value| i64::from(*value as i32));
        let names = CONSTANTS.map(str::to_owned).into_iter();
        let constants: Constants = names.zip(signed).collect();
        if condition.is_some_and(|condition| condition.evaluate(&constants) == Ok(0)) {
            return None;
        }
        let form = &self.model.syntax.forms[step.form];
        let operands = step.operands.iter().zip(registers).enumerate();
        let values = operands.map(|(index, (operand, register))| match operand {
            Operand::Register { .. } => register.map(|(value, _)| value),
            Operand::Symbol { .. } => {
                let operand = &form.operands[index];
                // Far enough to be no address near the instruction.
                let field = 0x11 + sample as u64;
                operand.decode(field & ((1 << operand.bits.len()) - 1)).ok()
            }
            _ => operand_value(self.model, step.form, index, operand, &constants).ok()?,
        });
        form.encode(&values.collect::<Option<Vec<_>>>()?).ok()
    }

    /// What the instruction does, or `None` if it does something undefined. An error
    /// means that nobody knows.
    fn run(
        &mut self,
        step: &Step,
        registers: &[Option<(i64, ArchitecturalRegister)>],
        word: u64,
        values: &[u32],
    ) -> Result<Option<Outcome>, ()> {
        let machine = self.model.machine;
        let form = &self.model.syntax.forms[step.form];
        let decoder = &self.decoder;
        let prepared = self.prepared.entry(word).or_insert_with(|| {
            let decoded = decoder.decode(&word_to_bits(word.into(), form.pattern.len()))?;
            PreparedInstruction::for_machine(&decoded, machine).ok()
        });
        let prepared = prepared.as_ref().ok_or(())?;

        let mut world = World::default();
        for register in &machine.isa.registers {
            let known = self.model.abi.registers.constant(*register);
            // Different everywhere, so that nothing looks right by chance.
            let other = 0x3000_0001u32.wrapping_mul(u32::from(register.identifier) + 3);
            let mask = u32::MAX >> (32 - u32::from(register.width.min(32)));
            world.set(*register, known.unwrap_or(other) & mask);
        }
        for (operand, register) in step.operands.iter().zip(registers) {
            let (Operand::Register { input, .. }, Some((_, register))) = (operand, register) else {
                continue;
            };
            match input {
                Some(Place::Virtual(name)) => {
                    let index = REGISTERS.iter().position(|known| known == name);
                    let index = index.expect("patterns only use these names");
                    world.set(*register, values[index]);
                }
                // If it is also written, the old value is copied to the output's register.
                Some(Place::Fixed(fixed)) => {
                    if let Some(known) = self.model.abi.registers.constant(*fixed) {
                        world.set(*register, known);
                    }
                }
                None => {}
            }
        }
        world.set(machine.isa.pc, ADDRESS.wrapping_add(machine.pc_read_offset));

        let writes: WriteSet = match prepared.writes(&world) {
            Ok(writes) if writes.undefined().is_some() => return Ok(None),
            Ok(writes) => writes,
            Err(error) if is_mistake_of_rule(&error) => return Ok(None),
            Err(_) => return Err(()),
        };
        let facts = &self.model.instructions[step.form];
        if let Some(target) = label(facts) {
            let value = form.operands[target].extract(word);
            let value = form.operands[target].decode(value).map_err(|_| ())?;
            let goes_to = match facts.transfer.as_ref().map(|t| &t.target) {
                Some(model::Destination::Label(_)) => ADDRESS.wrapping_add(value as u32),
                _ => value as u32,
            };
            let is_taken = writes.pc() == Some(goes_to.into());
            return Ok(Some(Outcome::Branch(is_taken)));
        }
        if !writes.memory().is_empty() {
            let bytes = writes.memory().iter();
            let mut bytes: Vec<_> = bytes.map(|(a, byte)| (*a as u32, *byte)).collect();
            bytes.sort_unstable();
            return Ok(Some(Outcome::Store(bytes)));
        }
        let mut operands = step.operands.iter().zip(registers);
        let result = operands.find_map(|(operand, register)| match operand.register() {
            Some(Place::Virtual(name)) if name == RESULT => *register,
            _ => None,
        });
        let Some((_, result)) = result else {
            // A store that did not happen.
            return Ok(Some(Outcome::Store(vec![])));
        };
        let selector = selector(result);
        // No value to compare. The solver decides about such a rule.
        if world.unknown.borrow().contains(&selector) {
            return Err(());
        }
        let mut written = writes.registers().iter();
        let value = match written.find(|(register, _)| *register == selector) {
            Some((_, value)) => value.value as u32,
            None => world.find(selector).map_err(|_| ())?.1,
        };
        Ok(Some(Outcome::Value(value)))
    }
}

/// The values of the pattern's registers for a sample.
pub fn values(sample: usize, constants: &[u32]) -> [u32; REGISTERS.len()] {
    let mut values = SAMPLES[sample % SAMPLES.len()];
    // Comparisons differ only close to the constant.
    if let Some(constant) = constants.first()
        && let Some(distance) = [1, 0, u32::MAX].get(sample % 5)
    {
        values[0] = constant.wrapping_add(*distance);
    }
    values
}

/// What a pattern does.
pub fn expected(node: &Node, mut leaves: Leaves) -> Expected {
    let calculate = |leaves: &Leaves, value: &Expr| {
        leaves
            .calculate(value)
            .expect("patterns can always be calculated")
    };
    let is_strict = leaves.model.machine.strict_alignment;
    let tree = describe(node, Side::Pattern, is_strict, &mut leaves);
    let tree = tree.expect("patterns can always be calculated");
    if calculate(&leaves, &tree.has_behavior) == 0 {
        return Expected::Anything;
    }
    if calculate(&leaves, &tree.has_result) == 0 {
        return Expected::AnyResult;
    }
    Expected::Outcome(match &tree.meaning {
        Meaning::Value(value) => Outcome::Value(calculate(&leaves, value) as u32),
        Meaning::Branch(condition) => Outcome::Branch(calculate(&leaves, condition) != 0),
        Meaning::Store { address, value } => {
            let count = usize::from(value.expr_width().expect("a store has a width") / 8);
            let address = calculate(&leaves, address) as u32;
            let value = calculate(&leaves, value);
            let endianness = leaves.model.machine.data_endianness;
            let bytes = bytes(address, value as u64, count, endianness);
            let mut bytes: Vec<_> = bytes.collect();
            bytes.sort_unstable();
            Outcome::Store(bytes)
        }
    })
}
