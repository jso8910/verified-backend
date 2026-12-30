#![allow(dead_code)] // Each test file uses a part of this.
//! Rules for a target, and what the random tester and the prover say about them.
pub mod results;

use std::time::{Duration, Instant};

use isa_abi::Abi;
use isa_spec::{isa_specification::Instruction, machine::Machine};
use model::TargetModel;
use prover::{Answer, NEVER, contradiction, solve};
use rules::{
    Rule, RuleSet,
    stack_pointer::is_open,
    test::{About, Failure, INSERTED_SEPARATELY, Inputs, test_within},
};

pub const RUNS: usize = 1000;
pub const LIMIT: Duration = Duration::from_secs(60);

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
}

/// Asks the random tester and the solver about a rule. Both always run, so
/// that each shows mistakes of the other. The error says how they contradict each
/// other. Then one of them is wrong, and `docs/prover.md` says what to do.
///
/// Asks both about the stack pointer too, if the rule is proved.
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
    match contradiction(&tested, &proved) {
        Some(what) => Err(format!(
            "{what} ({about:?}): tested {tested:?}, proved {proved:?}, {rule:?}"
        )),
        None => Ok(Both {
            tested,
            proved,
            times,
            stack_pointer: None,
        }),
    }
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
    prover::mark(model, &mut rules, LIMIT).unwrap();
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
