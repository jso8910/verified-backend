//! Runs rules on random inputs and compares both sides.
//!
//! This finds mistakes in rules. It proves nothing, so a rule that passes is
//! still unproved.
pub mod given;

use std::{
    cell::RefCell,
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
    fmt::{self, Display, Formatter},
    time::{Duration, Instant},
};

use isa_abi::elf::{ByteOrder, Formula};
use isa_spec::{
    bit::BitPattern,
    evaluator::{
        EvalError, Fault, PcConvention, PreparedInstruction, ReadState, State,
        evaluate_with_endianness,
    },
    instruction_semantics::{Expr, constant, read_memory},
    isa_specification::{ArchitecturalRegister, DecodeIndex},
    machine::{Endianness, word_to_bits},
    semantic_matching::{BitWord, MachineState},
    syntax::OperandKind,
};
use model::{TargetModel, Write, places::selector};
use rand::{
    RngExt, SeedableRng,
    rngs::StdRng,
    seq::{IndexedRandom, IteratorRandom},
};

use crate::{
    Action, Node, Operand, Place, PoolValue, Rule, Step,
    check::pool_address,
    choices::{Assignment, Compiler, Pick, SameName},
    number::{Constants, Number},
    operation::Meaning,
    registers::Registers,
    select::{operand_value, placeholder},
    stack_pointer::{can_be_end, is_safe},
    tree::{Access, Side, Source, describe},
};

/// How many random inputs to try before a rule applies to one. Fewer say nothing
/// about how rarely it applies.
const ATTEMPTS: usize = 5000;

/// Nearly all inputs are skipped if there are more than this many for each one that
/// passes. The hand-written rules skip up to 257, see `docs/rules.md`.
const NEARLY_ALL: usize = 1000;

/// If a rule passed near its numbers, the other inputs stop after [`ATTEMPTS`] skipped ones
/// if fewer than this many passed: the ratio of [`NEARLY_ALL`].
const FEW: usize = ATTEMPTS / NEARLY_ALL;

/// In an example, how the compiler inserts the rule: with one register for each value,
/// or with new ones for each instruction.
pub const INSERTED_AS_ONE: &str = "inserted as one pseudo-instruction";
pub const INSERTED_SEPARATELY: &str = "inserted as separate instructions";

/// How often the compiler chooses new registers for each instruction. This costs next to
/// nothing: all hand-written rules together, with 1,000 inputs each, took 127 and 135 s
/// of processor time, and 131 and 121 s when each value always had one register.
const NEW_REGISTERS: f64 = 0.5;

/// Every run gets the same inputs.
pub const SEED: u64 = 1;

/// The reasons to skip an input to which the rule applies.
const NO_BEHAVIOR: &str = "the behavior of the pattern is not defined";
const NO_RESULT: &str = "the result of the pattern is not defined";

/// How many inputs counted, and how many were skipped for each reason.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Inputs {
    /// The rule applied, the pattern had a defined result, and both sides agreed.
    pub passed: usize,
    pub skips: BTreeMap<String, usize>,
    /// What the sums above hide, if the rule has numbers of its own. Then they are those
    /// of two tests.
    pub notices: Vec<Notice>,
}

/// The two tests of a rule with numbers of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// Its inputs are often the numbers in the rule and those next to them.
    NearItsNumbers,
    /// It gets the same inputs as a rule without numbers.
    Others,
}

/// Something about the two tests of a rule that is no error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    /// The rule passed, but so few of the others count that they show next to nothing.
    /// The rule can be wrong wherever it applies far from its numbers.
    OnlyNearItsNumbers {
        near: usize,
        others: usize,
        skipped: usize,
    },
    /// The time was up before this test had enough inputs.
    NotFinished {
        part: Part,
        passed: usize,
        skipped: usize,
    },
}

impl Display for Notice {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        match self {
            Self::OnlyNearItsNumbers {
                near,
                others,
                skipped,
            } => write!(
                f,
                "it passed only near its own numbers: {near} inputs passed there, and with \
                 other inputs, {others} passed and {skipped} were skipped"
            ),
            Self::NotFinished {
                part,
                passed,
                skipped,
            } => {
                let part = match part {
                    Part::NearItsNumbers => "near its own numbers",
                    Part::Others => "with other inputs",
                };
                write!(
                    f,
                    "the test {part} was not finished in time: {passed} passed, {skipped} skipped"
                )
            }
        }
    }
}

impl Inputs {
    pub fn skipped(&self) -> usize {
        self.skips.values().sum()
    }

    /// The skipped inputs for which the pattern was not defined, although the rule
    /// applied.
    pub fn undefined(&self) -> usize {
        let reasons = [NO_BEHAVIOR, NO_RESULT].iter();
        reasons.filter_map(|reason| self.skips.get(*reason)).sum()
    }

    /// That the rule passed only near its own numbers.
    pub fn only_near(&self) -> Option<&Notice> {
        let mut notices = self.notices.iter();
        notices.find(|notice| matches!(notice, Notice::OnlyNearItsNumbers { .. }))
    }
}

/// The most frequent reason is first.
impl Display for Inputs {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        write!(f, "{} passed, {} skipped", self.passed, self.skipped())?;
        let mut skips: Vec<_> = self.skips.iter().collect();
        skips.sort_by_key(|(_, count)| Reverse(**count));
        for (index, (reason, count)) in skips.into_iter().enumerate() {
            let before = if index == 0 { ": " } else { ", " };
            write!(f, "{before}{reason} ({count})")?;
        }
        Ok(())
    }
}

/// Why a rule did not pass. Only an example says that the rule is wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The rule is wrong for the inputs in this text.
    Example(String),
    /// It applied to none of the inputs.
    NeverApplied(Inputs),
    /// It applied to so few of the inputs that they show next to nothing.
    NearlyAllSkipped(Inputs),
    /// The time was up before the last run.
    Timeout(Inputs),
    /// The tester could not calculate something. Neither side is to blame.
    Error(String),
}

impl Failure {
    /// The inputs that were tried, if there were too few that count.
    pub fn inputs(&self) -> Option<&Inputs> {
        match self {
            Self::NeverApplied(inputs) | Self::NearlyAllSkipped(inputs) | Self::Timeout(inputs) => {
                Some(inputs)
            }
            Self::Example(_) | Self::Error(_) => None,
        }
    }
}

impl Display for Failure {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        match self {
            Self::Example(text) => f.write_str(text),
            Self::NeverApplied(inputs) => {
                write!(
                    f,
                    "it could not be tested, because it applied to none of the random inputs: {inputs}"
                )
            }
            Self::NearlyAllSkipped(inputs) => {
                write!(
                    f,
                    "it could hardly be tested, because nearly all random inputs were skipped: {inputs}"
                )
            }
            Self::Timeout(inputs) => write!(f, "the random tests took too long: {inputs}"),
            Self::Error(error) => write!(f, "the random tester cannot run it: {error}"),
        }
    }
}

/// What is asked about a rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum About {
    /// Whether it does what the pattern does. If it names the stack pointer as its
    /// result, this includes the other question.
    Rule,
    /// Whether the compiler may put its result in the stack pointer. See
    /// [`crate::stack_pointer`].
    StackPointer,
}

impl About {
    /// The choices of registers that the question is about.
    pub fn registers(self, model: &TargetModel, rule: &Rule) -> Result<Registers, String> {
        let registers = Registers::new(model, rule)?;
        Ok(match self {
            Self::Rule => registers,
            Self::StackPointer => registers.with_result_in(model.abi.registers.stack_pointer),
        })
    }
}

/// Why a run gave no result.
enum Stop {
    /// The rule does not apply to these inputs.
    Skip(String),
    /// The rule is wrong for these inputs.
    Mistake(String),
    /// See [`Failure::Error`].
    Error(String),
}

/// Whatever fails without a word about the rule is an error of the tester.
impl From<String> for Stop {
    fn from(error: String) -> Self {
        Self::Error(error)
    }
}

/// Runs a rule until it has passed for `runs` inputs, and twice if it has numbers of
/// its own: first with inputs near these numbers, and then with others. The error
/// describes the first difference, or why there were not enough inputs.
pub fn test(model: &TargetModel, rule: &Rule, runs: usize) -> Result<Inputs, Failure> {
    test_within(model, rule, About::Rule, runs, Duration::MAX)
}

/// Like [`test`], for either question, but stops after about `limit`. Each of the two
/// tests gets half of the time, and what the other one leaves. The inputs are the same
/// ones every time, but how many of them there is time for depends on the computer.
pub fn test_within(
    model: &TargetModel,
    rule: &Rule,
    about: About,
    runs: usize,
    limit: Duration,
) -> Result<Inputs, Failure> {
    let mut compiler = Compiler::new(model, rule);
    compiler.same_name = SameName::TwoRegisters;
    let tester = Tester {
        model,
        decoder: &model.machine.isa.decode_index(),
        rule,
        about,
        compiler,
        runs,
        start: Instant::now(),
    };
    // Apart from each other, so that no input near the numbers takes the place of another.
    let mut others = Trial::new(&[]);
    let numbers = numbers_of(rule);
    if numbers.is_empty() {
        tester.run(&mut others, limit)?;
        let is_late = !tester.is_finished(&others);
        return tester.verdict(others, is_late);
    }
    let mut near = Trial::new(&numbers);
    tester.run(&mut near, limit / 2)?;
    // Then the rule is tested, and hardly any other input may exist. If the inputs near its
    // numbers were not enough, the others have to go on.
    others.stops_early = near.inputs.passed >= runs;
    tester.run(&mut others, limit)?;
    // It goes on where it stopped, or does nothing if it is finished.
    tester.run(&mut near, limit)?;

    let mut all = Trial::new(&[]);
    let both = &mut all.inputs;
    for (part, trial) in [(Part::NearItsNumbers, &near), (Part::Others, &others)] {
        both.passed += trial.inputs.passed;
        for (reason, count) in &trial.inputs.skips {
            *both.skips.entry(reason.clone()).or_default() += count;
        }
        if !tester.is_finished(trial) {
            both.notices.push(Notice::NotFinished {
                part,
                passed: trial.inputs.passed,
                skipped: trial.inputs.skipped(),
            });
        }
    }
    let is_late = !both.notices.is_empty();
    let mut both = tester.verdict(all, is_late)?;
    let is_late = !tester.is_finished(&others);
    if let Err(Failure::NeverApplied(few) | Failure::NearlyAllSkipped(few)) =
        tester.verdict(others, is_late)
    {
        both.notices.push(Notice::OnlyNearItsNumbers {
            near: near.inputs.passed,
            others: few.passed,
            skipped: few.skipped(),
        });
    }
    Ok(both)
}

/// One test of a rule, which can go on after a pause with the inputs that come next.
struct Trial<'n> {
    /// See [`random_input`].
    numbers: &'n [u32],
    rng: StdRng,
    inputs: Inputs,
    /// The last inputs again, but an operand is equal to another value of the rule.
    equal: Option<Case>,
    /// Whether [`FEW`] counts.
    stops_early: bool,
}

impl<'n> Trial<'n> {
    fn new(numbers: &'n [u32]) -> Self {
        Self {
            numbers,
            rng: StdRng::seed_from_u64(SEED),
            inputs: Inputs::default(),
            equal: None,
            stops_early: false,
        }
    }

    /// Why no more inputs are tried, although the rule has not passed for `runs` yet.
    fn why_to_stop(&self, runs: usize, is_late: bool) -> Option<fn(Inputs) -> Failure> {
        let Inputs { passed, .. } = self.inputs;
        let skipped = self.inputs.skipped();
        if skipped >= ATTEMPTS {
            if passed == 0 {
                return Some(Failure::NeverApplied);
            }
            // Until the time is up, all runs that are still missing could pass.
            let wanted = if is_late { passed } else { runs };
            if skipped > NEARLY_ALL * wanted || (self.stops_early && passed < FEW) {
                return Some(Failure::NearlyAllSkipped);
            }
        }
        is_late.then_some(Failure::Timeout)
    }
}

/// What stays the same for all inputs of a rule.
struct Tester<'t> {
    model: &'t TargetModel<'t>,
    decoder: &'t DecodeIndex<'t>,
    rule: &'t Rule,
    about: About,
    compiler: Compiler<'t>,
    runs: usize,
    start: Instant,
}

impl Tester<'_> {
    /// Tries inputs until the rule has passed for enough of them, until more would show
    /// next to nothing, or until this time after the start. An error is an example, or one
    /// of the tester.
    fn run(&self, trial: &mut Trial, until: Duration) -> Result<(), Failure> {
        // A value between two instructions is never in the stack pointer, so only one
        // register for each value says something about that question.
        // The prover asks about new registers for every rule, also if it becomes one
        // pseudo-instruction today.
        let can_be_new = self.about == About::Rule && !self.rule.steps().is_empty();
        let sp = self.model.abi.registers.stack_pointer;
        let result = (self.about == About::StackPointer).then_some(sp);
        let is_enough = |trial: &Trial| {
            let is_late = self.start.elapsed() >= until;
            trial.inputs.passed >= self.runs || trial.why_to_stop(self.runs, is_late).is_some()
        };
        while !is_enough(trial) {
            let Trial {
                numbers,
                rng,
                inputs,
                equal,
                ..
            } = &mut *trial;
            let (case, is_new, is_last) = match equal.take() {
                Some(case) => (case, true, true),
                None => {
                    let assignment = assign(&self.compiler, result, rng);
                    let assignment = assignment.map_err(Failure::Error)?;
                    let mut case = Case::random(self.model, self.rule, assignment, numbers, rng);
                    case.about = self.about;
                    (
                        case,
                        can_be_new && rng.random_bool(NEW_REGISTERS),
                        rng.random(),
                    )
                }
            };
            let again = (is_new && !is_last).then(|| case.clone());
            let compiler = is_new.then_some(&self.compiler);
            match case.run(self.model, self.decoder, self.rule, compiler, rng) {
                Ok(values) => {
                    inputs.passed += 1;
                    *equal = again.map(|case| case.with_one_of(&values, rng));
                }
                Err(Stop::Skip(reason)) => *inputs.skips.entry(reason).or_default() += 1,
                Err(Stop::Mistake(mistake)) => return Err(Failure::Example(mistake)),
                Err(Stop::Error(error)) => return Err(Failure::Error(error)),
            }
        }
        Ok(())
    }

    /// Whether it stopped for another reason than the time.
    fn is_finished(&self, trial: &Trial) -> bool {
        trial.inputs.passed >= self.runs || trial.why_to_stop(self.runs, false).is_some()
    }

    /// What these inputs show about the rule. `is_late` if there was no time for more.
    fn verdict(&self, trial: Trial, is_late: bool) -> Result<Inputs, Failure> {
        if trial.inputs.passed >= self.runs {
            return Ok(trial.inputs);
        }
        let why = trial.why_to_stop(self.runs, is_late);
        Err(why.expect("each test stopped for a reason")(trial.inputs))
    }
}

/// Registers that hold something already show the most mistakes, so they are frequent.
impl Pick for StdRng {
    fn pick(&mut self, preferred: usize, all: usize) -> usize {
        let is_preferred = preferred > 0 && self.random();
        self.random_range(0..if is_preferred { preferred } else { all })
    }

    fn may_share(&mut self) -> bool {
        self.random_range(0..8) == 0
    }
}

/// One register for each value. The operands of the pattern get the values that are in
/// their registers, so those in one register are equal.
pub fn assign(
    compiler: &Compiler,
    result: Option<ArchitecturalRegister>,
    rng: &mut StdRng,
) -> Result<Assignment, String> {
    let mut attempts = (0..100).map(|_| compiler.whole(|_, _| true, result, rng));
    let found = attempts.find_map(|assignment| assignment);
    found.ok_or_else(|| "there are too few registers for its values".into())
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

/// The numbers in a rule's pattern, condition and action, and the two next to each,
/// cut to 32 bits. A narrow condition is true only near these, and many mistakes are
/// at the last number that a condition or an operand allows.
fn numbers_of(rule: &Rule) -> Vec<u32> {
    let mut numbers = BTreeSet::new();
    let mut add = |number: &Number| {
        number.visit_known(&mut |value| {
            numbers.extend([-1, 0, 1].map(|distance| value.wrapping_add(distance) as u32));
        });
    };
    rule.condition.iter().for_each(&mut add);
    let mut add_node = |node: &Node| {
        if let Node::Number(number) = node {
            add(number);
        }
    };
    rule.pattern.visit(&mut add_node);
    match &rule.action {
        Action::Rewrite(replacement) | Action::Combine(replacement) => {
            replacement.visit(&mut add_node)
        }
        Action::Select(steps) => {
            for operand in steps.iter().flat_map(|step| &step.operands) {
                if let Operand::Number(number)
                | Operand::Named(number)
                | Operand::Pool(PoolValue::Number(number)) = operand
                {
                    add(number);
                }
            }
        }
    }
    numbers.into_iter().collect()
}

/// One of `numbers` in a quarter of the cases, if there are any, and otherwise a
/// random word.
fn random_input(numbers: &[u32], rng: &mut StdRng) -> u32 {
    if !numbers.is_empty() && rng.random_range(0..4) == 0 {
        return numbers[rng.random_range(0..numbers.len())];
    }
    random_word(rng)
}

/// The registers that the compiler chooses for a rule.
#[derive(Clone, Debug)]
pub enum Chosen {
    /// Every value stays in one register. Only the old value of a changed operand is
    /// copied.
    ForEachValue(Assignment),
    /// Every operand of every instruction has its own, `None` if it is no register.
    /// The compiler puts the values that an instruction needs there just before it.
    /// So two operands with the same value can be in two registers.
    ForEachOperand(Vec<Vec<Option<ArchitecturalRegister>>>),
}

/// Where one instruction is, and the word that it uses.
#[derive(Clone, Debug, Default)]
pub struct Placement {
    /// The instruction's own address.
    pub address: u32,
    /// The address of the word near the code that it loads. `None` if it loads
    /// none, or for a random one.
    pub pool: Option<u32>,
    /// Flags that other instructions change just before it. Only if every operand has a
    /// register of its own, because nothing comes between the instructions otherwise.
    pub flags: Vec<(ArchitecturalRegister, bool)>,
}

/// Everything that decides what both sides of a rule do.
#[derive(Clone, Debug)]
pub struct Case {
    pub about: About,
    /// One for each instruction.
    pub placements: Vec<Placement>,
    pub registers: Chosen,
    /// Of the pattern's registers.
    pub values: BTreeMap<String, u32>,
    pub constants: Constants,
    /// Of symbols and labels.
    pub addresses: BTreeMap<String, u32>,
    /// Bytes that the pattern uses and that are not here get random values.
    pub before: MachineState,
    /// What registers get where the manual does not say it. Any that is not here is random.
    pub unknown: Vec<UnknownValue>,
}

/// A value that an instruction gives a register, and that nobody knows before.
#[derive(Clone, Debug)]
pub struct UnknownValue {
    /// The position of the instruction in the rule.
    pub instruction: usize,
    /// The selector of the register.
    pub register: BitWord,
    pub value: BitWord,
}

impl Case {
    /// `numbers` are those of [`numbers_of`].
    fn random(
        model: &TargetModel,
        rule: &Rule,
        assignment: Assignment,
        numbers: &[u32],
        rng: &mut StdRng,
    ) -> Self {
        let machine = model.machine;
        let mut before = MachineState::default();
        for register in &machine.isa.registers {
            let constant = model.abi.registers.constant(*register);
            let value = constant.unwrap_or_else(|| match register.width {
                32 => random_input(numbers, rng),
                _ => rng.random::<bool>().into(),
            });
            set(&mut before, *register, value);
        }
        let aligned = |value: u32, alignment: u32| value / alignment * alignment;
        let mut sp = aligned(rng.random(), model.abi.stack_alignment);
        // Where a call pushes the return address, a function starts below that.
        let pushed = model.abi.registers.return_address.pushed_bytes();
        if pushed > 0 && rng.random() {
            sp = sp.wrapping_sub(pushed);
        }
        set(&mut before, machine.isa.sp.register, sp);

        let step = machine.instruction_alignment;
        // Some branches only reach low addresses.
        let start = aligned(rng.random::<u32>() >> rng.random_range(1..16), step);
        let mut values = BTreeMap::new();
        let mut constants = Constants::new();
        let mut addresses = BTreeMap::new();
        rule.pattern.visit(&mut |node| match node {
            Node::Register(name) => {
                values.insert(name.clone(), get(&before, assignment[name]));
            }
            Node::Constant(name) => {
                constants.insert(name.clone(), (random_input(numbers, rng) as i32).into());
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
        let mut own = start;
        let placements = rule.steps().iter().map(|step| {
            let address = own;
            own = own.wrapping_add(model.instructions[step.form].size.into());
            Placement {
                address,
                ..Placement::default()
            }
        });
        let placements = placements.collect();
        Self {
            about: About::Rule,
            placements,
            registers: Chosen::ForEachValue(assignment),
            values,
            constants,
            addresses,
            before,
            unknown: vec![],
        }
    }

    /// Gives one of these values to an operand of the pattern. Two operands of an
    /// instruction can be in one register only if they are equal, and what an instruction
    /// calculates from random values nearly never is equal to another one.
    fn with_one_of(mut self, values: &[u32], rng: &mut StdRng) -> Self {
        let input = self.values.values_mut().choose(rng);
        if let (Some(input), Some(value)) = (input, values.choose(rng)) {
            *input = *value;
        }
        self
    }

    /// If `compiler` is there, it chooses an order, and new registers for each
    /// instruction. Returns the values that the rule had in registers then.
    fn run(
        mut self,
        model: &TargetModel,
        decoder: &DecodeIndex,
        rule: &Rule,
        compiler: Option<&Compiler>,
        rng: &mut StdRng,
    ) -> Result<Vec<u32>, Stop> {
        let count = rule.steps().len();
        if compiler.is_some() {
            self.registers = Chosen::ForEachOperand(vec![vec![]; count]);
        }
        let order = (0..count).collect();
        Run::new(model, decoder, rule, compiler, order, self, rng.random()).run()
    }

    /// The value of a register before the rule.
    pub fn before_of(&self, register: ArchitecturalRegister) -> u32 {
        get(&self.before, register)
    }

    /// Runs both sides of the rule for these inputs. The error is one of the tester.
    pub fn judge(self, model: &TargetModel, rule: &Rule) -> Result<Judgment, String> {
        let decoder = model.machine.isa.decode_index();
        let mut rng = StdRng::seed_from_u64(SEED);
        match self.run(model, &decoder, rule, None, &mut rng) {
            Ok(_) => Ok(Judgment::Counted),
            Err(Stop::Skip(reason)) => Ok(Judgment::Skipped(reason)),
            Err(Stop::Mistake(mistake)) => Ok(Judgment::Mistake(mistake)),
            Err(Stop::Error(error)) => Err(error),
        }
    }

    /// What a rule does wrong here, in words. `None` if both sides agree, or if
    /// the rule does not apply.
    pub fn mistake(self, model: &TargetModel, rule: &Rule) -> Result<Option<String>, String> {
        Ok(match self.judge(model, rule)? {
            Judgment::Mistake(mistake) => Some(mistake),
            Judgment::Counted | Judgment::Skipped(_) => None,
        })
    }
}

/// What the evaluator says about a rule and one input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Judgment {
    /// The rule applies, the pattern has a defined result, and both sides agree.
    Counted,
    /// The input says nothing about the result, for this reason.
    Skipped(String),
    /// The rule does this wrong.
    Mistake(String),
}

struct Run<'r> {
    model: &'r TargetModel<'r>,
    decoder: &'r DecodeIndex<'r>,
    rule: &'r Rule,
    /// Chooses new registers for each instruction, just before it runs.
    compiler: Option<&'r Compiler<'r>>,
    /// The instructions in the order in which they run.
    order: Vec<usize>,
    /// What the rule had in registers, if `compiler` is there.
    values: Vec<u32>,
    case: Case,
    /// What the pattern has loaded, for messages.
    loaded: Vec<(u32, u32)>,
    /// The values of the stack pointer, from the one before the rule on.
    stack_pointer: Vec<u32>,
    /// For the contents of memory.
    rng: StdRng,
    unknown: RefCell<UnknownValues>,
}

/// Chooses the values that the manual does not say. Each time that an instruction asks, it
/// gets a new one.
#[derive(Clone)]
struct UnknownValues {
    /// Those that are chosen already.
    used: Vec<UnknownValue>,
    /// Those of the case, each for the first time that its instruction asks for its register,
    /// and so on.
    given: Vec<UnknownValue>,
    seed: u64,
}

impl UnknownValues {
    fn choose(&mut self, instruction: usize, register: BitWord, width: u16) -> BitWord {
        let is_it = |v: &&UnknownValue| v.instruction == instruction && v.register == register;
        let asked = self.used.iter().filter(is_it).count();
        let given = self.given.iter().filter(is_it).nth(asked);
        let value = given.map(|given| given.value);
        let value = value.unwrap_or_else(|| {
            let seed = self.seed.wrapping_add(self.used.len() as u64);
            BitWord::new(StdRng::seed_from_u64(seed).random(), width)
        });
        self.used.push(UnknownValue {
            instruction,
            register,
            value,
        });
        value
    }
}

impl<'r> Run<'r> {
    fn new(
        model: &'r TargetModel<'r>,
        decoder: &'r DecodeIndex<'r>,
        rule: &'r Rule,
        compiler: Option<&'r Compiler<'r>>,
        order: Vec<usize>,
        case: Case,
        seed: u64,
    ) -> Self {
        Self {
            model,
            decoder,
            rule,
            compiler,
            order,
            values: vec![],
            loaded: vec![],
            stack_pointer: vec![],
            rng: StdRng::seed_from_u64(seed),
            unknown: RefCell::new(UnknownValues {
                used: vec![],
                given: case.unknown.clone(),
                // Other numbers than those of memory.
                seed: !seed,
            }),
            case,
        }
    }

    fn run(mut self) -> Result<Vec<u32>, Stop> {
        let rule = self.rule;
        if !self.rule.applies(self.model, &self.case.constants)? {
            return Err(Stop::Skip(
                "the condition is false or a constant does not fit an operand".into(),
            ));
        }
        // This also creates the memory that the pattern uses. An instruction that
        // uses other memory fails.
        let pattern = self.evaluate(&rule.pattern, Side::Pattern)?;
        if !pattern.has_behavior {
            return Err(Stop::Skip(NO_BEHAVIOR.into()));
        }
        for (address, bytes) in &pattern.loads {
            let value = memory(self.model, &self.case.before, *address, *bytes);
            self.loaded.push((*address, value));
        }
        let mut problems = vec![];
        let actual = match &rule.action {
            Action::Rewrite(node) | Action::Combine(node) => {
                let actual = self.evaluate(node, Side::Replacement)?;
                if !actual.has_behavior || pattern.has_result && !actual.has_result {
                    return Err(self.mistake("it has no defined result", &pattern.outcome, &[]));
                }
                let stores = actual.outcome.stores();
                self.compare_accesses(&pattern, &actual.loads, &stores, &mut problems);
                actual.outcome
            }
            Action::Select(steps) => self.execute(steps, &pattern, &mut problems)?,
        };
        let sp = self.model.abi.registers.stack_pointer;
        if self.case.about == About::StackPointer || rule.into == Some(sp) {
            let values = self.stack_pointer.iter();
            let values: Vec<_> = values.map(|v| constant((*v).into(), 32)).collect();
            let is_safe = self.calculate(&is_safe(self.model, &values))? != 0;
            let shown: Vec<_> = self
                .stack_pointer
                .iter()
                .map(|v| format!("{v:#x}"))
                .collect();
            let problem = format!(
                "it moves the stack pointer in unsafe steps: {}",
                shown.join(", ")
            );
            if self.case.about == About::StackPointer {
                if !is_safe {
                    return Err(Stop::Mistake(format!("{problem}, for {}", self.inputs())));
                }
                for value in [values.first(), values.last()].into_iter().flatten() {
                    if self.calculate(&can_be_end(self.model, value))? == 0 {
                        return Err(Stop::Skip("the stack pointer is not aligned".into()));
                    }
                }
                return match pattern.has_result {
                    true => Ok(self.values),
                    false => Err(undefined_result()),
                };
            }
            if !is_safe {
                problems.push(problem);
            }
        }
        let is_wrong = pattern.has_result && actual != pattern.outcome;
        if is_wrong || !problems.is_empty() {
            return Err(self.mistake(&format!("it gives {actual}"), &pattern.outcome, &problems));
        }
        match pattern.has_result {
            true => Ok(self.values),
            // Only what happens besides the result was tested.
            false => Err(undefined_result()),
        }
    }

    /// Every access must be one of the pattern, also where its result is undefined.
    fn compare_accesses(
        &self,
        pattern: &Known,
        loads: &[(u32, u16)],
        stores: &[(u32, u16)],
        problems: &mut Vec<String>,
    ) {
        if !are_same(&pattern.outcome.stores(), stores) {
            problems.push("it changed other memory".into());
        }
        if !are_same(&pattern.loads, loads) {
            problems.push("it loads something else".into());
        }
    }

    fn mistake(&self, actual: &str, expected: &Outcome, problems: &[String]) -> Stop {
        let problems = match problems {
            [] => String::new(),
            _ => format!(", and {}", problems.join(", and ")),
        };
        let inputs = self.inputs();
        Stop::Mistake(format!(
            "{actual} instead of {expected}{problems}, for {inputs}"
        ))
    }

    /// Everything that the outcome depends on, for an error message.
    fn inputs(&self) -> String {
        let case = &self.case;
        let mut inputs = vec![];
        self.rule.pattern.visit(&mut |node| {
            let input = match node {
                Node::Register(name) => format!("${name} = {:#x}", case.values[name]),
                Node::Fixed(register) => {
                    let value = get(&case.before, *register);
                    format!("{} = {value:#x}", self.name(*register))
                }
                Node::Constant(name) => format!("#{name} = {:#x}", case.constants[name] as u32),
                Node::Symbol(name) | Node::Label(name) => {
                    format!("@{name} = {:#x}", case.addresses[name])
                }
                _ => return,
            };
            if !inputs.contains(&input) {
                inputs.push(input);
            }
        });
        for (address, value) in &self.loaded {
            inputs.push(format!("{value:#x} in memory at {address:#x}"));
        }
        for unknown in &self.unknown.borrow().used {
            inputs.push(format!(
                "instruction {} gives {} the unknown value {:#x}",
                unknown.instruction + 1,
                self.named(unknown.register),
                unknown.value.value
            ));
        }
        // A rule must be right in both ways, and can be wrong in only one.
        if !self.rule.steps().is_empty() {
            inputs.push(match case.registers {
                Chosen::ForEachValue(_) => INSERTED_AS_ONE.into(),
                Chosen::ForEachOperand(_) => INSERTED_SEPARATELY.into(),
            });
        }
        let code_at = |placement: &Placement| format!("code at {:#x}", placement.address);
        match &case.registers {
            Chosen::ForEachValue(assignment) => {
                let registers = assignment.iter();
                inputs.extend(registers.map(|(name, r)| format!("${name} in {}", self.name(*r))));
                inputs.extend(case.placements.first().map(code_at));
            }
            Chosen::ForEachOperand(registers) => {
                if !self.order.is_sorted() {
                    let order: Vec<_> = self.order.iter().map(|i| (i + 1).to_string()).collect();
                    inputs.push(format!("instructions in the order {}", order.join(" ")));
                }
                let steps = self.rule.steps().iter().zip(registers);
                for (index, (step, registers)) in steps.enumerate() {
                    if registers.len() < step.operands.len() {
                        // It did not run.
                        continue;
                    }
                    let names = self.model.syntax.forms[step.form].operands.iter();
                    let names = names.map(|operand| &operand.operand.name);
                    let mut named = vec![];
                    for ((operand, register), name) in
                        step.operands.iter().zip(registers).zip(names)
                    {
                        if let (Some(Place::Virtual(value)), Some(register)) =
                            (operand.register(), register)
                        {
                            named.push((value, name, *register));
                        }
                    }
                    // The operands of a value stay in their order.
                    named.sort_by_key(|(value, ..)| *value);
                    let mut parts: Vec<_> = named
                        .into_iter()
                        .map(|(value, name, r)| format!("${value} in {} (`{name}`)", self.name(r)))
                        .collect();
                    parts.push(code_at(&case.placements[index]));
                    let number = index + 1;
                    inputs.push(format!("instruction {number} with {}", parts.join(", ")));
                }
            }
        }
        inputs.join(", ")
    }

    /// A rule must not use a number that has no value, such as a shift by 64.
    fn number(&self, number: &Number) -> Result<u32, Stop> {
        let value = number.evaluate(&self.case.constants);
        let value =
            value.map_err(|error| Stop::Mistake(format!("{error}, for {}", self.inputs())))?;
        Ok(value as u32)
    }

    fn name(&self, register: ArchitecturalRegister) -> &str {
        let role = self.model.abi.registers.get(register);
        role.map_or("the PC", |role| &role.name)
    }

    /// The name of the register with this selector.
    fn named(&self, wanted: BitWord) -> &str {
        let mut all = self.model.machine.isa.registers.iter();
        let register = all.find(|register| selector(**register) == wanted);
        register.map_or("a register without a name", |register| self.name(*register))
    }

    fn evaluate(&mut self, node: &Node, side: Side) -> Result<Known, Stop> {
        let tree = describe(node, side, self.model.machine.strict_alignment, self)?;
        let loads = tree.loads.iter();
        let loads = loads.map(|load| Ok((self.calculate(&load.address)?, load.bytes)));
        Ok(Known {
            loads: loads.collect::<Result<_, Stop>>()?,
            has_result: self.calculate(&tree.has_result)? != 0,
            has_behavior: self.calculate(&tree.has_behavior)? != 0,
            outcome: match tree.meaning {
                Meaning::Value(value) => Outcome::Value(self.calculate(&value)?),
                Meaning::Branch(condition) => Outcome::Branch(self.calculate(&condition)? != 0),
                Meaning::Store { address, value } => Outcome::Store {
                    address: self.calculate(&address)?,
                    bytes: value.expr_width().expect("a store has a width") / 8,
                    value: self.calculate(&value)?,
                },
            },
        })
    }

    fn calculate(&self, expression: &Expr) -> Result<u32, Stop> {
        let endianness = self.model.machine.data_endianness;
        let value = evaluate_with_endianness(expression, &self.case.before, endianness);
        Ok(value.map_err(|e| e.to_string())?.value as u32)
    }

    /// Gives random contents to bytes that do not exist yet.
    fn create_memory(&mut self, address: u32, bytes: u16) {
        for offset in 0..bytes {
            let address = address.wrapping_add(offset.into());
            let byte = BitWord::new(self.rng.random::<u8>().into(), 8);
            let memory = &mut self.case.before.memory;
            memory.entry((address.into(), 8)).or_insert(byte);
        }
    }

    /// Runs the instructions. Returns what they did in the terms of the pattern,
    /// and adds everything else that they did to `problems`.
    fn execute(
        &mut self,
        steps: &[Step],
        pattern: &Known,
        problems: &mut Vec<String>,
    ) -> Result<Outcome, Stop> {
        let machine = self.model.machine;
        let pc = machine.isa.pc;
        self.reorder();
        let mut pools = vec![];
        let numbers = (0..steps.len()).map(|index| self.numbers(index, &mut pools));
        let numbers: Vec<_> = numbers.collect::<Result<_, Stop>>()?;

        let mut state = self.case.before.clone();
        let sp = self.model.abi.registers.stack_pointer;
        self.stack_pointer.push(get(&state, sp));
        // What each place holds, if the compiler moves values between
        // instructions.
        let mut places: Vec<(Place, u32)> = vec![];
        for (name, value) in &self.case.values {
            places.push((Place::Virtual(name.clone()), *value));
        }
        for role in &self.model.abi.registers.roles {
            places.push((Place::Fixed(role.register), get(&state, role.register)));
        }
        let mut loads = vec![];
        let mut stores = vec![];
        let mut target = None;
        // The address after the last instruction and its delay slots.
        let mut end = 0;
        let is_branch = matches!(pattern.outcome, Outcome::Branch(_));
        for (position, index) in self.order.clone().into_iter().enumerate() {
            let step = &steps[index];
            let facts = &self.model.instructions[step.form];
            let own = self.case.placements[index].address;
            if let (Some(compiler), Chosen::ForEachOperand(all)) =
                (self.compiler, &mut self.case.registers)
            {
                let value = |place: &Place| held(&places, place).expect("it is written before");
                let chosen = compiler.separate(&self.order, position, value, &mut self.rng);
                all[index] =
                    chosen.ok_or_else(|| Stop::Skip("too few registers are free".into()))?;
            }
            let ran = self.step(index, &numbers[index], &mut state, &mut places);
            let ran = ran.map_err(|error| self.failed(step, error))?;
            target = ran.target;
            self.stack_pointer.extend(ran.stack_pointer);
            for selector in ran.changed {
                let known = ran
                    .may_change
                    .iter()
                    .any(|r| self::selector(*r) == selector);
                // Every step also writes the PC, which `target` is about.
                if !known && selector != self::selector(pc) {
                    problems.push(format!("it changed {}", self.named(selector)));
                }
            }
            for (address, bytes, is_store) in ran.accesses {
                match is_store {
                    true => stores.push((address, bytes)),
                    false if pools.contains(&(index, address)) && bytes == 4 => {}
                    false => loads.push((address, bytes)),
                }
            }

            let next = own.wrapping_add(facts.size.into());
            // Some branches write the address after their delay slots when they
            // are not taken.
            let slot = self.model.instructions[self.model.idioms.nop.form].size;
            let after = u32::from(facts.delay_slots) * u32::from(slot);
            end = next.wrapping_add(after);
            if target.is_some() && !(is_branch && position + 1 == steps.len()) {
                problems.push("it changed the PC".into());
            }
        }

        if let Some(compiler) = self.compiler {
            let is_used = |place: &Place| match place {
                Place::Virtual(_) => true,
                Place::Fixed(register) => compiler.fixed().contains(register),
            };
            let used = places.iter().filter(|(place, _)| is_used(place));
            self.values = used.map(|(_, value)| *value).collect();
        }
        self.compare_accesses(pattern, &loads, &stores, problems);
        Ok(match pattern.outcome {
            Outcome::Value(_) => {
                let result = self.rule.result();
                Outcome::Value(match &self.case.registers {
                    Chosen::ForEachValue(assignment) => get(&state, register(assignment, &result)),
                    Chosen::ForEachOperand(_) => held(&places, &result)
                        .ok_or_else(|| Stop::Error("no instruction writes the result".into()))?,
                })
            }
            Outcome::Store { address, bytes, .. } => Outcome::Store {
                address,
                bytes,
                value: memory(self.model, &state, address, bytes),
            },
            Outcome::Branch(is_taken) => {
                let label = self.case.addresses[self.rule.label().expect("a branch has a label")];
                let target = target.map_or(end, |target| target as u32);
                match (target == label, target == end) {
                    // Both go to the same place.
                    (true, true) => Outcome::Branch(is_taken),
                    (true, false) => Outcome::Branch(true),
                    (false, true) => Outcome::Branch(false),
                    (false, false) => {
                        let actual = format!("it goes to {target:#x}");
                        return Err(self.mistake(&actual, &pattern.outcome, problems));
                    }
                }
            }
        })
    }

    /// Runs the instruction with this position in the rule. `places` is what each place
    /// holds, if the compiler moves values between instructions.
    fn step<S: State>(
        &self,
        index: usize,
        numbers: &Numbers,
        state: &mut S,
        places: &mut Vec<(Place, u32)>,
    ) -> Result<Ran, NotRun> {
        let step = &self.rule.steps()[index];
        let form = &self.model.syntax.forms[step.form];
        let facts = &self.model.instructions[step.form];
        let machine = self.model.machine;
        let pc = machine.isa.pc;
        let sp = self.model.abi.registers.stack_pointer;
        let own = self.case.placements[index].address;
        let mut stack_pointer = vec![];
        // LLVM copies an input whose output is in another register. An output
        // can be in the register of another one's input.
        let mut copies = vec![];
        let mut may_change = vec![];
        let registers = self.registers(index);
        let word = self
            .encode(index, numbers, &registers)
            .map_err(NotRun::Stopped)?;
        for (operand, register) in step.operands.iter().zip(&registers) {
            let (Operand::Register { input, output }, Some(register)) = (operand, register) else {
                continue;
            };
            may_change.extend(output.as_ref().map(|_| *register));
            if let Some(input) = input {
                let value = match (&self.case.registers, held(places, input), input) {
                    (Chosen::ForEachValue(assignment), ..) => {
                        get(state, self::register(assignment, input))
                    }
                    (_, value, _) => value.expect("rules are checked before"),
                };
                copies.push((*register, value));
                // If the instruction only reads the stack pointer, the value is
                // there already.
                if output.is_some() && *register == sp {
                    stack_pointer.push(value);
                }
            }
        }
        if let Chosen::ForEachOperand(_) = self.case.registers {
            let implicit = step.implicit(self.model).into_iter();
            for (register, _) in implicit.filter(|(_, access)| access.needs_old_value()) {
                let value = held(places, &Place::Fixed(register));
                copies.extend(value.map(|value| (register, value)));
            }
            let flags = self.case.placements[index].flags.iter();
            copies.extend(flags.map(|(flag, value)| (*flag, (*value).into())));
        }
        // A copy to a register that is always 0 changes nothing.
        let is_constant = |r| self.model.abi.registers.constant(r).is_some();
        copies.retain(|(register, _)| !is_constant(*register));
        for (register, value) in copies {
            set(state, register, value);
        }
        let written = facts.implicit.iter();
        let written = written.filter(|(_, access)| access.write != Write::Never);
        let written: Vec<_> = written.map(|(register, _)| *register).collect();
        may_change.extend(&written);

        // A linker can turn the instruction into one of another form.
        let bits = word_to_bits(word.into(), form.pattern.len());
        let decoded = self
            .decoder
            .decode(&bits)
            .ok_or(NotRun::NoInstruction(word))?;
        let prepared = PreparedInstruction::for_machine(&decoded, machine);
        let prepared = prepared.map_err(|e| NotRun::Stopped(e.to_string().into()))?;
        set(state, pc, own);
        let convention = PcConvention {
            read_offset: machine.pc_read_offset,
            instruction_bytes: facts.size.into(),
        };
        // Both get the same unknown values.
        let same = self.unknown.clone();
        let undefined = convention.undefined(&prepared, &Watched::new(state, index, &same));
        if let Some(reason) = undefined.map_err(NotRun::Failed)? {
            return Err(NotRun::Undefined(reason));
        }
        let chosen = self.unknown.borrow().used.len();
        let mut watched = Watched::new(state, index, &self.unknown);
        let target = convention.step(&prepared, &mut watched);
        let target = target.map_err(NotRun::Failed)?;
        let Watched {
            registers: changed,
            accesses,
            ..
        } = watched;
        if may_change.contains(&sp) {
            stack_pointer.push(get(state, sp));
        }
        // An instruction loads once, however often its effects use the value.
        let mut accesses = accesses.into_inner();
        accesses.sort_unstable();
        accesses.dedup_by(|a, b| a == b && !a.2);
        for (operand, register) in step.operands.iter().zip(&registers) {
            if let (Operand::Register { output, .. }, Some(register)) = (operand, register)
                && let Some(output) = output
            {
                places.push((output.clone(), get(state, *register)));
            }
        }
        for register in &written {
            places.push((Place::Fixed(*register), get(state, *register)));
        }
        let outputs = step.operands.iter().zip(&registers);
        let outputs = outputs.filter_map(|(operand, register)| match operand {
            Operand::Register { output, .. } => output.clone().zip(*register),
            _ => None,
        });
        let outputs = outputs.chain(written.iter().map(|r| (Place::Fixed(*r), *r)));
        let chosen = &self.unknown.borrow().used[chosen..];
        let is_unknown = |register| chosen.iter().any(|u| u.register == selector(register));
        let unknown = outputs.filter(|(_, register)| is_unknown(*register));
        let unknown = unknown.map(|(place, _)| place).collect();

        Ok(Ran {
            unknown,
            changed,
            may_change,
            accesses,
            target,
            stack_pointer,
        })
    }

    /// Why a rule is wrong if one of its instructions cannot run. The behavior of the
    /// pattern is defined for these inputs.
    fn failed(&self, step: &Step, error: NotRun) -> Stop {
        let name = &self.model.syntax.forms[step.form].form.name;
        let text = || format!("`{name}` for {}", self.inputs());
        match error {
            NotRun::NoInstruction(word) => Stop::Mistake(format!(
                "`{name}`: {word:#x} is not an instruction, for {}",
                self.inputs()
            )),
            NotRun::Undefined(reason) => {
                Stop::Mistake(format!("the manual does not define {} if {reason}", text()))
            }
            NotRun::Failed(error) => match is_mistake_of_rule(&error) {
                true => Stop::Mistake(format!("{}: {error}", text())),
                false => Stop::Error(format!("{}: {error}", text())),
            },
            NotRun::Stopped(stop) => stop,
        }
    }

    /// The register of each operand of an instruction, `None` for all others.
    fn registers(&self, index: usize) -> Vec<Option<ArchitecturalRegister>> {
        match &self.case.registers {
            Chosen::ForEachValue(assignment) => {
                let operands = self.rule.steps()[index].operands.iter();
                let places = operands.map(Operand::register);
                places
                    .map(|place| Some(register(assignment, place?)))
                    .collect()
            }
            Chosen::ForEachOperand(registers) => registers[index].clone(),
        }
    }

    /// Lets the compiler choose an order of the instructions, and moves their code.
    fn reorder(&mut self) {
        let Some(compiler) = self.compiler else {
            return;
        };
        self.order = compiler.order(&mut self.rng);
        let mut next = self.case.placements[0].address;
        for &index in &self.order {
            self.case.placements[index].address = next;
            let form = self.rule.steps()[index].form;
            next = next.wrapping_add(self.model.instructions[form].size.into());
        }
    }

    /// Everything of the instruction with this position in the rule that does not depend
    /// on registers. Places the word that it loads from near the code in memory, and
    /// adds its address to `pools`.
    fn numbers(&mut self, index: usize, pools: &mut Vec<(usize, u32)>) -> Result<Numbers, Stop> {
        let rule = self.rule;
        let step = &rule.steps()[index];
        let Placement {
            address: own, pool, ..
        } = self.case.placements[index];
        let mut values = vec![];
        let mut relocated = vec![];
        for (operand_index, operand) in step.operands.iter().enumerate() {
            values.push(match operand {
                Operand::Register { .. } => 0,
                Operand::Number(_) | Operand::Named(_) => {
                    let constants = &self.case.constants;
                    let value =
                        operand_value(self.model, step.form, operand_index, operand, constants)?;
                    value.expect("the rule applies to these constants")
                }
                Operand::Symbol { operator, symbol } => {
                    let address = self.case.addresses[symbol];
                    relocated.push((operand_index, operator.clone(), address));
                    placeholder(self.model, step, operand_index)?
                }
                Operand::Pool(value) => {
                    let value = match value {
                        PoolValue::Number(number) => self.number(number)?,
                        PoolValue::Symbol(symbol) => self.case.addresses[symbol],
                    };
                    let (number, address) =
                        self.place_in_pool(step, operand_index, own, pool, value)?;
                    pools.push((index, address));
                    number
                }
            });
        }
        Ok(Numbers { values, relocated })
    }

    /// The instruction with this position in the rule, with these registers.
    fn encode(
        &self,
        index: usize,
        numbers: &Numbers,
        registers: &[Option<ArchitecturalRegister>],
    ) -> Result<u64, Stop> {
        let form = self.rule.steps()[index].form;
        let own = self.case.placements[index].address;
        let operands = &self.model.instructions[form].operands;
        let mut values = numbers.values.clone();
        for ((value, register), facts) in values.iter_mut().zip(registers).zip(operands) {
            if let Some(register) = register {
                let named = facts.registers.iter().find(|(_, r)| r == register);
                *value = named.expect("the class has only such registers").0;
            }
        }
        let word = self.model.syntax.forms[form].encode(&values)?;
        let mut relocated = numbers.relocated.iter();
        relocated.try_fold(word, |word, (operand, operator, address)| {
            self.relocate(form, *operand, operator.as_deref(), *address, own, word)
        })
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
            Formula::Absolute => address,
            Formula::PcRelative => address.wrapping_sub(own).wrapping_sub(offset as u32),
            Formula::SameAsHighPart => {
                return Err(Stop::Error(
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
        // Addresses wrap around, so this can be a signed or an unsigned number.
        // The linker takes the signed one if both are in range.
        let signed = relocation.apply(i64::from(value as i32), endianness, &mut bytes);
        signed
            .or_else(|_| relocation.apply(value.into(), endianness, &mut bytes))
            .map_err(|e| Stop::Skip(format!("{}: {e}", relocation.name)))?;
        Ok(BitPattern::new(order.bits_from_bytes(&bytes)).to_int() as u64)
    }

    /// Stores a value at `wanted`, or where a random operand value points. Returns
    /// the operand's value and the address. Memory that exists already is that of
    /// the pattern or of another such word.
    fn place_in_pool(
        &mut self,
        step: &Step,
        operand: usize,
        own: u32,
        wanted: Option<u32>,
        value: u32,
    ) -> Result<(i64, u32), Stop> {
        let machine = self.model.machine;
        let resolved = &self.model.syntax.forms[step.form].operands[operand];
        let address = pool_address(self.model, step.form, operand);
        let constant = address.expect("rules are checked before");
        let mask = (1u64 << resolved.bits.len()) - 1;
        let base = own.wrapping_add(machine.pc_read_offset);
        let base = base.wrapping_add(constant as u32);
        let number = match wanted {
            Some(address) => i64::from(address.wrapping_sub(base) as i32),
            None => {
                let number = resolved.decode(self.rng.random::<u64>() & mask);
                number.map_err(|_| Stop::Skip("no word near the code can be there".into()))?
            }
        };
        let address = base.wrapping_add(number as u32);
        if !address.is_multiple_of(4) {
            return Err(Stop::Skip("a word near the code is not aligned".into()));
        }
        let bytes = match machine.data_endianness {
            Endianness::Little => value.to_le_bytes(),
            Endianness::Big => value.to_be_bytes(),
        };
        for (offset, byte) in (0..).zip(bytes) {
            let place = (address.wrapping_add(offset).into(), 8);
            let byte = BitWord::new(byte.into(), 8);
            // The compiler puts every word in a place of its own, so the pattern
            // and the other words see nothing of it. The same bytes do no harm.
            if *self.case.before.memory.entry(place).or_insert(byte) != byte {
                let reason = "a word near the code is in the place of other memory";
                return Err(Stop::Skip(reason.into()));
            }
        }
        Ok((number, address))
    }
}

/// Values are calculated at once, so every expression is a constant.
impl Source for Run<'_> {
    type Error = Stop;

    fn leaf(&mut self, leaf: &Node) -> Result<Expr, Stop> {
        let case = &self.case;
        let value = match leaf {
            Node::Register(name) => case.values[name],
            Node::Fixed(register) => get(&case.before, *register),
            Node::Constant(name) => case.constants[name] as u32,
            Node::Number(number) => self.number(number)?,
            Node::Symbol(name) | Node::Label(name) => case.addresses[name],
            Node::Operation(..) => unreachable!("a leaf is no operation"),
        };
        Ok(constant(value.into(), 32))
    }

    fn access(&mut self, access: &Access) -> Result<(), Stop> {
        let address = self.calculate(&access.address)?;
        self.create_memory(address, access.bytes);
        Ok(())
    }

    fn shorten(&mut self, value: Expr) -> Result<Expr, Stop> {
        let width = value.expr_width().expect("operations have correct widths");
        Ok(constant(self.calculate(&value)?.into(), width))
    }
}

/// What one instruction did.
struct Ran {
    /// The registers that it wrote.
    changed: Vec<BitWord>,
    /// Those that it writes according to its operands and the model.
    may_change: Vec<ArchitecturalRegister>,
    accesses: Vec<Seen>,
    /// The address that it wrote to the PC.
    target: Option<u128>,
    /// The values that the stack pointer got, one after the other.
    stack_pointer: Vec<u32>,
    /// Where it put a value that nobody knows.
    unknown: Vec<Place>,
}

/// Why an instruction did not run.
enum NotRun {
    /// Its encoding is not an instruction.
    NoInstruction(u64),
    /// The manual does not define it if this is so.
    Undefined(String),
    Failed(EvalError),
    /// It cannot be encoded, or the tester could not calculate something.
    Stopped(Stop),
}

/// The last value that a place got.
fn held(places: &[(Place, u32)], place: &Place) -> Option<u32> {
    let known = places.iter().rev().find(|(known, _)| known == place);
    known.map(|(_, value)| *value)
}

/// An access with its address, its bytes, and whether it is a store.
type Seen = (u32, u16, bool);

/// A state that remembers what one instruction does to it.
struct Watched<'s, S> {
    state: &'s mut S,
    registers: Vec<BitWord>,
    accesses: RefCell<Vec<Seen>>,
    /// The position of the instruction in the rule.
    instruction: usize,
    unknown: &'s RefCell<UnknownValues>,
}

impl<'s, S> Watched<'s, S> {
    fn new(state: &'s mut S, instruction: usize, unknown: &'s RefCell<UnknownValues>) -> Self {
        Self {
            state,
            registers: vec![],
            accesses: RefCell::default(),
            instruction,
            unknown,
        }
    }
}

impl<S: State> ReadState for Watched<'_, S> {
    fn read_register(&self, selector: BitWord) -> Result<BitWord, Fault> {
        self.state.read_register(selector)
    }

    fn register_width(&self, selector: BitWord) -> Result<u16, Fault> {
        self.state.register_width(selector)
    }

    fn unknown_value(&self, selector: BitWord) -> Result<BitWord, Fault> {
        let width = self.register_width(selector)?;
        let mut unknown = self.unknown.borrow_mut();
        Ok(unknown.choose(self.instruction, selector, width))
    }

    fn read_byte(&self, address: u128) -> Result<u8, Fault> {
        self.state.read_byte(address)
    }

    /// Called for the bytes of a store, after `check_access` for all of it.
    fn check_store(&self, address: u128) -> Result<(), Fault> {
        if let Some((_, _, is_store)) = self.accesses.borrow_mut().last_mut() {
            *is_store = true;
        }
        self.state.check_store(address)
    }

    fn check_access(&self, address: u128, bytes: u16) -> Result<(), Fault> {
        let access = (address as u32, bytes, false);
        self.accesses.borrow_mut().push(access);
        Ok(())
    }
}

impl<S: State> State for Watched<'_, S> {
    fn write_register(&mut self, selector: BitWord, value: BitWord) {
        self.registers.push(selector);
        self.state.write_register(selector, value);
    }

    fn write_byte(&mut self, address: u128, value: u8) {
        self.state.write_byte(address, value);
    }
}

fn undefined_result() -> Stop {
    Stop::Skip(NO_RESULT.into())
}

/// Whether two lists have the same accesses, in any order.
fn are_same(a: &[(u32, u16)], b: &[(u32, u16)]) -> bool {
    let sorted = |list: &[(u32, u16)]| {
        let mut list = list.to_vec();
        list.sort_unstable();
        list
    };
    sorted(a) == sorted(b)
}

fn memory(model: &TargetModel, state: &MachineState, address: u32, bytes: u16) -> u32 {
    let read = read_memory(constant(address.into(), 32), 8 * bytes);
    let value = evaluate_with_endianness(&read, state, model.machine.data_endianness);
    value.expect("the bytes exist").value as u32
}

pub(crate) fn register(registers: &Assignment, place: &Place) -> ArchitecturalRegister {
    match place {
        Place::Virtual(name) => registers[name],
        Place::Fixed(register) => *register,
    }
}

/// What an instruction has besides its registers.
struct Numbers {
    /// One for each operand, 0 for a register.
    values: Vec<i64>,
    /// The operands with an address: the position, the operator and the address.
    relocated: Vec<(usize, Option<String>, u32)>,
}

/// What a tree does for known numbers.
struct Known {
    outcome: Outcome,
    has_result: bool,
    has_behavior: bool,
    /// Address and bytes.
    loads: Vec<(u32, u16)>,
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

impl Outcome {
    /// Address and bytes of each store.
    fn stores(&self) -> Vec<(u32, u16)> {
        match self {
            Self::Store { address, bytes, .. } => vec![(*address, *bytes)],
            _ => vec![],
        }
    }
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

/// Whether the rule causes an error of the evaluator: it uses other memory than the
/// pattern or a wrong address, or the instruction makes no sense for these operands.
/// With any other error, nobody knows what the instruction does.
pub fn is_mistake_of_rule(error: &EvalError) -> bool {
    matches!(
        error,
        EvalError::Memory { .. }
            | EvalError::ConflictingMemoryWrite { .. }
            | EvalError::ConflictingRegisterWrite { .. }
    )
}

fn set(state: &mut impl State, register: ArchitecturalRegister, value: u32) {
    let value = BitWord::new(value.into(), register.width.into());
    state.write_register(selector(register), value);
}

fn get(state: &impl ReadState, register: ArchitecturalRegister) -> u32 {
    let value = state.read_register(selector(register));
    value.expect("every register has a value").value as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stopping() {
        let kind_of = |stops_early, passed: usize, skipped: usize, is_late| {
            let skips = [("one".to_owned(), 1), ("two".to_owned(), skipped - 1)];
            let mut trial = Trial::new(&[]);
            trial.stops_early = stops_early;
            trial.inputs = Inputs {
                passed,
                skips: skips.into(),
                notices: vec![],
            };
            let why = trial.why_to_stop(1000, is_late)?;
            Some(match why(trial.inputs) {
                Failure::NeverApplied(_) => "never applied",
                Failure::NearlyAllSkipped(_) => "nearly all skipped",
                Failure::Timeout(_) => "timeout",
                failure => panic!("{failure}"),
            })
        };
        let kind = |passed, skipped, is_late| kind_of(false, passed, skipped, is_late);
        assert_eq!(kind(0, ATTEMPTS - 1, false), None);
        assert_eq!(kind(0, ATTEMPTS, false), Some("never applied"));
        // Not after an input that passed, however many are skipped after it.
        assert_eq!(kind(1, 1_000_000, false), None);
        assert_eq!(kind(1, 1_000_001, false), Some("nearly all skipped"));
        assert_eq!(kind(999, 1_000_001, false), Some("nearly all skipped"));

        assert_eq!(kind(0, ATTEMPTS - 1, true), Some("timeout"));
        assert_eq!(kind(0, ATTEMPTS, true), Some("never applied"));
        assert_eq!(kind(1, ATTEMPTS - 1, true), Some("timeout"));
        assert_eq!(kind(4, ATTEMPTS, true), Some("nearly all skipped"));
        assert_eq!(kind(5, ATTEMPTS, true), Some("timeout"));

        // After inputs near the numbers of the rule passed.
        let early = |passed, skipped| kind_of(true, passed, skipped, false);
        assert_eq!(early(4, ATTEMPTS - 1), None);
        assert_eq!(early(4, ATTEMPTS), Some("nearly all skipped"));
        assert_eq!(early(5, ATTEMPTS), None);
        assert_eq!(early(5, 1_000_000), None);
        assert_eq!(early(0, ATTEMPTS), Some("never applied"));
    }

    #[test]
    fn counted_inputs() {
        let skips = [("rare", 2), ("often", 30)].map(|(why, count)| (why.to_owned(), count));
        let inputs = Inputs {
            passed: 4,
            skips: skips.into(),
            notices: vec![],
        };
        let text = "4 passed, 32 skipped: often (30), rare (2)";
        assert_eq!(inputs.to_string(), text);
        assert_eq!(Inputs::default().to_string(), "0 passed, 0 skipped");
    }
}
