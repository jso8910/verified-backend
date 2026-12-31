#![allow(dead_code)] // Each test file uses a part of this.
//! Rules for a target, and what the random tester and the prover say about them.
pub mod listed;
pub mod results;

#[path = "../../../../tests/hand_written.rs"]
pub mod hand_written;

use std::{
    fmt::{self, Display, Formatter},
    time::{Duration, Instant},
};

use isa_abi::Abi;
use isa_spec::{
    instruction_semantics::{
        Effect, Register, fixed_register, read_fixed_register, read_register_field, register_field,
    },
    isa_specification::Instruction,
    machine::Machine,
};
use model::TargetModel;
use prover::{
    Answer, End, NEVER, Search, StepSettings, contradiction, find_inputs, solve, solve_in_steps,
};
use rules::{
    Rule, RuleSet,
    stack_pointer::is_open,
    steps,
    test::{About, Failure, INSERTED_SEPARATELY, Inputs, Judgment, test_within},
};

pub const RUNS: usize = 1000;
pub const LIMIT: Duration = Duration::from_secs(60);
/// If fewer random inputs count for a proved rule, the solver finds more.
pub const FEW: usize = 100;
/// How many it finds, and how many at each edge.
const FOUND: usize = 10;

pub type Toy = (Machine, Abi);

pub fn toymin() -> Toy {
    (toy_isas::toymin::machine(), toy_isas::toymin::abi())
}

pub fn toyflags() -> Toy {
    (toy_isas::toyflags::machine(), toy_isas::toyflags::abi())
}

pub fn toyshort() -> Toy {
    (toy_isas::toyshort::machine(), toy_isas::toyshort::abi())
}

/// All public ISAs.
pub fn all() -> [Toy; 8] {
    [
        toymin(),
        toyflags(),
        toyshort(),
        (toy_isas::toymixed::machine(), toy_isas::toymixed::abi()),
        (isa_riscv::machine(), isa_riscv::abi::ilp32()),
        (isa_lanai::machine(), isa_lanai::abi::abi()),
        (isa_or1k::machine(), isa_or1k::abi::abi()),
        (isa_arm::machine(), isa_arm::abi::aapcs32()),
    ]
}

/// toyshort where `SETLR` and `MOVLR` use `r3` instead of the return address. So there
/// are instructions that write and read a register for values without an operand for it.
pub fn toyshort_with_implicit_r3() -> Toy {
    let (mut machine, abi) = toyshort();
    instruction(&mut machine, "setlr").effects = vec![Effect::write_register(
        fixed_register(Register(3), 3),
        read_register_field("rs", 32),
    )];
    instruction(&mut machine, "movlr").effects = vec![Effect::write_register(
        register_field("rd"),
        read_fixed_register(Register(3), 3, 32),
    )];
    (machine, abi)
}

/// A model, or what it can be derived from.
pub trait Target {
    fn with<R>(self, work: impl FnOnce(&TargetModel) -> R) -> R;
}

impl Target for Toy {
    fn with<R>(self, work: impl FnOnce(&TargetModel) -> R) -> R {
        work(&TargetModel::derive(&self.0, &self.1).expect("the toys are supported"))
    }
}

impl Target for &TargetModel<'_> {
    fn with<R>(self, work: impl FnOnce(&TargetModel) -> R) -> R {
        work(self)
    }
}

/// What the random tester and the solver say about a rule, and how long each took.
pub struct Both {
    pub tested: Result<Inputs, Failure>,
    pub proved: Result<Answer, String>,
    pub times: [Duration; 2],
    /// Whether the result may be in the stack pointer, if the rule is proved and
    /// that is a question.
    pub stack_pointer: Option<Answer>,
    /// For each question whose answer is "proved".
    pub counted: Vec<Counted>,
}

/// How well inputs have tested something that is proved.
#[derive(Clone, Debug)]
pub struct Counted {
    about: About,
    /// The random ones.
    pub inputs: Inputs,
    /// If [`Self::are_few`]: what was asked of the solver, and what it found. The
    /// evaluator has run all of these, and each counts.
    pub searches: Vec<(String, Search)>,
}

impl Counted {
    /// Fewer than [`FEW`] random inputs counted, or nearly all of them were near the
    /// rule's own numbers.
    pub fn are_few(&self) -> bool {
        self.inputs.passed < FEW || self.inputs.only_near().is_some()
    }
}

impl Display for Counted {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        let Inputs { passed, .. } = self.inputs;
        let undefined = self.inputs.undefined();
        let other = self.inputs.skipped() - undefined;
        write!(
            f,
            "{:?}: {passed} random inputs counted. The rule did not apply to {other}, and the \
             result was not defined for {undefined}.",
            self.about
        )?;
        for notice in &self.inputs.notices {
            write!(f, " Notice: {notice}.")?;
        }
        if !self.are_few() {
            return Ok(());
        }
        write!(f, " From the solver:")?;
        for (index, (what, search)) in self.searches.iter().enumerate() {
            let before = if index == 0 { "" } else { "," };
            write!(f, "{before} {}", search.found.len())?;
            if !what.is_empty() {
                write!(f, " {what}")?;
            }
            match &search.end {
                None => {}
                Some(End::NoMore) => write!(f, " (no more exist)")?,
                Some(End::Unknown(reason)) => write!(f, " (no more, because {reason})")?,
            }
        }
        Ok(())
    }
}

/// What is known about those for which few inputs counted.
pub fn few(counted: &[Counted]) -> Option<String> {
    let few = counted.iter().filter(|counted| counted.are_few());
    let few: Vec<_> = few.map(Counted::to_string).collect();
    (!few.is_empty()).then(|| few.join(" "))
}

/// Prints how many entries there are, and each. They have the texts of [`few`].
pub fn print_few(entries: &[String]) {
    println!(
        "{} proved with fewer than {FEW} random inputs, or only near their own numbers",
        entries.len()
    );
    entries.iter().for_each(|entry| println!("{entry}"));
}

/// What the prover says about a rule with `then VALUE`.
pub fn solve_with_then(
    model: &TargetModel,
    rule: &Rule,
    about: About,
    value: &str,
) -> Result<Answer, String> {
    let text = format!("proof {}\n  then {value}\n", rule.name);
    let proof = steps::proofs(model, &text)?.remove(0);
    solve_in_steps(model, rule, about, &proof, StepSettings::default(), LIMIT)
        .map(|result| result.answer)
}

/// Lets the evaluator run the inputs that the solver found for a proved rule. It is an
/// error if it skips one or finds a mistake, because then one of the two is wrong.
pub fn judge(
    model: &TargetModel,
    rule: &Rule,
    searches: &[(String, Search)],
) -> Result<(), String> {
    for (what, search) in searches {
        for case in &search.found {
            let judgment = case.clone().judge(model, rule)?;
            if judgment != Judgment::Counted {
                return Err(format!(
                    "the evaluator says {judgment:?} about an input of the solver {what}: {case:?}"
                ));
            }
        }
    }
    Ok(())
}

/// Asks the random tester and the solver about a rule. Both always run, so
/// that each shows mistakes of the other. The error says how they contradict each
/// other. Then one of them is wrong, and `docs/prover.md` says what to do.
///
/// Asks both about the stack pointer too, if the rule is proved. Prints how many
/// inputs counted for what is proved, and finds more if they were few.
pub fn both(
    model: &TargetModel,
    rule: &Rule,
    runs: usize,
    limit: Duration,
) -> Result<Both, String> {
    let mut both = both_about(model, rule, About::Rule, runs, limit)?;
    if both.proved == Ok(Answer::Proved) && is_open(model, rule)? {
        let there = both_about(model, rule, About::StackPointer, runs, limit)?;
        both.stack_pointer = Some(there.proved?);
        both.counted.extend(there.counted);
        for (time, more) in both.times.iter_mut().zip(there.times) {
            *time += more;
        }
    }
    Ok(both)
}

fn both_about(
    model: &TargetModel,
    rule: &Rule,
    about: About,
    runs: usize,
    limit: Duration,
) -> Result<Both, String> {
    let start = Instant::now();
    let tested = test_within(model, rule, about, runs, Duration::MAX);
    let middle = Instant::now();
    let proved = solve(model, rule, about, limit);
    let times = [middle - start, middle.elapsed()];
    let is_wrong =
        |what| format!("{what} ({about:?}): tested {tested:?}, proved {proved:?}, {rule:?}");
    if let Some(what) = contradiction(&tested, &proved) {
        return Err(is_wrong(what.to_owned()));
    }
    let mut counted = vec![];
    let inputs = tested.as_ref().map_or_else(Failure::inputs, Some);
    if let (Ok(Answer::Proved), Some(inputs)) = (&proved, inputs) {
        let mut one = Counted {
            about,
            inputs: inputs.clone(),
            searches: vec![],
        };
        if one.are_few() {
            one.searches = find_inputs(model, rule, about, FOUND, limit).map_err(is_wrong)?;
            judge(model, rule, &one.searches).map_err(is_wrong)?;
        }
        println!("{}: {one}", rule.name);
        counted.push(one);
    }
    Ok(Both {
        tested,
        proved,
        times,
        stack_pointer: None,
        counted,
    })
}

/// Whether random inputs alone show that a rule is wrong. It must be wrong only for new
/// registers for each instruction. The error is another answer.
pub fn is_refused_by_tester(model: &TargetModel, rule: &Rule, runs: usize) -> Result<(), String> {
    match test_within(model, rule, About::Rule, runs, Duration::MAX) {
        Err(Failure::Example(example)) if example.contains(INSERTED_SEPARATELY) => Ok(()),
        other => Err(format!("the random tester says {other:?} about {rule:?}")),
    }
}

/// Reads rules and asks which may move the stack pointer, as `vb generate` does.
#[track_caller]
pub fn marked(model: &TargetModel, text: &str) -> RuleSet {
    let mut rules = RuleSet::parse(model, text).unwrap();
    prover::mark_all(model, &mut rules, LIMIT).unwrap();
    rules
}

/// Reads rules, and tests and proves each one. The error is the tester's.
#[track_caller]
pub fn check(target: impl Target, text: &str) -> Result<(), String> {
    target.with(|model| {
        let set = RuleSet::parse(model, text)?;
        let mut rules = set.rules.iter();
        rules.try_for_each(|rule| {
            let Both { tested, proved, .. } = both(model, rule, RUNS, LIMIT).unwrap();
            match (&tested, &proved) {
                (Ok(_), Ok(Answer::Proved)) => {}
                (
                    Err(
                        Failure::Example(_)
                        | Failure::NeverApplied(_)
                        | Failure::NearlyAllSkipped(_),
                    ),
                    Ok(Answer::Wrong(_) | Answer::Unsupported(_)),
                ) => {}
                (Err(Failure::NeverApplied(_)), Err(never)) if never == NEVER => {}
                // Both read the rule in the same way.
                (Err(Failure::Error(error)), Err(same)) if error == same => {}
                _ => panic!("{}: tested {tested:?}, proved {proved:?}", rule.name),
            }
            tested.map(|_| ()).map_err(|failure| failure.to_string())
        })
    })
}

#[track_caller]
pub fn passes(target: impl Target, text: &str) {
    assert_eq!(check(target, text), Ok(()));
}

/// The error must contain `reason`.
#[track_caller]
pub fn fails(target: impl Target, text: &str, reason: &str) {
    let error = check(target, text).expect_err("the rule is wrong");
    assert!(error.contains(reason), "{error}");
}

/// An instruction of the ISA, to change it.
pub fn instruction<'m>(machine: &'m mut Machine, name: &str) -> &'m mut Instruction {
    let mut instructions = machine.isa.instructions.iter_mut();
    instructions.find(|i| i.name == name).expect(name)
}
