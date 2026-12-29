//! Runs rules on random inputs and compares both sides.
//!
//! This finds mistakes in rules. It proves nothing, so a rule that passes is
//! still unproved.
use std::{
    collections::BTreeMap,
    fmt::{self, Display, Formatter},
};

use isa_abi::elf::{ByteOrder, Formula};
use isa_spec::{
    bit::BitPattern,
    evaluator::{PcConvention, PreparedInstruction, ReadState, State, evaluate_with_endianness},
    instruction_semantics::{Expr, constant},
    isa_specification::{ArchitecturalRegister, DecodeIndex},
    machine::{Endianness, word_to_bits},
    semantic_matching::{BitWord, MachineState},
    syntax::OperandKind,
};
use model::{TargetModel, Write};
use rand::{RngExt, SeedableRng, rngs::StdRng};

use crate::{
    Action, Node, Operand, Place, PoolValue, RESULT, Rule, Step,
    check::pool_address,
    number::Constants,
    operation::{Meaning, Operation},
    registers::{Assignment, Registers},
    select::{allows, operand_value},
};

/// How many random inputs to try for each one that a rule applies to.
const ATTEMPTS: usize = 5000;

/// Why a run gave no result.
enum Stop {
    /// The rule does not apply to these inputs.
    Skip(String),
    Mistake(String),
}

impl From<String> for Stop {
    fn from(mistake: String) -> Self {
        Self::Mistake(mistake)
    }
}

/// Runs a rule on `runs` inputs. The error describes the first difference.
pub fn test(model: &TargetModel, rule: &Rule, runs: usize) -> Result<(), String> {
    let registers = Registers::new(model, rule)?;
    let decoder = model.machine.isa.decode_index();
    let mut rng = StdRng::seed_from_u64(1);
    for _ in 0..runs {
        let mut skips = 0;
        loop {
            let assignment = registers.assign(&mut rng)?;
            let run = Run::new(model, &decoder, rule, assignment, &mut rng);
            let Err(stop) = run.run() else { break };
            match stop {
                Stop::Mistake(mistake) => return Err(mistake),
                Stop::Skip(reason) if skips == ATTEMPTS => {
                    return Err(format!("it applied to none of {ATTEMPTS} inputs: {reason}"));
                }
                Stop::Skip(_) => skips += 1,
            }
        }
    }
    Ok(())
}

/// A 32-bit number, often one that is easy to get wrong.
pub(crate) fn random_word(rng: &mut StdRng) -> u32 {
    let word: u32 = rng.random();
    match rng.random_range(0..8) {
        0 => [0, 1, 2, u32::MAX, 1 << 31, (1 << 31) - 1][rng.random_range(0..6)],
        1..=3 => (word as i32 >> rng.random_range(0..32)) as u32,
        4 => word >> rng.random_range(0..32),
        5 => word << rng.random_range(0..32),
        _ => word,
    }
}

/// One choice of registers, constants and addresses.
struct Run<'r> {
    model: &'r TargetModel<'r>,
    decoder: &'r DecodeIndex<'r>,
    rule: &'r Rule,
    assignment: Assignment,
    constants: Constants,
    /// Of symbols and labels.
    addresses: BTreeMap<String, u32>,
    /// Address of the first instruction.
    start: u32,
    before: MachineState,
    /// For the contents of memory.
    rng: StdRng,
}

impl<'r> Run<'r> {
    fn new(
        model: &'r TargetModel<'r>,
        decoder: &'r DecodeIndex<'r>,
        rule: &'r Rule,
        assignment: Assignment,
        rng: &mut StdRng,
    ) -> Self {
        let machine = model.machine;
        let mut before = MachineState::default();
        for register in &machine.isa.registers {
            let constant = model.abi.registers.constant(*register);
            let value = constant.unwrap_or_else(|| match register.width {
                32 => random_word(rng),
                _ => rng.random::<bool>().into(),
            });
            set(&mut before, *register, value);
        }
        let aligned = |value: u32, alignment: u32| value / alignment * alignment;
        let sp = aligned(rng.random(), model.abi.stack_alignment);
        set(&mut before, machine.isa.sp.register, sp);

        let step = machine.instruction_alignment;
        // Some branches only reach low addresses.
        let start = aligned(rng.random::<u32>() >> rng.random_range(1..16), step);
        let mut constants = Constants::new();
        let mut addresses = BTreeMap::new();
        rule.pattern.visit(&mut |node| match node {
            Node::Constant(name) => {
                constants.insert(name.clone(), (random_word(rng) as i32).into());
            }
            Node::Symbol(name) => {
                addresses.insert(name.clone(), random_word(rng));
            }
            Node::Label(name) => {
                let distance = rng.random::<i32>() >> rng.random_range(4..30);
                let distance = (distance as u32).wrapping_mul(step);
                addresses.insert(name.clone(), start.wrapping_add(distance));
            }
            _ => {}
        });
        Self {
            model,
            decoder,
            rule,
            assignment,
            constants,
            addresses,
            start,
            before,
            rng: StdRng::seed_from_u64(rng.random()),
        }
    }

    fn run(mut self) -> Result<(), Stop> {
        let rule = self.rule;
        if !self.rule.applies(self.model, &self.constants)? {
            return Err(Stop::Skip("the condition or an operand's range".into()));
        }
        // Evaluating the pattern also creates the memory that it uses. An
        // instruction that uses other memory fails.
        let pattern = self.evaluate(&rule.pattern)?;
        let (actual, changed) = match &rule.action {
            Action::Rewrite(node) => (self.evaluate(node)?, vec![]),
            Action::Select(steps) => self.execute(steps, &pattern)?,
        };
        if actual != pattern || !changed.is_empty() {
            let changed = changed.join(", ");
            let changed = match &*changed {
                "" => String::new(),
                _ => format!(", and it changed {changed}"),
            };
            return Err(Stop::Mistake(format!(
                "it gives {actual} instead of {pattern}{changed}, for {}",
                self.inputs()
            )));
        }
        Ok(())
    }

    /// The operands, for an error message.
    fn inputs(&self) -> String {
        let mut inputs = vec![];
        self.rule.pattern.visit(&mut |node| {
            let input = match node {
                Node::Register(name) => {
                    let register = self.assignment[name];
                    let value = get(&self.before, register);
                    let role = self.model.abi.registers.get(register);
                    format!("${name} = {value:#x} in {}", role.map_or("?", |r| &r.name))
                }
                Node::Constant(name) => format!("#{name} = {:#x}", self.constants[name] as u32),
                Node::Symbol(name) | Node::Label(name) => {
                    format!("@{name} = {:#x}", self.addresses[name])
                }
                _ => return,
            };
            if !inputs.contains(&input) {
                inputs.push(input);
            }
        });
        inputs.push(format!("code at {:#x}", self.start));
        inputs.join(", ")
    }

    fn evaluate(&mut self, node: &Node) -> Result<Outcome, Stop> {
        let Node::Operation(operation, operands) = node else {
            return Ok(Outcome::Value(match node {
                Node::Register(name) => get(&self.before, self.assignment[name]),
                Node::Fixed(register) => get(&self.before, *register),
                Node::Constant(name) => self.constants[name] as u32,
                Node::Number(number) => number.evaluate(&self.constants)? as u32,
                Node::Symbol(name) | Node::Label(name) => self.addresses[name],
                Node::Operation(..) => unreachable!("handled above"),
            }));
        };
        let mut values = vec![];
        for operand in operands {
            let Outcome::Value(value) = self.evaluate(operand)? else {
                unreachable!("only operations with a value are operands");
            };
            values.push(value);
        }
        let expressions = values.iter().map(|value| constant((*value).into(), 32));
        let expressions: Vec<_> = expressions.collect();
        if self.calculate(&operation.is_defined(&expressions))? == 0 {
            let name = operation.name();
            return Err(Stop::Skip(format!("`{name}` has no defined result")));
        }
        if let Operation::Load { bits, .. } | Operation::Store(bits) = operation {
            self.create_memory(values[0], bits / 8);
        }
        Ok(match operation.meaning(&expressions) {
            Meaning::Value(value) => Outcome::Value(self.calculate(&value)?),
            Meaning::Branch(condition) => Outcome::Branch(self.calculate(&condition)? != 0),
            Meaning::Store { address, value } => Outcome::Store {
                address: self.calculate(&address)?,
                bytes: value.expr_width().expect("a store has a width") / 8,
                value: self.calculate(&value)?,
            },
        })
    }

    fn calculate(&self, expression: &Expr) -> Result<u32, Stop> {
        let endianness = self.model.machine.data_endianness;
        let value = evaluate_with_endianness(expression, &self.before, endianness);
        Ok(value.map_err(|e| e.to_string())?.value as u32)
    }

    /// Gives random contents to bytes that do not exist yet.
    fn create_memory(&mut self, address: u32, bytes: u8) {
        for offset in 0..bytes {
            let address = address.wrapping_add(offset.into());
            let byte = BitWord::new(self.rng.random::<u8>().into(), 8);
            let memory = &mut self.before.memory;
            memory.entry((address.into(), 8)).or_insert(byte);
        }
    }

    /// Runs the instructions. Returns what they did in the terms of the
    /// pattern, and everything else that they changed.
    fn execute(
        &mut self,
        steps: &[Step],
        pattern: &Outcome,
    ) -> Result<(Outcome, Vec<String>), Stop> {
        let machine = self.model.machine;
        let pc = machine.isa.pc;
        let mut own = self.start;
        let words: Vec<_> = steps
            .iter()
            .map(|step| {
                let word = self.encode(step, own)?;
                own = own.wrapping_add(self.model.instructions[step.form].size.into());
                Ok(word)
            })
            .collect::<Result<_, Stop>>()?;

        let mut state = self.before.clone();
        let mut may_change = vec![pc];
        let mut own = self.start;
        let mut target = None;
        // The address after the last instruction and its delay slots.
        let mut end = own;
        for (step, word) in steps.iter().zip(words) {
            let form = &self.model.syntax.forms[step.form];
            let facts = &self.model.instructions[step.form];
            // LLVM copies an input whose output is in another register. An output
            // can be in the register of another one's input.
            let mut copies = vec![];
            for operand in &step.operands {
                let Operand::Register {
                    input,
                    output: Some(output),
                } = operand
                else {
                    continue;
                };
                let output = self.register(output);
                may_change.push(output);
                if let Some(input) = input {
                    copies.push((output, get(&state, self.register(input))));
                }
            }
            for (output, value) in copies {
                set(&mut state, output, value);
            }
            let written = facts.implicit.iter();
            let written = written.filter(|(_, access)| access.write != Write::Never);
            may_change.extend(written.map(|(register, _)| *register));

            // A linker can turn the instruction into one of another form.
            let bits = word_to_bits(word.into(), form.pattern.len());
            let decoded = self.decoder.decode(&bits).ok_or_else(|| {
                let name = &form.form.name;
                format!(
                    "`{name}`: {word:#x} is not an instruction, for {}",
                    self.inputs()
                )
            })?;
            let prepared = PreparedInstruction::for_machine(&decoded, machine);
            let prepared = prepared.map_err(|e| e.to_string())?;
            set(&mut state, pc, own);
            let convention = PcConvention {
                read_offset: machine.pc_read_offset,
                instruction_bytes: facts.size.into(),
            };
            let text = || format!("`{}` for {}", form.form.name, self.inputs());
            // The inputs are some for which the pattern is defined.
            let undefined = convention.undefined(&prepared, &state);
            if let Some(reason) = undefined.map_err(|e| format!("{}: {e}", text()))? {
                let mistake = format!("the manual does not define {} if {reason}", text());
                return Err(Stop::Mistake(mistake));
            }
            target = convention
                .step(&prepared, &mut state)
                .map_err(|e| format!("{}: {e}", text()))?;
            own = own.wrapping_add(facts.size.into());
            // Some branches write the address after their delay slots when they
            // are not taken.
            let slot = self.model.instructions[self.model.idioms.nop.form].size;
            let after = u32::from(facts.delay_slots) * u32::from(slot);
            end = own.wrapping_add(after);
            target = target.filter(|target| *target != end.into());
        }

        let stored = |address: u32, bytes: u16| {
            let read = isa_spec::instruction_semantics::read_memory(
                constant(address.into(), 32),
                8 * bytes,
            );
            let endianness = machine.data_endianness;
            let value = evaluate_with_endianness(&read, &state, endianness);
            value.expect("the bytes exist").value as u32
        };
        let mut memory = self.before.memory.clone();
        let outcome = match pattern {
            Outcome::Value(_) => {
                let into = self.rule.into;
                let register = into.unwrap_or_else(|| self.assignment[RESULT]);
                may_change.push(register);
                Outcome::Value(get(&state, register))
            }
            Outcome::Store { address, bytes, .. } => {
                for offset in 0..*bytes {
                    let address = (address.wrapping_add(offset.into()).into(), 8);
                    memory.insert(address, state.memory[&address]);
                }
                Outcome::Store {
                    address: *address,
                    bytes: *bytes,
                    value: stored(*address, *bytes),
                }
            }
            Outcome::Branch(_) => {
                let label = self.addresses.values().next();
                let label = label.expect("a branch has only a label");
                if end == *label {
                    return Err(Stop::Skip("the label is the next instruction".into()));
                }
                if target.is_some_and(|target| target != u128::from(*label)) {
                    let target = target.unwrap_or_default();
                    let mistake = format!("it goes to {target:#x} for {}", self.inputs());
                    return Err(Stop::Mistake(mistake));
                }
                Outcome::Branch(target.is_some())
            }
        };
        let registers = machine.isa.registers.iter();
        let changed = registers.filter(|register| {
            !may_change.contains(register)
                && get(&state, **register) != get(&self.before, **register)
        });
        let name = |register: &ArchitecturalRegister| {
            let role = self.model.abi.registers.get(*register);
            role.map_or("?".into(), |role| role.name.clone())
        };
        let mut changed: Vec<_> = changed.map(name).collect();
        if memory != state.memory {
            changed.push("other memory".into());
        }
        Ok((outcome, changed))
    }

    fn register(&self, place: &Place) -> ArchitecturalRegister {
        match place {
            Place::Virtual(name) => self.assignment[name],
            Place::Fixed(register) => *register,
        }
    }

    /// The instruction at address `own`. Places pool entries in memory.
    fn encode(&mut self, step: &Step, own: u32) -> Result<u64, Stop> {
        let form = &self.model.syntax.forms[step.form];
        let facts = &self.model.instructions[step.form];
        let mut values = vec![];
        let mut relocated = vec![];
        for (index, operand) in step.operands.iter().enumerate() {
            values.push(match operand {
                Operand::Register { .. } => {
                    let place = operand.register();
                    let register = self.register(place.expect("rules are checked before"));
                    let mut named = facts.operands[index].registers.iter();
                    let named = named.find(|(_, r)| *r == register);
                    named.expect("the class has only such registers").0
                }
                Operand::Number(_) | Operand::Named(_) => {
                    let constants = &self.constants;
                    let value = operand_value(self.model, step.form, index, operand, constants)?;
                    value.expect("the rule applies to these constants")
                }
                Operand::Symbol { operator, symbol } => {
                    relocated.push((index, operator.as_deref(), self.addresses[symbol]));
                    self.placeholder(step, index)?
                }
                Operand::Pool(value) => {
                    let value = match value {
                        PoolValue::Number(number) => number.evaluate(&self.constants)? as u32,
                        PoolValue::Symbol(symbol) => self.addresses[symbol],
                    };
                    self.place_in_pool(step, index, own, value)?
                }
            });
        }
        let word = form.encode(&values).map_err(Stop::Mistake)?;
        let word = relocated
            .into_iter()
            .try_fold(word, |word, (index, operator, address)| {
                self.relocate(step.form, index, operator, address, own, word)
            })?;
        Ok(word)
    }

    /// A value for an operand that a relocation will replace. Some forms do not
    /// allow 0.
    fn placeholder(&self, step: &Step, operand: usize) -> Result<i64, String> {
        let resolved = &self.model.syntax.forms[step.form].operands[operand];
        let ones = (1 << resolved.bits.len()) - 1;
        let values = [resolved.decode(0)?, resolved.decode(ones)?];
        let mut values = values.into_iter();
        let allowed = |value: &i64| allows(self.model, step.form, &[(operand, *value)]) == Ok(true);
        values
            .find(allowed)
            .ok_or_else(|| "no placeholder for a symbol".into())
    }

    /// Fills an operand with an address as the assembler or linker does.
    fn relocate(
        &self,
        form: usize,
        operand: usize,
        operator: Option<&str>,
        address: u32,
        own: u32,
        word: u64,
    ) -> Result<u64, Stop> {
        let machine = self.model.machine;
        let mut indexes = self.model.instructions[form].operands[operand]
            .relocations
            .iter();
        let all = &self.model.abi.elf.relocations;
        let found = indexes.find(|&&index| all[index].operator.as_deref() == operator);
        let relocation = &all[*found.expect("rules are checked before")];
        // The distance that fields of zero stand for, which the compiler
        // subtracts in the relocation's addend.
        let offset = match self.model.syntax.forms[form].operands[operand].operand.kind {
            OperandKind::PcRelative { offset } => offset,
            _ => 0,
        };
        let value = match relocation.formula {
            Formula::Absolute => i64::from(address),
            Formula::PcRelative => i64::from(address.wrapping_sub(own) as i32) - i64::from(offset),
            Formula::SameAsHighPart => {
                return Err(Stop::Mistake(
                    "a rule cannot use the address of a high part".into(),
                ));
            }
        };
        let order = machine.instruction_endianness;
        let width = self.model.syntax.forms[form].pattern.len();
        let bytes = order.bytes_from_bits(&word_to_bits(word.into(), width));
        let mut bytes = bytes.expect("an instruction has whole bytes");
        let endianness = match relocation.byte_order {
            ByteOrder::Data => machine.data_endianness,
            ByteOrder::Instruction => order,
        };
        let applied = relocation.apply(value, endianness, &mut bytes);
        applied.map_err(|e| Stop::Skip(format!("{}: {e}", relocation.name)))?;
        Ok(BitPattern::new(order.bits_from_bytes(&bytes)).to_int() as u64)
    }

    /// Stores a value where a random operand value points, and returns that.
    fn place_in_pool(
        &mut self,
        step: &Step,
        operand: usize,
        own: u32,
        value: u32,
    ) -> Result<i64, Stop> {
        let machine = self.model.machine;
        let resolved = &self.model.syntax.forms[step.form].operands[operand];
        let address = pool_address(self.model, step.form, operand);
        let constant = address.expect("rules are checked before");
        let mask = (1u64 << resolved.bits.len()) - 1;
        let number = resolved.decode(self.rng.random::<u64>() & mask);
        let number = number.map_err(Stop::Skip)?;
        let base = own.wrapping_add(machine.pc_read_offset);
        let address = base
            .wrapping_add(number as u32)
            .wrapping_add(constant as u32);
        if !address.is_multiple_of(4) {
            return Err(Stop::Skip("the pool is not aligned".into()));
        }
        self.create_memory(address, 4);
        let bytes = match machine.data_endianness {
            Endianness::Little => value.to_le_bytes(),
            Endianness::Big => value.to_be_bytes(),
        };
        for (offset, byte) in (0..).zip(bytes) {
            let place = (address.wrapping_add(offset).into(), 8);
            self.before
                .memory
                .insert(place, BitWord::new(byte.into(), 8));
        }
        Ok(number)
    }
}

/// What one side of a rule does.
#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    Value(u32),
    Store {
        address: u32,
        bytes: u16,
        value: u32,
    },
    /// Whether it is taken.
    Branch(bool),
}

impl Display for Outcome {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        match self {
            Self::Value(value) => write!(f, "{value:#x}"),
            Self::Store {
                address,
                bytes,
                value,
            } => {
                write!(f, "{value:#x} in {bytes} bytes at {address:#x}")
            }
            Self::Branch(true) => f.write_str("a jump"),
            Self::Branch(false) => f.write_str("no jump"),
        }
    }
}

fn selector(register: ArchitecturalRegister) -> BitWord {
    BitWord::new(register.identifier.into(), register.identifier_width.into())
}

fn set(state: &mut MachineState, register: ArchitecturalRegister, value: u32) {
    let value = BitWord::new(value.into(), register.width.into());
    state.write_register(selector(register), value);
}

fn get(state: &MachineState, register: ArchitecturalRegister) -> u32 {
    let value = state.read_register(selector(register));
    value.expect("every register has a value").value as u32
}
