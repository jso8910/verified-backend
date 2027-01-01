//! Makes rules with two instructions, and leaves out those that are wrong for a few
//! inputs.
//!
//! There are far too many pairs to look at each one. So every first instruction runs
//! once for each input. Those with the same results form a group, and the groups a
//! tree: one level for each input, and one branch for each result. Every second
//! instruction then goes down the tree as long as it still does the same as some
//! pattern. `docs/search.md` has the numbers.
//!
//! As with single instructions, nothing here decides that a rule is right, and it
//! must only never leave out a right one that it can write.
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, HashMap},
    hash::{DefaultHasher, Hash, Hasher},
    mem,
    ops::Range,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

use isa_abi::elf::Formula;
use isa_spec::{
    evaluator::evaluate, instruction_semantics::constant, isa_specification::ArchitecturalRegister,
    syntax::OperandKind,
};
use model::{Destination, TargetModel, Write, sequence::Semantics};
use rand::{RngExt, SeedableRng, rngs::StdRng};
use rules::{
    Action, Node, Operand, Place, PoolValue, RESULT, Refusals, Rule, Step,
    cost::least_cycles,
    number::{Constants, Number},
    select::operand_value,
};

use crate::{
    code::{Code, LANES, Memory},
    instructions::{
        BETWEEN, Choice, Name, Names, Position, choices, has_result, implicit_reads, kind, label,
        needed, pool,
    },
    judge::{Judging, Quality, least_quality, quality, tried},
    numbers::all_of,
    parallel::in_parallel,
    pattern::{CONSTANTS, Kind, Pattern, REGISTERS, Shape, by_shape},
    progress::{Looked, Progress},
    trial::{ADDRESS, Expected, Leaves, Outcome, SAMPLES, World, expected, values},
};

/// One bit for each pattern of a shape.
type Patterns = u128;

/// What the search did, in numbers that do not depend on the computer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Effort {
    /// Ways to fill the operands of a first and of a second instruction.
    pub first: usize,
    pub second: usize,
    /// How often a second instruction ran.
    pub runs: usize,
    /// Pairs that apply to none of the constants that are tried, only to a shift by 0, or only
    /// where the pattern has no defined result.
    pub never_applied: usize,
}

/// The values of a pattern's leaves for one input.
pub struct Sample {
    pub registers: [u32; REGISTERS.len()],
    pub constants: Vec<u32>,
    pub symbol: u32,
}

pub fn samples(shape: Shape) -> Vec<Sample> {
    if shape.constants == 0 {
        let all = SAMPLES.iter().map(|registers| Sample {
            registers: *registers,
            constants: vec![],
            symbol: registers[0] ^ registers[3],
        });
        return all.collect();
    }
    let mut constants = tried(shape.constants);
    // Nearly every instruction can hold these. The sooner a sample applies, the sooner
    // it leaves out groups.
    let early = [8, 3, 17, 1, 31];
    constants.sort_by_key(|all| {
        early
            .iter()
            .position(|v| *v == all[0])
            .unwrap_or(early.len())
    });
    let all = constants.into_iter().enumerate();
    all.map(|(index, constants)| Sample {
        registers: values(index, &constants),
        constants,
        symbol: 0,
    })
    .collect()
}

/// Each pattern is compared with about this many inputs that say something.
///
/// A pair that applies to only a few of the constants would be compared with only a few,
/// and so would one for a pattern that seldom has a defined result. Lanai has thousands
/// of wrong pairs for each multiplication, division and bit field that agree by chance,
/// and the prover needs up to two seconds for each. ARM has millions of wrong pairs that
/// do the same as a comparison for 16 inputs.
const ENOUGH: usize = 128;

/// How often the same constants can come again.
const ROUNDS: usize = 2 * (SAMPLES.len() - 1);

/// The samples of a shape, and more if it has no constants: then nothing but the
/// registers can make them differ, and [`SAMPLES`] are too few.
fn enough_samples(shape: Shape) -> Vec<Sample> {
    let mut all = samples(shape);
    if shape.constants == 0 {
        let more = (ENOUGH - all.len()) as u64;
        all.extend((0..more).map(|seed| Sample {
            registers: any_registers(seed),
            constants: vec![],
            symbol: any_registers(seed)[0],
        }));
    }
    all
}

/// Different registers for each seed, always the same ones. Comparisons differ close to
/// certain numbers and for equal operands, and distances and sizes are small.
fn any_registers(seed: u64) -> [u32; REGISTERS.len()] {
    let mut random = StdRng::seed_from_u64(seed);
    let mut registers = [0; REGISTERS.len()];
    for place in 0..registers.len() {
        registers[place] = match random.random_range(0..8) {
            0 => random.random_range(0..3u32).wrapping_sub(1),
            1 | 2 => SAMPLES[random.random_range(0..SAMPLES.len())][random.random_range(0..4)],
            3 => random.random_range(0..40),
            4 => registers[random.random_range(0..=place)],
            5 => random.random::<u32>() >> random.random_range(0..32),
            _ => random.random(),
        };
    }
    registers
}

/// The same constants again, each time with other registers. What is in an operand
/// depends only on the constants and on the place of the sample, so [`Filled`] and
/// [`Ready::applies`] stay the same.
fn more_samples(samples: &[Sample]) -> Vec<Vec<Sample>> {
    let again = |registers: &dyn Fn(usize, &Sample) -> [u32; REGISTERS.len()]| {
        let all = samples.iter().enumerate();
        all.map(|(index, sample)| Sample {
            registers: registers(index, sample),
            constants: sample.constants.clone(),
            symbol: sample.symbol,
        })
        .collect::<Vec<_>>()
    };
    let rounds = (1..=ROUNDS / 2).flat_map(|round| {
        let others = again(&|index, sample| values(index + round, &sample.constants));
        // A register can be the distance of a shift or the size of a bit field. Then
        // there is seldom a result, unless it is small. Any of them can be: here, each
        // bit of the round chooses whether one is.
        let small = again(&|index, _| {
            let index = index + round;
            let mut registers = SAMPLES[index % SAMPLES.len()];
            for (place, register) in registers.iter_mut().enumerate() {
                if round >> place & 1 == 1 {
                    *register = (index * (2 * place + 5) % 32) as u32;
                }
            }
            registers
        });
        [others, small]
    });
    if samples.iter().all(|sample| sample.constants.is_empty()) {
        // The registers above would be the same ones again.
        let rounds = (1..=ROUNDS)
            .map(|round| again(&|index, _| any_registers((round * samples.len() + index) as u64)));
        return rounds.collect();
    }
    rounds.collect()
}

/// What an instruction or a pattern does, as one number. Two different stores could
/// have the same one, which only keeps a pair that is wrong.
fn key(outcome: &Outcome) -> u64 {
    match outcome {
        Outcome::Value(value) => (*value).into(),
        Outcome::Branch(is_taken) => (*is_taken).into(),
        Outcome::Store(_) => {
            let mut hasher = DefaultHasher::new();
            outcome.hash(&mut hasher);
            hasher.finish()
        }
    }
}

/// What all patterns of a shape do for one input.
#[derive(Default)]
struct Wanted {
    outcomes: HashMap<u64, Patterns>,
    /// A bit for the lowest bits of each outcome, because most are not there.
    filter: [u64; 16],
    /// Any result is right, but not undefined behavior.
    any_result: Patterns,
    /// Everything is right.
    anything: Patterns,
    /// Those for which a right result says something.
    compared: Patterns,
}

fn filter_bit(key: u64) -> (usize, u64) {
    let mixed = key.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 54;
    (mixed as usize / 64, 1 << (mixed % 64))
}

impl Wanted {
    fn new(model: &TargetModel, patterns: &[(usize, &Pattern)], sample: &Sample) -> Self {
        let mut wanted = Self::default();
        for (bit, (_, pattern)) in patterns.iter().enumerate() {
            let bit = 1 << bit;
            let leaves = Leaves {
                model,
                registers: &sample.registers,
                constants: &sample.constants,
                symbol: sample.symbol,
            };
            match expected(&pattern.node, leaves) {
                Expected::Outcome(outcome) => {
                    let key = key(&outcome);
                    *wanted.outcomes.entry(key).or_default() |= bit;
                    let (index, filter) = filter_bit(key);
                    wanted.filter[index] |= filter;
                    // LLVM leaves out a shift by 0, and nearly every instruction can
                    // do it.
                    if !pattern.has_distance || sample.constants[0] != 0 {
                        wanted.compared |= bit;
                    }
                }
                Expected::AnyResult => wanted.any_result |= bit,
                Expected::Anything => wanted.anything |= bit,
            }
        }
        wanted
    }

    /// The patterns for which this is right. `None` is undefined behavior.
    fn agree(&self, outcome: Option<Outcome>) -> Patterns {
        let Some(key) = outcome.as_ref().map(key) else {
            return self.anything;
        };
        let (index, filter) = filter_bit(key);
        let same = match self.filter[index] & filter {
            0 => 0,
            _ => self.outcomes.get(&key).copied().unwrap_or(0),
        };
        same | self.any_result | self.anything
    }
}

/// An instruction with one choice for each operand: the form, and the number of the
/// choice, see [`Filled::chosen`].
#[derive(Clone, Copy)]
struct Member {
    form: u32,
    choice: u64,
}

/// All ways to fill the operands of a form.
pub struct Filled {
    pub form: usize,
    choices: Vec<Vec<Choice>>,
    /// The raw value of each choice for each sample, if it is no register. `None` if
    /// the instruction cannot hold it, or if its condition is false.
    raw: Vec<Vec<Vec<Option<u64>>>>,
}

impl Filled {
    /// `does` is what [`kind`] says about the form. Leaves it out if these patterns do
    /// something else.
    pub fn new(
        model: &TargetModel,
        semantics: &Semantics,
        (form, does): (usize, Option<Kind>),
        shape: Shape,
        position: Position,
        samples: &[Sample],
    ) -> Result<Option<Self>, String> {
        let is_possible = match does {
            None => false,
            // An address can be calculated first, and a loaded value changed later.
            Some(Kind::Value) => {
                position == Position::FirstOfTwo || matches!(shape.kind, Kind::Value | Kind::Load)
            }
            Some(kind) => {
                kind == shape.kind && (position != Position::FirstOfTwo || kind == Kind::Load)
            }
        };
        if !is_possible {
            return Ok(None);
        }
        let operands = 0..model.syntax.forms[form].operands.len();
        let choices: Vec<_> = operands
            .map(|index| choices(model, form, index, shape, position))
            .collect();
        let raw = choices.iter().enumerate().map(|(index, choices)| {
            let all = choices.iter().map(|choice| {
                let raw = samples.iter().enumerate();
                raw.map(|(number, sample)| {
                    raw_value(model, semantics, form, index, choice, sample, number)
                })
                .collect()
            });
            all.collect()
        });
        let raw = raw.collect::<Result<_, String>>()?;
        Ok(Some(Self { form, choices, raw }))
    }

    /// How many ways there are.
    pub fn count(&self) -> u64 {
        self.choices.iter().map(|all| all.len() as u64).product()
    }

    /// The index of the choice for each operand.
    fn indexes(&self, mut choice: u64) -> Vec<usize> {
        let digits = self.choices.iter().map(|all| {
            let digit = choice % all.len() as u64;
            choice /= all.len() as u64;
            digit as usize
        });
        digits.collect()
    }

    pub fn chosen(&self, choice: u64) -> Vec<&Choice> {
        let indexes = self.indexes(choice).into_iter();
        let chosen = indexes.zip(&self.choices).map(|(index, all)| &all[index]);
        chosen.collect()
    }

    pub fn step(&self, choice: u64) -> Step {
        let chosen = self.chosen(choice);
        Step {
            form: self.form,
            operands: chosen.iter().map(|c| c.operand.clone()).collect(),
        }
    }
}

/// `Err` if nobody knows what the operand has.
fn raw_value(
    model: &TargetModel,
    semantics: &Semantics,
    form: usize,
    index: usize,
    choice: &Choice,
    sample: &Sample,
    number: usize,
) -> Result<Option<u64>, String> {
    let operand = &model.syntax.forms[form].operands[index];
    if label(&model.instructions[form]) == Some(index) {
        // Far enough to be no address near the instruction.
        let raw = 0x11 + number as u64 % 16;
        return Ok(Some(raw & (u64::MAX >> (64 - operand.bits.len()))));
    }
    let signed = sample
        .constants
        .iter()
        .map(|value| i64::from(*value as i32));
    let constants: Constants = CONSTANTS
        .map(str::to_owned)
        .into_iter()
        .zip(signed)
        .collect();
    let condition = choice
        .template
        .as_ref()
        .and_then(|(_, t)| t.condition.as_ref());
    if condition.is_some_and(|condition| condition.evaluate(&constants) == Ok(0)) {
        return Ok(None);
    }
    match &choice.operand {
        Operand::Register { .. } | Operand::Pool(_) => Ok(Some(0)),
        Operand::Symbol { operator, .. } => {
            let all = &model.abi.elf.relocations;
            let known = model.instructions[form].operands[index].relocations.iter();
            let mut found = known.filter(|r| all[**r].operator == *operator);
            let relocation = *found.next().ok_or("no relocation fits")?;
            let distance = match operand.operand.kind {
                OperandKind::PcRelative { offset } => i64::from(offset) as u32,
                _ => 0,
            };
            let value = match all[relocation].formula {
                Formula::Absolute => sample.symbol,
                Formula::PcRelative => {
                    let from = ADDRESS.wrapping_add(distance);
                    sample.symbol.wrapping_sub(from)
                }
                Formula::SameAsHighPart => return Err("another instruction's address".into()),
            };
            let value = constant(value.into(), 32);
            let relocated = semantics.relocated(form, index, relocation, &value)?;
            let calculate = |expr| {
                let value = evaluate(expr, &World::default());
                value.map_err(|error| error.to_string())
            };
            let fits = calculate(&relocated.fits)?.value == 1;
            Ok(fits.then_some(calculate(&relocated.bits)?.value as u64))
        }
        number => {
            let value = operand_value(model, form, index, number, &constants)?;
            Ok(value.map(|value| operand.encode(value)).transpose()?)
        }
    }
}

/// What a second instruction reads of what the first one leaves.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Reads {
    /// Bits of [`Name::Between`].
    values: Names,
    /// Flags and others that no operand names.
    registers: Vec<ArchitecturalRegister>,
}

/// Where an input of an instruction comes from.
#[derive(Clone, Copy)]
enum Source {
    /// A register of the pattern, by its position.
    Pattern(usize),
    /// A value of the first instruction, by its position in [`Reads`].
    Between(usize),
    /// The raw value of an operand, by its position and choice.
    Raw(usize, usize),
    /// What a register that never changes has.
    Known(u32),
}

/// An instruction with an own register for each operand.
struct Assigned {
    code: Code,
    registers: Vec<Option<ArchitecturalRegister>>,
    /// The operand that points to a word near the code, with a raw value.
    pool: Option<(usize, u64)>,
}

impl Assigned {
    fn new(
        model: &TargetModel,
        semantics: &Semantics,
        form: usize,
        fixed: &[Option<ArchitecturalRegister>],
    ) -> Result<Self, String> {
        let syntax = &model.syntax.forms[form];
        let mut registers: Vec<Option<ArchitecturalRegister>> = vec![];
        let operands = model.instructions[form]
            .operands
            .iter()
            .zip(&syntax.operands);
        for ((facts, operand), fixed) in operands.zip(fixed) {
            let mut named = facts.registers.iter().map(|(_, register)| *register);
            registers.push(match fixed {
                _ if operand.operand.kind != OperandKind::Register => None,
                Some(register) => Some(*register),
                None => {
                    let is_free = |r: &ArchitecturalRegister| {
                        model.is_allocatable(*r) && !registers.contains(&Some(*r))
                    };
                    Some(named.find(is_free).ok_or("too few registers")?)
                }
            });
        }
        let mut code = Code::new(semantics, model, form, &registers)?;
        for register in &model.machine.isa.registers {
            let known = model.abi.registers.constant(*register);
            // Different everywhere, so that nothing looks right by chance.
            let other = 0x3000_0001u32.wrapping_mul(u32::from(register.identifier) + 3);
            let mask = u32::MAX >> (32 - u32::from(register.width.min(32)));
            let input = code.register(*register);
            *code.input(input) = [(known.unwrap_or(other) & mask).into(); LANES];
        }
        let pc = code.register(model.machine.isa.pc);
        *code.input(pc) = [ADDRESS.into(); LANES];
        let mut assigned = Self {
            code,
            registers,
            pool: None,
        };
        if let Some(operand) = pool(model, form) {
            // One that leads to an aligned address.
            let field = assigned.code.field(operand).ok_or("a word in a register")?;
            let raw = (0..16).find(|raw| {
                *assigned.code.input(field) = [*raw; LANES];
                assigned.code.run(1, Memory::Any);
                assigned.code.is_encodable(0) && assigned.code.is_defined(0)
            });
            assigned.pool = Some((operand, raw.ok_or("no word near the code")?));
        }
        Ok(assigned)
    }
}

/// Runs instructions of one shape. Each thread has its own.
pub struct Runner<'r> {
    model: &'r TargetModel<'r>,
    semantics: Semantics<'r>,
    samples: &'r [Sample],
    /// Instructions of the last form, by the registers that the operands fix.
    assigned: HashMap<Vec<Option<ArchitecturalRegister>>, Result<Assigned, String>>,
    form: usize,
}

/// One instruction with its operands, ready to run.
pub struct Ready<'r> {
    filled: &'r Filled,
    indexes: Vec<usize>,
    assigned: &'r mut Assigned,
    samples: &'r [Sample],
    /// Inputs of the code, and what they get.
    sources: Vec<(usize, Source)>,
    pool: Option<PoolValue>,
}

impl<'r> Runner<'r> {
    pub fn new(model: &'r TargetModel<'r>, samples: &'r [Sample]) -> Self {
        Self {
            model,
            semantics: Semantics::new(model),
            samples,
            assigned: HashMap::new(),
            form: 0,
        }
    }

    /// An error says why the instruction cannot run.
    pub fn ready<'s>(
        &'s mut self,
        filled: &'s Filled,
        choice: u64,
        registers: &[ArchitecturalRegister],
    ) -> Result<Ready<'s>, String> {
        let form = filled.form;
        if form != self.form {
            self.assigned.clear();
            self.form = form;
        }
        let indexes = filled.indexes(choice);
        let chosen = || indexes.iter().zip(&filled.choices).map(|(i, all)| &all[*i]);
        let fixed = chosen().map(|choice| match choice.operand.register() {
            Some(Place::Fixed(register)) => Some(*register),
            _ => None,
        });
        let fixed: Vec<_> = fixed.collect();
        let (model, semantics) = (self.model, &self.semantics);
        let assigned = self.assigned.entry(fixed);
        let assigned = assigned
            .or_insert_with_key(|fixed| Assigned::new(model, semantics, form, fixed))
            .as_mut()
            .map_err(|reason| reason.clone())?;
        let mut sources = vec![];
        let mut pool = None;
        // In the order of the bits, then the registers without an operand.
        let values = chosen().fold(0, |all, choice| all | choice.uses);
        let between = (0..BETWEEN.len()).filter(|i| values & Name::Between(*i).bit() != 0);
        let between: Vec<_> = between.collect();
        for (index, choice) in chosen().enumerate() {
            match &choice.operand {
                Operand::Register {
                    input: Some(Place::Virtual(name)),
                    ..
                } => {
                    let register = assigned.registers[index].expect("the operand is a register");
                    let position = |names: &[&str]| names.iter().position(|known| known == name);
                    let source = match position(&BETWEEN) {
                        Some(value) => {
                            let place = between.iter().position(|known| *known == value);
                            Source::Between(place.expect("the choice says that it uses it"))
                        }
                        None => Source::Pattern(position(&REGISTERS).expect("a known name")),
                    };
                    sources.push((assigned.code.register(register), source));
                }
                Operand::Register { input, .. } => {
                    // The old value is copied to the register of the output.
                    if let Some(Place::Fixed(fixed)) = input
                        && let Some(known) = model.abi.registers.constant(*fixed)
                    {
                        let register = assigned.registers[index].expect("it is a register");
                        sources.push((assigned.code.register(register), Source::Known(known)));
                    }
                }
                Operand::Pool(value) => {
                    let (operand, raw) = assigned.pool.expect("the form has such an operand");
                    let field = assigned.code.field(operand).expect("it is no register");
                    *assigned.code.input(field) = [raw; LANES];
                    pool = Some(value.clone());
                }
                _ => {
                    let field = assigned.code.field(index).expect("it is no register");
                    sources.push((field, Source::Raw(index, indexes[index])));
                }
            }
        }
        for (position, register) in registers.iter().enumerate() {
            let place = Source::Between(between.len() + position);
            sources.push((assigned.code.register(*register), place));
        }
        Ok(Ready {
            filled,
            indexes,
            assigned,
            samples: self.samples,
            sources,
            pool,
        })
    }
}

impl Ready<'_> {
    /// Whether a rule with this instruction applies to the constants of each sample. It
    /// does not if an operand cannot hold its number, or if the ISA has no such
    /// instruction.
    pub fn applies(&mut self) -> Vec<bool> {
        let mut applies = vec![false; self.samples.len()];
        let holds = |sample: &usize| {
            let mut operands = self.indexes.iter().zip(&self.filled.raw);
            operands.all(|(index, raw)| raw[*index][*sample].is_some())
        };
        let samples: Vec<_> = (0..self.samples.len()).filter(holds).collect();
        // Which instruction it is does not depend on values in registers.
        let between = [0; Names::BITS as usize];
        for some in samples.chunks(LANES) {
            self.run(some, &[&between[..]; LANES][..some.len()]);
            for (lane, sample) in some.iter().enumerate() {
                applies[*sample] = self.assigned.code.is_encodable(lane);
            }
        }
        applies
    }

    /// Runs one lane for each sample, for which it must apply. `between` has the values
    /// of the first instruction, one after the other.
    pub fn run(&mut self, samples: &[usize], between: &[&[u32]]) {
        let code = &mut self.assigned.code;
        for (input, source) in &self.sources {
            let input = code.input(*input);
            for (lane, sample) in samples.iter().enumerate() {
                input[lane] = match source {
                    Source::Pattern(index) => self.samples[*sample].registers[*index].into(),
                    Source::Known(value) => (*value).into(),
                    Source::Between(index) => between[lane][*index].into(),
                    Source::Raw(operand, choice) => {
                        let raw = self.filled.raw[*operand][*choice][*sample];
                        raw.expect("the rule applies")
                    }
                };
            }
        }
        let mut word = [0; LANES];
        let memory = match &self.pool {
            None => Memory::Any,
            Some(value) => {
                for (lane, sample) in samples.iter().enumerate() {
                    let sample = &self.samples[*sample];
                    word[lane] = match value {
                        PoolValue::Symbol(_) => sample.symbol,
                        // The search uses only the first constant itself.
                        PoolValue::Number(_) => sample.constants[0],
                    }
                    .into();
                }
                Memory::Word(&word)
            }
        };
        code.run(samples.len(), memory);
    }

    /// What a second instruction gets from this one: the operands with these outputs, and
    /// then the registers, which it always writes.
    fn leave(
        &mut self,
        names: &[&str],
        registers: &[ArchitecturalRegister],
        lane: usize,
        to: &mut [u32],
    ) {
        let (values, others) = to.split_at_mut(names.len());
        for (value, name) in values.iter_mut().zip(names) {
            *value = self.output(name, lane).expect("it writes this");
        }
        for (value, register) in others.iter_mut().zip(registers) {
            let written = self.assigned.code.written(*register, lane);
            *value = written.expect("it always writes this");
        }
    }

    /// What the operand with this output has after the instruction.
    fn output(&mut self, name: &str, lane: usize) -> Option<u32> {
        let mut chosen = self.indexes.iter().zip(&self.filled.choices);
        let index = chosen.position(|(index, all)| {
            matches!(&all[*index].operand, Operand::Register { output: Some(Place::Virtual(n)), .. }
                if n == name)
        })?;
        let register = self.assigned.registers[index]?;
        let code = &mut self.assigned.code;
        let written = code.written(register, lane);
        // Otherwise it keeps what it had.
        let input = code.register(register);
        Some(written.unwrap_or(code.input(input)[lane] as u32))
    }

    /// What the instruction does as the last one of a rule. `None` is undefined
    /// behavior.
    pub fn outcome(&mut self, model: &TargetModel, kind: Kind, lane: usize) -> Option<Outcome> {
        if !self.assigned.code.is_defined(lane) {
            return None;
        }
        Some(match kind {
            Kind::Value | Kind::Load => {
                let value = self.output(RESULT, lane);
                Outcome::Value(value.expect("one operand has the result"))
            }
            Kind::Store => Outcome::Store(self.assigned.code.stored(lane)),
            Kind::Branch => {
                let form = self.filled.form;
                let transfer = model.instructions[form].transfer.as_ref();
                let target = label(&model.instructions[form]).expect("a branch has a label");
                let code = &mut self.assigned.code;
                let field = code.field(target).expect("a label is no register");
                let raw = code.input(field)[lane];
                let value = model.syntax.forms[form].operands[target].decode(raw);
                let value = value.unwrap_or(0) as u32;
                let goes_to = match transfer.map(|t| &t.target) {
                    Some(Destination::Label(_)) => ADDRESS.wrapping_add(value),
                    _ => value,
                };
                Outcome::Branch(code.written(model.machine.isa.pc, lane) == Some(goes_to))
            }
        })
    }
}

/// How a first instruction ends for one input. In a row of [`Tree`], this stands in
/// front of its values.
const DOES_NOT_APPLY: u32 = 0;
const IS_UNDEFINED: u32 = 1;
const HAS_VALUES: u32 = 2;

/// First instructions with the same results for all samples.
type Groups = HashMap<Box<[u32]>, Vec<Member>>;

/// What all first instructions of a tree have in common.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct Kept {
    /// What they use of the pattern.
    uses: Names,
    /// The [`least_cycles`] of each.
    cycles: u32,
}

/// Groups of first instructions by their results.
struct Tree {
    /// How many numbers a row has for each sample.
    width: usize,
    /// Sorted.
    groups: Vec<(Box<[u32]>, Vec<Member>)>,
    nodes: Vec<Branch>,
    roots: Range<usize>,
}

/// Groups with the same results for all samples up to a level.
struct Branch {
    groups: Range<usize>,
    /// Empty if there is only one group.
    children: Range<usize>,
}

impl Tree {
    fn new(groups: Groups, width: usize) -> Self {
        let mut groups: Vec<_> = groups.into_iter().collect();
        for (_, members) in &mut groups {
            members.sort_by_key(|member| (member.form, member.choice));
        }
        groups.sort_by(|(a, _), (b, _)| a.cmp(b));
        let mut tree = Self {
            width,
            groups,
            nodes: vec![],
            roots: 0..0,
        };
        tree.roots = tree.split(0..tree.groups.len(), 0);
        tree
    }

    /// The part of a row for one sample.
    fn part(&self, group: usize, sample: usize) -> &[u32] {
        &self.groups[group].0[sample * self.width..][..self.width]
    }

    fn split(&mut self, groups: Range<usize>, level: usize) -> Range<usize> {
        let first = self.nodes.len();
        let mut start = groups.start;
        while start < groups.end {
            let part = self.part(start, level);
            let mut end = start + 1;
            while end < groups.end && self.part(end, level) == part {
                end += 1;
            }
            self.nodes.push(Branch {
                groups: start..end,
                children: 0..0,
            });
            start = end;
        }
        let all = first..self.nodes.len();
        for node in all.clone() {
            let groups = self.nodes[node].groups.clone();
            if groups.len() > 1 {
                // Rows differ, so there is another level.
                self.nodes[node].children = self.split(groups, level + 1);
            }
        }
        all
    }
}

/// A second instruction on its way down a tree.
struct Walk<'w, 'r> {
    model: &'w TargetModel<'w>,
    kind: Kind,
    ready: Ready<'r>,
    applies: &'w [bool],
    wanted: &'w [Wanted],
    tree: &'w Tree,
    runs: usize,
    never_applied: usize,
    /// The patterns that this is about.
    not_compared: Patterns,
    /// Groups that do the same as these patterns for every sample.
    found: Vec<(usize, Patterns)>,
}

impl Walk<'_, '_> {
    /// `left` are the patterns that agree so far, and `compared` those for which this
    /// says something.
    fn nodes(&mut self, nodes: Range<usize>, level: usize, left: Patterns, compared: Patterns) {
        let tree = self.tree;
        let mut waiting: Vec<usize> = vec![];
        for index in nodes.clone() {
            let part = tree.part(tree.nodes[index].groups.start, level);
            if !self.applies[level] || part[0] == DOES_NOT_APPLY {
                self.next(index, level, left, compared);
            } else if part[0] == IS_UNDEFINED {
                let left = left & self.wanted[level].anything;
                self.next(index, level, left, compared | self.wanted[level].compared);
            } else {
                waiting.push(index);
            }
        }
        for some in waiting.chunks(LANES) {
            let rows = some.iter().map(|index| {
                let part = tree.part(tree.nodes[*index].groups.start, level);
                &part[1..]
            });
            let rows: Vec<_> = rows.collect();
            self.ready.run(&[level; LANES][..some.len()], &rows);
            self.runs += some.len();
            let results = (0..some.len()).map(|lane| {
                let outcome = self.ready.outcome(self.model, self.kind, lane);
                left & self.wanted[level].agree(outcome)
            });
            let results: Vec<_> = results.collect();
            for (index, left) in some.iter().zip(results) {
                self.next(*index, level, left, compared | self.wanted[level].compared);
            }
        }
    }

    fn next(&mut self, node: usize, level: usize, left: Patterns, compared: Patterns) {
        if left == 0 {
            return;
        }
        let node = &self.tree.nodes[node];
        match node.children.is_empty() {
            true => self.row(node.groups.start, level + 1, left, compared),
            false => self.nodes(node.children.clone(), level + 1, left, compared),
        }
    }

    /// The remaining samples of a single group.
    fn row(&mut self, group: usize, level: usize, mut left: Patterns, mut compared: Patterns) {
        let tree = self.tree;
        let mut samples = vec![];
        for sample in level..self.wanted.len() {
            let status = tree.part(group, sample)[0];
            if self.applies[sample] && status != DOES_NOT_APPLY {
                compared |= self.wanted[sample].compared;
                match status {
                    IS_UNDEFINED => left &= self.wanted[sample].anything,
                    _ => samples.push(sample),
                }
            }
        }
        // Most are wrong soon.
        let mut count = 4;
        while left != 0 && !samples.is_empty() {
            let rest = samples.split_off(count.min(samples.len()));
            let rows: Vec<_> = samples.iter().map(|s| &tree.part(group, *s)[1..]).collect();
            self.ready.run(&samples, &rows);
            self.runs += samples.len();
            for (lane, sample) in samples.iter().enumerate() {
                let outcome = self.ready.outcome(self.model, self.kind, lane);
                left &= self.wanted[*sample].agree(outcome);
            }
            samples = rest;
            count = LANES;
        }
        // Also if the group agrees with another pattern: nobody else says that nothing is
        // known about these.
        self.not_compared |= left & !compared;
        match left & compared {
            0 if left != 0 => self.never_applied += tree.groups[group].1.len(),
            0 => {}
            same => self.found.push((group, same)),
        }
    }
}

/// Rules with two instructions, and what it took to find them.
#[derive(Clone, Debug, Default)]
pub struct Pairs {
    /// For each pattern, in the order of the patterns. The best ones first, in the order
    /// in which they are decided. At most as many as wanted.
    pub candidates: Vec<Vec<Rule>>,
    /// The last candidate of each pattern that has more behind it.
    pub last: BTreeMap<usize, Last>,
    /// How many pairs agree with each pattern.
    pub agreed: Vec<usize>,
    /// For each shape that was searched.
    pub effort: Vec<(Shape, Effort)>,
    /// Instructions that could not run, with the reason.
    pub left_out: BTreeSet<String>,
    /// Patterns for which the time was over, in the first search or in a later one. They have
    /// no candidates of that search.
    pub not_searched: BTreeSet<usize>,
    /// Patterns with sequences that apply to none of the constants that are tried, only to a
    /// shift by 0, or only where the pattern has no defined result.
    pub not_compared: BTreeSet<usize>,
    /// The time for each shape that was searched. It depends on the computer.
    pub looked: HashMap<Shape, Looked>,
}

/// A candidate with others behind it.
#[derive(Clone, Debug)]
pub struct Last {
    rule: Rule,
    place: Steps,
}

/// Decides between candidates that are equally good.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Steps {
    /// The position among all [`Filled`], and the choice.
    second: (u32, u64),
    first: (u32, u64),
}

/// What to look for.
#[derive(Clone, Copy)]
pub struct Search<'s> {
    /// The largest cost for each pattern, in cycles. With 0, nothing is compared with it.
    pub limits: &'s [u32],
    /// For looking for the pairs of one shape, also if it is searched several times. What
    /// a search has found until then does not count, because it depends on how busy the
    /// computer was.
    pub time: Duration,
    /// How many candidates of each pattern are kept. ARM has millions of right ones for
    /// some, and nearly always one of the first ones is enough.
    pub most: usize,
}

/// A pattern that is searched again, for the candidates behind the last one.
pub struct Again<'a> {
    pub last: Last,
    /// Leaves out what is no longer needed.
    pub judging: &'a Judging,
}

/// Compares every sequence of two instructions with the patterns.
pub fn pairs(
    model: &TargetModel,
    patterns: &[Pattern],
    search: Search,
    progress: &Progress,
) -> Result<Pairs, String> {
    let mut result = Pairs::new(patterns.len());
    for (shape, patterns) in by_shape(patterns) {
        result.add(model, shape, patterns, search, None, progress)?;
    }
    Ok(result)
}

impl Pairs {
    pub fn new(patterns: usize) -> Self {
        Self {
            candidates: vec![vec![]; patterns],
            agreed: vec![0; patterns],
            ..Self::default()
        }
    }

    /// Like [`pairs`], for the patterns of one shape. Each has its number. With `again`,
    /// only for the patterns that it has.
    pub fn add(
        &mut self,
        model: &TargetModel,
        shape: Shape,
        mut patterns: Vec<(usize, &Pattern)>,
        search: Search,
        again: Option<&BTreeMap<usize, Again>>,
        progress: &Progress,
    ) -> Result<(), String> {
        patterns.retain(|(index, _)| {
            search.limits[*index] > 0 && again.is_none_or(|again| again.contains_key(index))
        });
        // All parts of a shape and all searches share the time.
        let before = self.looked.get(&shape).map_or(Duration::ZERO, |l| l.time);
        let deadline = Instant::now().checked_add(search.time.saturating_sub(before));
        for patterns in patterns.chunks(Patterns::BITS as usize) {
            let start = Instant::now();
            progress.say(format_args!(
                "{shape}, 2 instruction(s): {}. {} patterns",
                match again {
                    None => "begins",
                    Some(_) => "is searched again, because the best candidates were not enough",
                },
                patterns.len()
            ));
            let slowest = self.one_shape(model, shape, patterns, search, deadline, again)?;
            let is_over = patterns
                .iter()
                .any(|(index, _)| self.not_searched.contains(index));
            let candidates = patterns
                .iter()
                .map(|(index, _)| self.candidates[*index].len());
            progress.say(format_args!(
                "{shape}, 2 instruction(s): pairs end after {:.1} s, {} candidates. {slowest}",
                start.elapsed().as_secs_f64(),
                candidates.sum::<usize>()
            ));
            let looked = self.looked.entry(shape).or_default();
            looked.time += start.elapsed();
            looked.is_over |= is_over;
        }
        Ok(())
    }

    /// Also says where the time went.
    fn one_shape(
        &mut self,
        model: &TargetModel,
        shape: Shape,
        patterns: &[(usize, &Pattern)],
        Search { limits, most, .. }: Search,
        deadline: Option<Instant>,
        again: Option<&BTreeMap<usize, Again>>,
    ) -> Result<String, String> {
        let is_over = || deadline.is_some_and(|deadline| Instant::now() >= deadline);
        let samples = enough_samples(shape);
        let wanted = samples
            .iter()
            .map(|sample| Wanted::new(model, patterns, sample));
        let wanted: Vec<_> = wanted.collect();
        let semantics = Semantics::new(model);
        let mut filled = |position| {
            let mut all = vec![];
            for form in 0..model.syntax.forms.len() {
                let name = &model.syntax.forms[form].form.name;
                let does =
                    kind(model, form, position).map_err(|error| format!("{name}: {error}"))?;
                match Filled::new(model, &semantics, (form, does), shape, position, &samples) {
                    Ok(filled) => all.extend(filled),
                    Err(reason) => {
                        self.left_out.insert(format!("{name}: {reason}"));
                    }
                }
            }
            Ok::<_, String>(all)
        };
        let firsts = filled(Position::FirstOfTwo)?;
        let seconds = filled(Position::SecondOfTwo)?;
        let count = |all: &[Filled]| all.iter().map(Filled::count).sum::<u64>() as usize;
        let mut effort = Effort {
            first: count(&firsts),
            second: count(&seconds),
            ..Effort::default()
        };
        let between = (0..BETWEEN.len()).map(|index| Name::Between(index).bit());
        let between = between.fold(0, |all, bit| all | bit);

        // Second instructions that read the same parts share their trees.
        let mut all_reads: Vec<Reads> = vec![];
        for second in &seconds {
            let mut sets = BTreeSet::from([0]);
            for choices in &second.choices {
                let uses: BTreeSet<Names> = choices.iter().map(|c| c.uses & between).collect();
                let sums = sets
                    .iter()
                    .flat_map(|set| uses.iter().map(move |uses| set | uses));
                sets = sums.collect();
            }
            for values in sets {
                let reads = reads(model, second.form, values);
                let is_empty = values == 0 && reads.registers.is_empty();
                if !is_empty && !all_reads.contains(&reads) {
                    all_reads.push(reads);
                }
            }
        }

        let decoder = model.machine.isa.decode_index();
        let best = patterns.iter().map(|(index, _)| {
            let last = again.map(|again| &again[index].last);
            let last = last
                .map(|last| Ok::<_, String>((quality(model, &decoder, &last.rule)?, last.place)));
            Ok(Mutex::new(Best::new(most, last.transpose()?)))
        });
        let best = best.collect::<Result<Vec<_>, String>>()?;
        let step = |[second, first]: [(u32, u64); 2]| {
            [
                (&firsts[first.0 as usize], first.1),
                (&seconds[second.0 as usize], second.1),
            ]
        };
        let refusals = Refusals::new(model);
        // The first candidates of a pattern are written as rules, and the others only for a
        // moment, because there can be millions.
        let keep = |found: &Match| {
            let steps = step([found.second, found.first]);
            let forms = steps.map(|(filled, _)| least_cycles(model, filled.form));
            let least = forms.iter().sum();
            for (bit, (index, pattern)) in patterns.iter().enumerate() {
                if found.same >> bit & 1 == 0 || best[bit].lock().expect(WHOLE).costs_more(least) {
                    continue;
                }
                let Some(rule) = rule(&refusals, &pattern.node, steps)? else {
                    continue;
                };
                let place = Steps {
                    second: found.second,
                    first: found.first,
                };
                // The least cost of the forms was only a first look. For most pairs, this
                // one is enough too. The exact quality takes much longer.
                let least = (least_quality(model, &rule)?, place);
                if best[bit].lock().expect(WHOLE).leaves_out(&least) {
                    continue;
                }
                let quality = quality(model, &decoder, &rule)?;
                if quality.0.cost.cycles > limits[*index] {
                    continue;
                }
                if let Some(again) = again
                    && !again[index].judging.needs(model, &rule)?
                {
                    continue;
                }
                best[bit].lock().expect(WHOLE).insert((quality, place));
            }
            Ok::<_, String>(())
        };
        let more = More::new(model, shape, patterns, (&samples, &wanted));
        let check = |state: &mut Walked| {
            let found = mem::take(&mut state.found);
            state.agreed.0 += found.len();
            let start = Instant::now();
            let filled = [&firsts[..], &seconds];
            let found = more.compare(filled, found, &is_over)?;
            state.comparing += start.elapsed();
            state.agreed.1 += found.len();
            let start = Instant::now();
            for found in &found {
                if is_over() {
                    break;
                }
                for bit in (0..patterns.len()).filter(|bit| found.same >> bit & 1 == 1) {
                    *state.of_patterns.entry(bit).or_default() += 1;
                }
                let forms = step([found.second, found.first]).map(|(filled, _)| filled.form);
                *state.of_pairs.entry(forms).or_default() += 1;
                keep(found)?;
            }
            state.ordering += start.elapsed();
            Ok::<_, String>(())
        };
        let mut agreed = (0, 0);
        let mut of_parts = [Duration::ZERO; 2];
        let mut of_pairs: BTreeMap<[usize; 2], usize> = BTreeMap::new();
        let mut not_compared: Patterns = 0;
        let mut of_trees = Duration::ZERO;
        let mut of_forms: BTreeMap<usize, Duration> = BTreeMap::new();
        for reads in &all_reads {
            let start = Instant::now();
            let trees = trees(model, &samples, &firsts, reads, &mut self.left_out);
            of_trees += start.elapsed();
            let search = |(runner, state): &mut (Runner, Walked), index: usize| {
                let second = &seconds[index];
                if self::reads(model, second.form, reads.values) != *reads {
                    return;
                }
                let start = Instant::now();
                for choice in 0..second.count() {
                    if state.failure.is_some() || is_over() {
                        return;
                    }
                    let chosen = second.chosen(choice);
                    let uses = chosen.iter().fold(0, |all, choice| all | choice.uses);
                    if uses & between != reads.values || !has_result(shape, &chosen) {
                        continue;
                    }
                    let uses = uses | loads(model, second.form);
                    let mut applies = None;
                    for (kept, tree) in &trees {
                        if (kept.uses | uses) & needed(shape) != needed(shape) {
                            continue;
                        }
                        let least = kept.cycles + least_cycles(model, second.form);
                        let mut left = 0;
                        for (bit, (index, _)) in patterns.iter().enumerate() {
                            left |= Patterns::from(limits[*index] >= least) << bit;
                        }
                        if left == 0 {
                            continue;
                        }
                        let mut ready = match runner.ready(second, choice, &reads.registers) {
                            Ok(ready) => ready,
                            Err(reason) => {
                                let name = &model.syntax.forms[second.form].form.name;
                                state.left_out.insert(format!("{name}: {reason}"));
                                break;
                            }
                        };
                        let applies = applies.get_or_insert_with(|| ready.applies());
                        let mut walk = Walk {
                            model,
                            kind: shape.kind,
                            applies,
                            ready,
                            wanted: &wanted,
                            tree,
                            runs: 0,
                            never_applied: 0,
                            not_compared: 0,
                            found: vec![],
                        };
                        walk.nodes(tree.roots.clone(), 0, left, 0);
                        state.runs += walk.runs;
                        state.never_applied += walk.never_applied;
                        state.not_compared |= walk.not_compared;
                        for (group, same) in walk.found {
                            let members = tree.groups[group].1.iter();
                            state.found.extend(members.map(|member| Match {
                                second: (index as u32, choice),
                                first: (member.form, member.choice),
                                same,
                            }));
                        }
                        if state.found.len() >= AT_ONCE
                            && let Err(error) = check(state)
                        {
                            state.failure = Some(error);
                            return;
                        }
                    }
                }
                if let Err(error) = check(state) {
                    state.failure = Some(error);
                }
                state.times.push((second.form, start.elapsed()));
            };
            let new = || (Runner::new(model, &samples), Walked::default());
            for (_, state) in in_parallel(seconds.len(), new, search) {
                effort.runs += state.runs;
                effort.never_applied += state.never_applied;
                not_compared |= state.not_compared;
                if let Some(error) = state.failure {
                    return Err(error);
                }
                agreed.0 += state.agreed.0;
                agreed.1 += state.agreed.1;
                of_parts[0] += state.comparing;
                of_parts[1] += state.ordering;
                for (forms, count) in state.of_pairs {
                    *of_pairs.entry(forms).or_default() += count;
                }
                for (bit, count) in state.of_patterns {
                    // The same ones again, if this is not the first search.
                    if again.is_none() {
                        self.agreed[patterns[bit].0] += count;
                    }
                }
                self.left_out.extend(state.left_out);
                for (form, time) in state.times {
                    *of_forms.entry(form).or_default() += time;
                }
            }
        }
        let mut of_forms: Vec<_> = of_forms.into_iter().collect();
        of_forms.sort_by_key(|(_, time)| Reverse(*time));
        let slowest = of_forms.iter().take(5).map(|(form, time)| {
            let name = &model.syntax.forms[*form].form.name;
            format!("{name} {:.1} s", time.as_secs_f64())
        });
        let mut of_pairs: Vec<_> = of_pairs.into_iter().collect();
        of_pairs.sort_by_key(|(_, count)| Reverse(*count));
        let most_pairs = of_pairs.iter().take(5).map(|(forms, count)| {
            let [first, second] = forms.map(|form| &model.syntax.forms[form].form.name);
            format!("{first} + {second} {count}")
        });
        let slowest = format!(
            "{} x {} ways, {} runs, {:.1} s for first instructions. Added up over all processors, {:.1} s for \
         more registers and {:.1} s for the order. Slowest second ones: {}. {} pairs agree with a \
         pattern, and {} also with more registers. Most of them are from {}",
            effort.first,
            effort.second,
            effort.runs,
            of_trees.as_secs_f64(),
            of_parts[0].as_secs_f64(),
            of_parts[1].as_secs_f64(),
            slowest.collect::<Vec<_>>().join(", "),
            agreed.0,
            agreed.1,
            most_pairs.collect::<Vec<_>>().join(", ")
        );
        for (index, _) in patterns {
            self.candidates[*index].clear();
            self.last.remove(index);
        }
        if is_over() {
            // How far it came depends on the computer.
            effort.never_applied = 0;
            self.effort.push((shape, effort));
            let patterns = patterns.iter().map(|(index, _)| *index);
            for index in patterns {
                self.not_searched.insert(index);
                // A complete search before this one has counted all of them.
                if again.is_none() {
                    self.agreed[index] = 0;
                }
            }
            return Ok(slowest);
        }
        if again.is_some() {
            // The first search has counted them.
            effort.never_applied = 0;
        }
        self.effort.push((shape, effort));
        for (bit, (index, _)) in patterns.iter().enumerate() {
            if not_compared >> bit & 1 == 1 {
                self.not_compared.insert(*index);
            }
        }
        let best = best.into_iter().map(|best| best.into_inner().expect(WHOLE));
        for ((index, pattern), best) in patterns.iter().zip(best) {
            let places: Vec<_> = best.kept.iter().map(|(_, place)| *place).collect();
            let write = |rules: &mut Vec<_>, number: usize| {
                let Steps { second, first } = places[number];
                rules.push((
                    number,
                    rule(&refusals, &pattern.node, step([second, first])),
                ));
            };
            let written = in_parallel(places.len(), Vec::new, write);
            let written: BTreeMap<_, _> = written.into_iter().flatten().collect();
            for rule in written.into_values() {
                self.candidates[*index].extend(rule?);
            }
            if best.has_more
                && let (Some(rule), Some(place)) = (self.candidates[*index].last(), places.last())
            {
                let last = Last {
                    rule: rule.clone(),
                    place: *place,
                };
                self.last.insert(*index, last);
            }
        }
        Ok(slowest)
    }
}

const WHOLE: &str = "no thread has crashed";

/// A thread compares about this many pairs again at once. They are sorted by their
/// instructions first, because it takes long to prepare one.
const AT_ONCE: usize = 1 << 16;

/// The best candidates of a pattern.
struct Best {
    most: usize,
    /// Only those behind this one count.
    after: Option<(Quality, Steps)>,
    kept: BTreeSet<(Quality, Steps)>,
    /// Whether some were left out, all of them behind those that are kept.
    has_more: bool,
}

impl Best {
    fn new(most: usize, after: Option<(Quality, Steps)>) -> Self {
        assert!(most > 0, "nothing would ever be decided");
        Self {
            most,
            after,
            kept: BTreeSet::new(),
            has_more: false,
        }
    }

    /// Whether everything that costs at least this much is behind all that are kept, and
    /// no more fit. For one pattern, the cost is the first thing that decides. Equal ones
    /// need the exact order.
    fn costs_more(&mut self, least: u32) -> bool {
        self.is_behind(|((quality, ..), _)| least > quality.cost.cycles)
    }

    /// The same for a candidate that is not better than `least`.
    fn leaves_out(&mut self, least: &(Quality, Steps)) -> bool {
        self.is_behind(|last| least > last)
    }

    fn is_behind(&mut self, is_worse: impl Fn(&(Quality, Steps)) -> bool) -> bool {
        let is_behind = self.kept.len() >= self.most && self.kept.last().is_some_and(is_worse);
        self.has_more |= is_behind;
        is_behind
    }

    fn insert(&mut self, key: (Quality, Steps)) {
        if self.after.as_ref().is_some_and(|after| key <= *after) {
            return;
        }
        self.kept.insert(key);
        if self.kept.len() > self.most {
            self.kept.pop_last();
            self.has_more = true;
        }
    }
}

/// Two instructions that do the same as some patterns, for all samples so far. Each has
/// its position among all [`Filled`], and its choice.
struct Match {
    second: (u32, u64),
    first: (u32, u64),
    same: Patterns,
}

/// Compares pairs with [`more_samples`].
struct More<'m> {
    model: &'m TargetModel<'m>,
    shape: Shape,
    patterns: &'m [(usize, &'m Pattern)],
    samples: &'m [Sample],
    first_wanted: &'m [Wanted],
    /// The patterns for which the first samples can be too few.
    can_be_open: Patterns,
    rounds: OnceLock<Vec<(Vec<Sample>, Vec<Wanted>)>>,
}

impl<'m> More<'m> {
    fn new(
        model: &'m TargetModel<'m>,
        shape: Shape,
        patterns: &'m [(usize, &'m Pattern)],
        (samples, first_wanted): (&'m [Sample], &'m [Wanted]),
    ) -> Self {
        let bits = (0..patterns.len()).filter(|bit| {
            let compared = first_wanted.iter().filter(|w| w.compared >> bit & 1 == 1);
            // Which constants an instruction applies to is different for each one.
            // Without constants, it applies to all samples or to none.
            shape.constants > 0 || compared.count() < ENOUGH
        });
        Self {
            model,
            shape,
            patterns,
            samples,
            first_wanted,
            can_be_open: bits.fold(0, |all, bit| all | 1 << bit),
            rounds: OnceLock::new(),
        }
    }

    /// Leaves out the patterns for which one of the samples shows that a match is wrong.
    /// Stops when `is_over`.
    fn compare(
        &self,
        [firsts, seconds]: [&[Filled]; 2],
        found: Vec<Match>,
        is_over: &(dyn Fn() -> bool + Sync),
    ) -> Result<Vec<Match>, String> {
        let is_open = |found: &Match| found.same & self.can_be_open != 0;
        let (mut found, mut kept): (Vec<_>, Vec<_>) = found.into_iter().partition(is_open);
        if found.is_empty() {
            return Ok(kept);
        }
        let rounds = self.rounds.get_or_init(|| {
            let rounds = more_samples(self.samples).into_iter().map(|samples| {
                let wanted = samples.iter();
                let wanted = wanted.map(|s| Wanted::new(self.model, self.patterns, s));
                let wanted = wanted.collect();
                (samples, wanted)
            });
            rounds.collect()
        });
        // Runners keep only the instructions of one form.
        let forms = |found: &Match| (found.second.0, found.first.0);
        found.sort_unstable_by_key(|found| (forms(found), found.second.1, found.first.1));
        for part in found.chunk_by(|a, b| forms(a) == forms(b)) {
            let (second, first) = forms(&part[0]);
            let (first, second) = (&firsts[first as usize], &seconds[second as usize]);
            let mut runners = [(); 2].map(|()| Runner::new(self.model, self.samples));
            let mut applies = [(); 2].map(|()| HashMap::new());
            for found in part {
                if is_over() {
                    return Ok(vec![]);
                }
                let same = self.one(rounds, [first, second], found, &mut runners, &mut applies)?;
                if same != 0 {
                    kept.push(Match { same, ..*found });
                }
            }
        }
        Ok(kept)
    }

    /// The patterns that still agree.
    fn one<'r>(
        &'r self,
        rounds: &'r [(Vec<Sample>, Vec<Wanted>)],
        [first, second]: [&'r Filled; 2],
        found: &Match,
        [first_runner, second_runner]: &mut [Runner<'r>; 2],
        [first_applies, second_applies]: &mut [HashMap<u64, Vec<bool>>; 2],
    ) -> Result<Patterns, String> {
        let (model, patterns) = (self.model, self.patterns);
        let uses = second.chosen(found.second.1);
        let uses = uses.iter().fold(0, |all, choice| all | choice.uses);
        let names = names_between(uses);
        let registers = reads(model, second.form, uses).registers;
        let mut second = second_runner.ready(second, found.second.1, &registers)?;
        let mut first = first_runner.ready(first, found.first.1, &[])?;
        let of_second = second_applies.entry(found.second.1);
        let of_second = of_second.or_insert_with(|| second.applies());
        let of_first = first_applies.entry(found.first.1);
        let of_first = of_first.or_insert_with(|| first.applies());
        let applies = (0..self.samples.len()).filter(|s| of_first[*s] && of_second[*s]);
        let applies: Vec<_> = applies.collect();
        let mut same = found.same;
        let mut counts = [0; Patterns::BITS as usize];
        let mut count = |compared: Patterns| {
            let bits = (0..patterns.len()).filter(|bit| compared >> bit & 1 == 1);
            bits.for_each(|bit| counts[bit] += 1);
            let bits = (0..patterns.len()).filter(|bit| counts[*bit] < ENOUGH);
            bits.fold(0, |all, bit| all | 1 << bit)
        };
        // The patterns that need more inputs.
        let mut open = Patterns::MAX;
        for sample in &applies {
            open = count(self.first_wanted[*sample].compared);
        }
        for (samples, wanted) in rounds {
            if same & open == 0 {
                break;
            }
            first.samples = samples;
            second.samples = samples;
            let says_something = |s: &usize| wanted[*s].compared & same & open != 0;
            let samples: Vec<_> = applies.iter().copied().filter(says_something).collect();
            for some in samples.chunks(LANES) {
                for sample in some {
                    open = count(wanted[*sample].compared);
                }
                first.run(some, &[]);
                let mut rows = vec![];
                let mut defined = vec![];
                for (lane, sample) in some.iter().enumerate() {
                    if !first.assigned.code.is_defined(lane) {
                        same &= wanted[*sample].anything;
                        continue;
                    }
                    let mut row = vec![0; names.len() + registers.len()];
                    first.leave(&names, &registers, lane, &mut row);
                    rows.push(row);
                    defined.push(*sample);
                }
                let rows: Vec<_> = rows.iter().map(|row| &row[..]).collect();
                second.run(&defined, &rows);
                for (lane, sample) in defined.iter().enumerate() {
                    let outcome = second.outcome(model, self.shape.kind, lane);
                    same &= wanted[*sample].agree(outcome);
                }
            }
        }
        Ok(same)
    }
}

/// What a thread has found.
#[derive(Default)]
struct Walked {
    runs: usize,
    never_applied: usize,
    not_compared: Patterns,
    /// Pairs that agree, and were not compared with more registers yet.
    found: Vec<Match>,
    /// How many agree, before and after the comparison with more registers.
    agreed: (usize, usize),
    /// How many of the latter for each pattern, by its position in the shape.
    of_patterns: BTreeMap<usize, usize>,
    /// The same by the forms.
    of_pairs: BTreeMap<[usize; 2], usize>,
    comparing: Duration,
    ordering: Duration,
    failure: Option<String>,
    left_out: BTreeSet<String>,
    /// For each second instruction, by its form.
    times: Vec<(usize, Duration)>,
}

fn reads(model: &TargetModel, form: usize, values: Names) -> Reads {
    Reads {
        values,
        registers: implicit_reads(model, form).collect(),
    }
}

/// The values of the first instruction that are in this set, in the order of
/// [`Runner::ready`].
fn names_between(values: Names) -> Vec<&'static str> {
    let names = BETWEEN.iter().enumerate();
    let names = names.filter(|(index, _)| values & Name::Between(*index).bit() != 0);
    names.map(|(_, name)| *name).collect()
}

/// [`Name::Memory`] if it loads something besides a word near the code.
fn loads(model: &TargetModel, form: usize) -> Names {
    let mut memory = model.instructions[form].memory.iter();
    let is_load = memory.any(|access| !access.write) && pool(model, form).is_none();
    if is_load { Name::Memory.bit() } else { 0 }
}

/// Runs every first instruction that leaves what `reads` needs.
fn trees(
    model: &TargetModel,
    samples: &[Sample],
    firsts: &[Filled],
    reads: &Reads,
    left_out: &mut BTreeSet<String>,
) -> BTreeMap<Kept, Tree> {
    let names = names_between(reads.values);
    let width = 1 + names.len() + reads.registers.len();
    let all: Mutex<HashMap<Kept, Groups>> = Mutex::default();
    let run = |(runner, reasons): &mut (Runner, BTreeSet<String>), index: usize| {
        let first = &firsts[index];
        let facts = &model.instructions[first.form];
        let is_written = |register: &ArchitecturalRegister| {
            let mut implicit = facts.implicit.iter();
            implicit.any(|(r, access)| r == register && access.write == Write::Always)
        };
        if !reads.registers.iter().all(is_written) {
            return;
        }
        let mut own: HashMap<Kept, Groups> = HashMap::new();
        for choice in 0..first.count() {
            let chosen = first.chosen(choice);
            let writes = |name: &&str| {
                let mut outputs = chosen.iter();
                outputs.any(|choice| {
                    matches!(&choice.operand, Operand::Register {
                        output: Some(Place::Virtual(known)), ..
                    } if known == name)
                })
            };
            if !names.iter().all(writes) {
                continue;
            }
            let mut ready = match runner.ready(first, choice, &[]) {
                Ok(ready) => ready,
                Err(reason) => {
                    let name = &model.syntax.forms[first.form].form.name;
                    reasons.insert(format!("{name}: {reason}"));
                    continue;
                }
            };
            let mut row = vec![0; samples.len() * width];
            let applies = ready.applies();
            let applies: Vec<_> = (0..samples.len()).filter(|s| applies[*s]).collect();
            for some in applies.chunks(LANES) {
                ready.run(some, &[]);
                for (lane, sample) in some.iter().enumerate() {
                    let part = &mut row[sample * width..][..width];
                    if !ready.assigned.code.is_defined(lane) {
                        part[0] = IS_UNDEFINED;
                        continue;
                    }
                    part[0] = HAS_VALUES;
                    ready.leave(&names, &reads.registers, lane, &mut part[1..]);
                }
            }
            let uses = chosen.iter().fold(0, |all, choice| all | choice.uses);
            let groups = own.entry(Kept {
                uses: uses | loads(model, first.form),
                cycles: least_cycles(model, first.form),
            });
            let groups = groups.or_default();
            let member = Member {
                form: index as u32,
                choice,
            };
            groups.entry(row.into()).or_default().push(member);
        }
        let mut all = all.lock().expect("no other thread has crashed");
        for (kept, groups) in own {
            let known = all.entry(kept).or_default();
            for (row, members) in groups {
                known.entry(row).or_default().extend(members);
            }
        }
    };
    let new = || (Runner::new(model, samples), BTreeSet::new());
    for (_, reasons) in in_parallel(firsts.len(), new, run) {
        left_out.extend(reasons);
    }
    let all = all.into_inner().expect("no thread has crashed");
    let trees = all.into_iter();
    trees
        .map(|(kept, groups)| (kept, Tree::new(groups, width)))
        .collect()
}

/// `None` if it is no rule, for example because the ISA refuses an operand.
fn rule(
    refusals: &Refusals,
    pattern: &Node,
    steps: [(&Filled, u64); 2],
) -> Result<Option<Rule>, String> {
    let Node::Operation(operation, _) = pattern else {
        unreachable!("every pattern is an operation");
    };
    let chosen = steps
        .iter()
        .flat_map(|(filled, choice)| filled.chosen(*choice));
    let mut conditions: Vec<Number> = vec![];
    for choice in chosen {
        let condition = choice
            .template
            .as_ref()
            .and_then(|(_, t)| t.condition.clone());
        conditions.extend(condition.filter(|condition| !conditions.contains(condition)));
    }
    let names = steps.map(|(filled, _)| {
        refusals.model().syntax.forms[filled.form]
            .form
            .name
            .to_lowercase()
    });
    let rule = Rule {
        name: format!("{}_{}", operation.name(), names.join("_")),
        pattern: pattern.clone(),
        into: None,
        condition: all_of(conditions.into_iter()),
        action: Action::Select(steps.map(|(filled, choice)| filled.step(choice)).into()),
        moves_sp: None,
    };
    Ok(refusals.refusal(&rule)?.is_none().then_some(rule))
}

#[cfg(test)]
mod tests {
    use isa_spec::{
        evaluator::State,
        semantic_matching::{BitWord, MachineState},
    };
    use model::places::selector;
    use prover::{Answer, prove};
    use rules::{
        RuleSet,
        choices::Compiler,
        test::{About, Case, Chosen, Failure, Judgment, Placement, assign, test},
    };

    use super::*;
    use crate::{instructions::tests::shifts_only_by_0, pattern::patterns};

    fn everything(limits: &[u32]) -> Search<'_> {
        Search {
            limits,
            time: Duration::MAX,
            most: usize::MAX,
        }
    }

    /// Whether the search may leave out a rule that is right: only if it names the pattern
    /// as not compared, and if the pattern has no defined result for any of these inputs
    /// to which the rule applies.
    fn may_be_left_out(
        model: &TargetModel,
        rule: &Rule,
        samples: &[Sample],
        is_named: bool,
    ) -> bool {
        is_named
            && samples.iter().all(|sample| {
                match judge(model, rule, sample) {
                    // Any other reason says nothing about the pattern.
                    Judgment::Skipped(reason) => [
                        "the condition is false or a constant does not fit an operand",
                        "the behavior of the pattern is not defined",
                        "the result of the pattern is not defined",
                    ]
                    .contains(&&*reason),
                    Judgment::Counted | Judgment::Mistake(_) => false,
                }
            })
    }

    /// What the random tester says about an input of the search. It does not use
    /// [`expected`], so a mistake there cannot hide that the search misses a rule.
    fn judge(model: &TargetModel, rule: &Rule, sample: &Sample) -> Judgment {
        let mut before = MachineState::default();
        for register in &model.machine.isa.registers {
            let value = model.abi.registers.constant(*register).unwrap_or(0);
            let value = BitWord::new(value.into(), register.width.into());
            before.write_register(selector(*register), value);
        }
        let mut random = StdRng::seed_from_u64(0);
        let registers = assign(&Compiler::new(model, rule), None, &mut random).unwrap();
        let constants = sample.constants.iter().map(|c| i64::from(*c as i32));
        let mut addresses = BTreeMap::new();
        rule.pattern.visit(&mut |node| {
            if let Node::Symbol(name) | Node::Label(name) = node {
                addresses.insert(name.clone(), sample.symbol);
            }
        });
        let case = Case {
            about: About::Rule,
            placements: vec![Placement::default(); rule.steps().len()],
            registers: Chosen::ForEachValue(registers),
            values: names(REGISTERS).zip(sample.registers).collect(),
            constants: names(CONSTANTS).zip(constants).collect(),
            addresses,
            before,
            unknown: vec![],
        };
        case.judge(model, rule).unwrap()
    }

    fn names<const N: usize>(names: [&str; N]) -> impl Iterator<Item = String> {
        names.map(str::to_owned).into_iter()
    }

    /// The random tester must find an example against pairs that the trees leave out.
    /// Otherwise the search would miss rules. There are too many to look at all.
    fn check(isa: &str) {
        let mut targets = cli::targets().into_iter();
        let (machine, abi) = targets.find(|(machine, _)| machine.name == isa).unwrap();
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let semantics = Semantics::new(&model);
        let refusals = Refusals::new(&model);
        let decoder = model.machine.isa.decode_index();
        let mut random = StdRng::seed_from_u64(7);
        let all = patterns();
        let found = pairs(
            &model,
            &all,
            everything(&vec![u32::MAX; all.len()]),
            &Progress::quiet(),
        )
        .unwrap();
        let [mut wrong, mut kept] = [0, 0];
        for pattern in 0..all.len() {
            let shape = all[pattern].shape;
            let samples = samples(shape);
            let filled = |position| {
                let forms = 0..model.syntax.forms.len();
                let all = forms.filter_map(|form| {
                    let does = kind(&model, form, position).unwrap();
                    Filled::new(&model, &semantics, (form, does), shape, position, &samples)
                        .unwrap()
                });
                all.filter(|filled| filled.count() > 0).collect::<Vec<_>>()
            };
            let firsts = filled(Position::FirstOfTwo);
            let seconds = filled(Position::SecondOfTwo);
            let mut tested = 0;
            for _ in 0..4000 {
                let mut step = |all: &'_ [Filled]| {
                    let index = random.random_range(0..all.len());
                    (index, random.random_range(0..all[index].count()))
                };
                let (first, second) = (step(&firsts), step(&seconds));
                let steps = [(&firsts[first.0], first.1), (&seconds[second.0], second.1)];
                let [a, b] = steps.map(|(filled, choice)| filled.chosen(choice));
                let uses = |chosen: &[&Choice]| chosen.iter().fold(0, |all, c| all | c.uses);
                let used = uses(&a) | uses(&b);
                let memory = steps.map(|(filled, _)| loads(&model, filled.form));
                let wanted = needed(shape);
                // Those that use nothing of the first one are left out on purpose.
                let reads = reads(&model, steps[1].0.form, uses(&b) >> 10);
                if (used | memory[0] | memory[1]) & wanted != wanted
                    || reads.values == 0 && reads.registers.is_empty()
                {
                    continue;
                }
                let Some(rule) = rule(&refusals, &all[pattern].node, steps).unwrap() else {
                    continue;
                };
                tested += 1;
                // Otherwise a better one could be left out early.
                let quality = quality(&model, &decoder, &rule).unwrap();
                assert!(
                    least_quality(&model, &rule).unwrap() <= quality,
                    "{}",
                    rule.text(&model)
                );
                if found.candidates[pattern].contains(&rule) {
                    kept += 1;
                    continue;
                }
                wrong += 1;
                let answer = test(&model, &rule, 1000);
                // Some rules are only for constants that are not tried.
                let applies = |sample: &Sample| {
                    let signed = sample
                        .constants
                        .iter()
                        .map(|value| i64::from(*value as i32));
                    let constants = names(CONSTANTS).zip(signed).collect();
                    rule.applies(&model, &constants).unwrap()
                };
                let is_useless =
                    shifts_only_by_0(&model, &all[pattern], &rule) || !samples.iter().any(applies);
                // Random inputs miss some mistakes, such as one that needs two equal
                // numbers. Then the prover must find it.
                let may_be_missing = match answer {
                    Err(Failure::Example(_) | Failure::NeverApplied(_)) => true,
                    _ if is_useless => true,
                    _ => match prove(&model, &rule, Duration::from_secs(60)) {
                        Ok(Answer::Wrong(_)) => true,
                        Ok(Answer::Proved) => {
                            let is_named = found.not_compared.contains(&pattern);
                            may_be_left_out(&model, &rule, &samples, is_named)
                        }
                        _ => false,
                    },
                };
                assert!(may_be_missing, "{}", rule.text(&model));
                if tested > 60 {
                    break;
                }
            }
        }
        println!("{isa}: {wrong} left out, {kept} kept");
        assert!(wrong > 3000, "{wrong}");
    }

    #[test]
    fn says_which_patterns_were_not_searched() {
        let mut targets = cli::targets().into_iter();
        let (machine, abi) = targets.find(|(m, _)| m.name == "toymin").unwrap();
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let patterns = &patterns()[..20];
        // The first one needs no sequence.
        let limits: Vec<_> = (0..20).map(|index| 3 * u32::from(index > 0)).collect();
        let within = |time| Search {
            time,
            ..everything(&limits)
        };
        let search = |time| pairs(&model, patterns, within(time), &Progress::quiet()).unwrap();
        let lines = Mutex::new(vec![]);
        let write = |line: &str| lines.lock().unwrap().push(line.to_owned());
        let progress = Progress::new(&write);
        let hasty = pairs(&model, patterns, within(Duration::ZERO), &progress).unwrap();
        // Each shape says when it begins and when its pairs end.
        let count = |part: &str| {
            let lines = lines.lock().unwrap();
            lines.iter().filter(|line| line.contains(part)).count()
        };
        assert_eq!(count(": begins."), hasty.effort.len());
        assert_eq!(count(": pairs end"), hasty.effort.len());
        assert!(hasty.looked.values().all(|looked| looked.is_over));
        assert!(hasty.not_searched.iter().copied().eq(1..20));
        assert!(hasty.candidates.iter().all(Vec::is_empty));
        let slow = search(Duration::MAX);
        assert!(slow.not_searched.is_empty());
        assert!(slow.looked.values().all(|looked| !looked.is_over));
        assert!(slow.candidates[0].is_empty());
        let mut costs = slow
            .candidates
            .iter()
            .flatten()
            .map(|r| r.cost(&model).unwrap());
        assert!(costs.all(|cost| cost <= 3));
        assert!(slow.candidates.iter().any(|all| !all.is_empty()));
    }

    /// Leaving out pairs early by their forms must not change the result.
    #[test]
    fn leaves_out_exactly_those_that_cost_more() {
        // The cost of Lanai's stores depends on a field.
        for isa in ["toymin", "lanai"] {
            let mut targets = cli::targets().into_iter();
            let (machine, abi) = targets.find(|(m, _)| m.name == isa).unwrap();
            let model = TargetModel::derive(&machine, &abi).unwrap();
            let mut patterns = patterns();
            patterns.retain(|p| p.shape.kind == Kind::Store && p.shape.registers == 2);
            let search = |limit| {
                let limits = vec![limit; patterns.len()];
                pairs(&model, &patterns, everything(&limits), &Progress::quiet()).unwrap()
            };
            let mut all = search(3).candidates;
            let count = all.iter().flatten().count();
            for rules in &mut all {
                rules.retain(|rule| rule.cost(&model).unwrap() <= 2);
            }
            let kept = all.iter().flatten().count();
            assert!(kept > 0, "{isa}");
            assert!(isa == "toymin" || kept < count);
            assert_eq!(search(2).candidates, all, "{isa}");
        }
    }

    /// A pair can be right for one pattern, while it applies to no constant for which the
    /// other one has a result: `add` with the upper part of a constant, and a shift.
    #[test]
    fn names_a_pattern_that_was_not_compared_beside_one_that_was() {
        let mut targets = cli::targets().into_iter();
        let (machine, abi) = targets.find(|(m, _)| m.name == "toymin").unwrap();
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let semantics = Semantics::new(&model);
        let mut both = patterns();
        both.retain(|p| ["(add $a #c)", "(shl $a #c)"].contains(&&*p.node.text(&model)));
        let is_shift = both.iter().position(|pattern| pattern.has_distance);
        let is_shift: Patterns = 1 << is_shift.unwrap();
        let both: Vec<_> = both.iter().enumerate().collect();
        assert_eq!(both.len(), 2);
        let shape = both[0].1.shape;
        let samples = samples(shape);
        let wanted = samples.iter().map(|s| Wanted::new(&model, &both, s));
        let wanted: Vec<_> = wanted.collect();
        let filled = |position| {
            let forms = 0..model.syntax.forms.len();
            let all = forms.filter_map(|form| {
                let does = kind(&model, form, position).unwrap();
                Filled::new(&model, &semantics, (form, does), shape, position, &samples).unwrap()
            });
            all.collect::<Vec<_>>()
        };
        let firsts = filled(Position::FirstOfTwo);
        let between = Reads {
            values: Name::Between(0).bit(),
            registers: vec![],
        };
        let trees = trees(&model, &samples, &firsts, &between, &mut BTreeSet::new());
        let mut runner = Runner::new(&model, &samples);
        let mut is_named = false;
        for second in &filled(Position::SecondOfTwo) {
            for choice in 0..second.count() {
                let chosen = second.chosen(choice);
                let uses = chosen.iter().fold(0, |all, choice| all | choice.uses);
                let is_read = names_between(uses) == names_between(between.values);
                if !is_read || !has_result(shape, &chosen) {
                    continue;
                }
                for tree in trees.values() {
                    for group in 0..tree.groups.len() {
                        let mut ready = runner.ready(second, choice, &[]).unwrap();
                        let applies = ready.applies();
                        let mut walk = Walk {
                            model: &model,
                            kind: shape.kind,
                            ready,
                            applies: &applies,
                            wanted: &wanted,
                            tree,
                            runs: 0,
                            never_applied: 0,
                            not_compared: 0,
                            found: vec![],
                        };
                        walk.row(group, 0, 0b11, 0);
                        let add_is_found =
                            walk.found.iter().any(|(_, same)| *same == !is_shift & 0b11);
                        is_named |= add_is_found && walk.not_compared == is_shift;
                    }
                }
                if is_named {
                    return;
                }
            }
        }
        panic!("no pair is right for one and was not compared with the other");
    }

    /// The result must name the right one of two patterns. On toymin, only the bit field has
    /// pairs that were not compared.
    #[test]
    fn names_only_the_pattern_that_was_not_compared() {
        let mut targets = cli::targets().into_iter();
        let (machine, abi) = targets.find(|(m, _)| m.name == "toymin").unwrap();
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let mut both = patterns();
        both.retain(|p| ["(fshl $a $b #c)", "(bfxu $a $b #c)"].contains(&&*p.node.text(&model)));
        assert_eq!(both.len(), 2);
        assert_eq!(both[0].shape, both[1].shape);
        for _ in 0..2 {
            let limits = everything(&[u32::MAX; 2]);
            let found = pairs(&model, &both, limits, &Progress::quiet()).unwrap();
            let named = found.not_compared.iter();
            let named: Vec<_> = named.map(|i| both[*i].node.text(&model)).collect();
            assert_eq!(named, ["(bfxu $a $b #c)"]);
            both.reverse();
        }
    }

    /// Searches only for the pattern of this rule, and hands both to `look`.
    fn search_for<T>(
        isa: &str,
        text: &str,
        look: impl FnOnce(&TargetModel, &Pattern, &Rule, Pairs) -> T,
    ) -> T {
        let mut targets = cli::targets().into_iter();
        let (machine, abi) = targets.find(|(m, _)| m.name == isa).unwrap();
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let rule = &RuleSet::parse(&model, text).unwrap().rules[0];
        let mut patterns = patterns();
        patterns.retain(|pattern| pattern.node == rule.pattern);
        assert_eq!(patterns.len(), 1);
        let limits = everything(&[u32::MAX]);
        let found = pairs(&model, &patterns, limits, &Progress::quiet()).unwrap();
        look(&model, &patterns[0], rule, found)
    }

    /// An address can be odd, and then a load of 16 bits has no defined behavior, in the pattern
    /// and in the first instruction. This must not count against the pair.
    #[test]
    fn keeps_a_pair_that_is_undefined_only_where_the_pattern_is() {
        let text = "select load16u_lh_andi
          (load16u $a)
          LH rd=$t1 imm=0 ra=$a
          ANDI rd=$dst ra=$t1 imm=65535";
        search_for("toyflags", text, |_, _, rule, found| {
            assert!(found.candidates[0].contains(rule));
        });
    }

    /// Both conditions of [`may_be_left_out`] are needed.
    #[test]
    fn leaves_out_a_right_pair_only_if_nothing_says_so() {
        // Of the constants that are tried, it applies only to 0. There, the only input has
        // an odd address, and a store of 16 bits has no defined behavior for it.
        let text = "select store16_sltiu_sh
          (store16 $a #c)
          if c & 65535 == 0
          SLTIU rd=$t1 ra=$a imm=c
          SH rs=$t1 imm=sext(c >> 16, 16) ra=$a";
        search_for("toymin", text, |model, pattern, rule, found| {
            assert!(!found.candidates[0].contains(rule));
            let answer = prove(model, rule, Duration::from_secs(60));
            assert!(matches!(answer, Ok(Answer::Proved)), "{answer:?}");
            let mut samples = samples(pattern.shape);
            assert!(found.not_compared.contains(&0));
            assert!(may_be_left_out(model, rule, &samples, true));
            assert!(!may_be_left_out(model, rule, &samples, false));
            // One more input with an even address says something about it.
            let mut registers = SAMPLES[0];
            registers[0] = 4096;
            samples.push(Sample {
                registers,
                constants: vec![0],
                symbol: 0,
            });
            assert!(!may_be_left_out(model, rule, &samples, true));
        });
        let text = "select sext16_slli_srai
          (sext16 $a)
          SLLI rd=$t1 ra=$a shamt=16
          SRAI rd=$dst ra=$t1 shamt=16";
        search_for("toymin", text, |model, pattern, rule, _| {
            assert!(!may_be_left_out(model, rule, &samples(pattern.shape), true));
        });
    }

    #[test]
    fn leaves_out_pairs_that_agree_by_chance() {
        let is_found = |isa: &str, text: &str| {
            search_for(isa, text, |_, _, rule, found| {
                found.candidates[0].contains(rule)
            })
        };
        // It applies to very few constants, and agrees with the pattern for the registers
        // that each of them gets first.
        assert!(!is_found(
            "lanai",
            "select mulhs_and_ri_lo_sub_ri_hi
              (mulhs $a #c)
              AND_RI_LO rs1=$a imm=32 - c rd=$t1
              SUB_RI_HI rs1=$t1 imm=c - 1 rd=$dst"
        ));
        // `$b` is the size of the bit field, and seldom small.
        assert!(!is_found(
            "lanai",
            "select bfxu_ors_ri_lo_addcs_r_cond
              (bfxu $a #c $b)
              ORS_RI_LO rs1=$b imm=-c rd=r0
              ADDCS_R_COND rs1=$a rs2=r0 rd=$a -> $dst cond=\"ne\""
        ));
        assert!(is_found(
            "lanai",
            "select remu_adds_ri_lo_add_r_cond
              (remu $a #c)
              ADDS_RI_LO rs1=$a imm=-c rd=$t1
              ADD_R_COND rs1=r0 rs2=$a rd=$t1 -> $dst cond=\"ult\""
        ));
        // Without a constant, there are only the registers. These agree with the pattern for
        // all of [`SAMPLES`].
        for wrong in [
            "select sext16_slli_srai
              (sext16 $a)
              SLLI rd=$t1 ra=$a shamt=15
              SRAI rd=$dst ra=$t1 shamt=15",
            "select lts_slli_sltu
              (lts $a 0)
              SLLI rd=$t1 ra=$a shamt=2
              SLTU rd=$dst ra=$t1 rb=$a",
            "select ne_ori_slt
              (ne $a -1)
              ORI rd=$t1 ra=$a imm=31
              SLT rd=$dst ra=$a rb=$t1",
        ] {
            assert!(!is_found("toymin", wrong), "{wrong}");
        }
        assert!(is_found(
            "toymin",
            "select sext16_slli_srai
              (sext16 $a)
              SLLI rd=$t1 ra=$a shamt=16
              SRAI rd=$dst ra=$t1 shamt=16"
        ));
    }

    #[test]
    fn leaves_out_only_wrong_pairs() {
        // They differ in byte order, flags, sizes, and registers that are read and
        // written.
        for isa in ["toymin", "toyshort", "toyflags", "toymixed"] {
            check(isa);
        }
    }
}
