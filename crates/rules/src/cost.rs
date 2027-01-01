//! What a rule costs: the numbers that decide which of several correct rules the compiler
//! takes, and their order.
use std::cmp::Reverse;

use isa_spec::{
    evaluator::{Fault, PreparedInstruction, ReadState},
    instruction_semantics::Expr,
    isa_specification::{ArchitecturalRegister, DecodeIndex},
    machine::{Endianness, word_to_bits},
    semantic_matching::BitWord,
};
use model::{TargetModel, Write, places::selector};
use rand::{SeedableRng, rngs::StdRng};

use crate::{
    Operand, PoolValue, Rule, Step,
    number::Constants,
    refuse_combines,
    registers::{Assignment, Registers},
    select::{operand_value, placeholder},
    test::{SEED, register},
};

/// What instructions cost. This is the only place that says how these numbers are added and
/// compared: field by field, and the least one is best. All have 32 bits, as in the compiler,
/// so that both refuse the same sums.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Cost {
    /// See [`Rule::cost`].
    pub cycles: u32,
    /// See [`Rule::overwritten`].
    pub overwritten: u32,
    /// See [`Registers::additional`].
    pub registers: u32,
    /// See [`Rule::bytes_with_words`].
    pub bytes: u32,
    /// How many flags change. A flag is a register with one bit.
    pub flags: u32,
}

impl Cost {
    /// None if one of the numbers is too large. Without this check, the sum could be small
    /// and win.
    pub fn checked_add(self, other: Self) -> Option<Self> {
        Some(Self {
            cycles: self.cycles.checked_add(other.cycles)?,
            overwritten: self.overwritten.checked_add(other.overwritten)?,
            registers: self.registers.checked_add(other.registers)?,
            bytes: self.bytes.checked_add(other.bytes)?,
            flags: self.flags.checked_add(other.flags)?,
        })
    }

    /// Whether replacing instructions with this cost by these is worthwhile for a `combine`
    /// rule. Only the cycles count, and then the bytes. The other numbers do not, so this
    /// is not the order between two rules for the same operation.
    pub fn is_cheaper_step(self, before: Self) -> bool {
        (self.cycles, self.bytes) < (before.cycles, before.bytes)
    }
}

/// The numbers of a rule, or of a way to write a whole expression that starts with it,
/// compared like [`Cost`]. docs/instruction-selection.md explains the order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct RuleCost {
    /// Of the rule, or of all instructions of the way together. The cost of a rewrite is that
    /// of its result, which is not known here. So it is 0 for the rule alone.
    pub cost: Cost,
    /// How many operations, constants and symbols of the program the rule replaces.
    pub covered: Reverse<usize>,
    /// How many of its operands and results are a certain number or register, or the same
    /// register again.
    pub fixed: Reverse<usize>,
}

impl RuleCost {
    /// The way that starts with this rule, if everything else that it needs costs this much:
    /// its operands, or the result of a rewrite. None if the sum is too large.
    pub fn with(&self, others: Cost) -> Option<Self> {
        Some(Self {
            cost: self.cost.checked_add(others)?,
            ..*self
        })
    }
}

/// The state before an instruction, as far as the rule alone decides it.
struct Known<'a> {
    model: &'a TargetModel<'a>,
    values: Vec<(ArchitecturalRegister, BitWord)>,
    /// The word near the code that the instruction loads.
    pool: Option<u32>,
}

impl Known<'_> {
    fn get(&self, register: ArchitecturalRegister) -> Option<BitWord> {
        let known = self.values.iter().find(|(known, _)| *known == register);
        known.map(|(_, value)| *value)
    }

    fn set(&mut self, register: ArchitecturalRegister, value: Option<BitWord>) {
        self.values.retain(|(known, _)| *known != register);
        self.values.extend(value.map(|value| (register, value)));
    }

    fn find(&self, wanted: BitWord) -> Result<ArchitecturalRegister, Fault> {
        let mut registers = self.model.machine.isa.registers.iter();
        let found = registers.find(|register| selector(**register) == wanted);
        found.copied().ok_or(Fault::Unmapped)
    }
}

impl ReadState for Known<'_> {
    fn read_register(&self, selector: BitWord) -> Result<BitWord, Fault> {
        let pc = self.model.machine.isa.pc;
        // The address of a word near the code is not real, so any PC does.
        if self.pool.is_some() && selector == self::selector(pc) {
            return Ok(BitWord::new(0, pc.width.into()));
        }
        self.get(self.find(selector)?).ok_or(Fault::Unmapped)
    }

    fn register_width(&self, selector: BitWord) -> Result<u16, Fault> {
        Ok(self.find(selector)?.width.into())
    }

    fn read_byte(&self, address: u128) -> Result<u8, Fault> {
        let word = self.pool.ok_or(Fault::Unmapped)?;
        let bytes = match self.model.machine.data_endianness {
            Endianness::Little => word.to_le_bytes(),
            Endianness::Big => word.to_be_bytes(),
        };
        Ok(bytes[(address % 4) as usize])
    }

    fn check_store(&self, _: u128) -> Result<(), Fault> {
        Err(Fault::Unmapped)
    }

    fn check_access(&self, address: u128, _: u16) -> Result<(), Fault> {
        match address.is_multiple_of(4) {
            true => Ok(()),
            false => Err(Fault::Unmapped),
        }
    }
}

/// The word of an instruction. Only the registers and the numbers that do not
/// depend on the program are the real ones.
fn encode(model: &TargetModel, step: &Step, registers: &Assignment) -> Result<u64, String> {
    let mut values = vec![];
    for (index, operand) in step.operands.iter().enumerate() {
        let named = &model.instructions[step.form].operands[index].registers;
        let value = match operand {
            Operand::Register { .. } => {
                let place = operand.register().expect("rules are checked before");
                let register = register(registers, place);
                let named = named.iter().find(|(_, r)| *r == register);
                Some(named.expect("the class has only such registers").0)
            }
            Operand::Number(number) | Operand::Named(number) if !number.has_constants() => {
                operand_value(model, step.form, index, operand, &Constants::new())?
            }
            _ => None,
        };
        values.push(value.map_or_else(|| placeholder(model, step, index), Ok)?);
    }
    model.syntax.forms[step.form].encode(&values)
}

/// The fewest cycles that an instruction of this form can cost, whatever its operands
/// and the registers are. It can be less than the real number, but never more.
pub fn least_cycles(model: &TargetModel, form: usize) -> u32 {
    // Without a table, every instruction costs 1.
    let Some(table) = model.machine.costs.first() else {
        return 1;
    };
    let resolved = &model.syntax.forms[form];
    let (name, form) = (&resolved.instruction.name, &resolved.form.name);
    let with_form = format!("{name}/{form}");
    let named = |wanted: &str| {
        let mut rows = table.rows.iter();
        rows.find(|(names, _)| names.iter().any(|name| name == wanted))
    };
    let cost = named(&with_form).or_else(|| named(name));
    cost.map_or(0, |(_, cost)| least(&cost.cycles))
}

fn least(cycles: &Expr) -> u32 {
    match cycles {
        Expr::Const { value, .. } => *value as u32,
        // A field decides, such as the one that makes a multiplication add.
        Expr::Select {
            when_true,
            when_false,
            ..
        } => least(when_true).min(least(when_false)),
        _ => 0,
    }
}

impl Rule {
    /// The same for a rule. It takes much less time than [`Self::cost`].
    pub fn least_cycles(&self, model: &TargetModel) -> u32 {
        let steps = self.steps().iter();
        steps.map(|step| least_cycles(model, step.form)).sum()
    }

    /// The cycles of its instructions on the default processor, without delay slots.
    /// A rewrite has no instructions, so it is 0. A `combine` has none either, but nothing
    /// may compare it with other rules yet, so it is an error.
    ///
    /// If an instruction has a condition, its higher cost counts. If its cost
    /// depends on a value in a register, the real value counts if the rule itself
    /// calculates it from numbers. Otherwise the typical one does, also for a
    /// constant of the program such as `#c`.
    pub fn cost(&self, model: &TargetModel) -> Result<u32, String> {
        self.cost_with(model, &model.machine.isa.decode_index())
    }

    /// The same for many rules, which share the index. Making it takes long.
    pub fn cost_with(&self, model: &TargetModel, decoder: &DecodeIndex) -> Result<u32, String> {
        refuse_combines([self])?;
        let mut rng = StdRng::seed_from_u64(SEED);
        let registers = Registers::new(model, self)?.assign(&mut rng)?;
        let mut known = Known {
            model,
            values: vec![],
            pool: None,
        };
        let mut cycles = 0;
        for step in self.steps() {
            let bits = model.syntax.forms[step.form].pattern.len();
            let word = encode(model, step, &registers)?;
            let decoded = decoder.decode(&word_to_bits(word.into(), bits));
            let decoded = decoded.ok_or("one of its instructions cannot be decoded")?;
            let prepared = PreparedInstruction::for_machine(&decoded, model.machine);
            let prepared = prepared.map_err(|error| error.to_string())?;

            // The compiler copies old values to the registers of the results first. All
            // are read before the first copy, because a result can be in the register
            // of another old value.
            let (mut copies, mut changed) = (vec![], vec![]);
            for operand in &step.operands {
                let Operand::Register { input, output } = operand else {
                    continue;
                };
                let place = operand.register().expect("rules are checked before");
                if let Some(input) = input {
                    let value = known.get(register(&registers, input));
                    copies.push((register(&registers, place), value));
                }
                changed.extend(output.as_ref().map(|output| register(&registers, output)));
            }
            for (register, value) in copies {
                known.set(register, value);
            }
            let implicit = model.instructions[step.form].implicit.iter();
            let written = implicit.filter(|(_, access)| access.write != Write::Never);
            changed.extend(written.map(|(register, _)| *register));

            let expected = prepared.expected_cycles(&known);
            cycles += expected.map_err(|error| error.to_string())?;

            // If it needs an unknown value, nothing is known about its results.
            let mut is_known = true;
            for operand in &step.operands {
                match operand {
                    Operand::Pool(PoolValue::Number(number)) if !number.has_constants() => {
                        known.pool = Some(number.evaluate(&Constants::new())? as u32);
                    }
                    Operand::Number(number) | Operand::Named(number) => {
                        is_known &= !number.has_constants();
                    }
                    Operand::Pool(_) | Operand::Symbol { .. } => is_known = false,
                    Operand::Register { .. } => {}
                }
            }
            let writes = is_known.then(|| prepared.writes(&known).ok()).flatten();
            known.pool = None;
            for register in changed {
                let Some(writes) = &writes else {
                    known.set(register, None);
                    continue;
                };
                // With a false condition, the old value stays.
                let mut writes = writes.registers().iter();
                if let Some((_, value)) = writes.find(|(r, _)| *r == selector(register)) {
                    known.set(register, Some(*value));
                }
            }
        }
        Ok(cycles)
    }
}
