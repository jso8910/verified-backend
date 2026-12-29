#![allow(dead_code)] // Each test file uses a part of this.
//! Rules for a target, and what the random tester and the prover say about them.
pub mod results;

use std::time::{Duration, Instant};

use isa_abi::Abi;
use isa_spec::{isa_specification::Instruction, machine::Machine};
use model::TargetModel;
use prover::{Answer, prove};
use rules::{
    Rule, RuleSet,
    test::{Failure, Inputs, test},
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

/// The prover's error if no inputs fit a rule.
pub const NEVER: &str = "it can never apply";

/// What the random tester and the solver say about a rule, and how long each took.
pub struct Both {
    pub tested: Result<Inputs, Failure>,
    pub proved: Result<Answer, String>,
    pub times: [Duration; 2],
}

/// Asks the random tester and the solver about a rule. Both always run, so
/// that each shows mistakes of the other. The error says how they contradict each
/// other. Then one of them is wrong, and `docs/prover.md` says what to do.
pub fn both(
    model: &TargetModel,
    rule: &Rule,
    runs: usize,
    limit: Duration,
) -> Result<Both, String> {
    let start = Instant::now();
    let tested = test(model, rule, runs);
    let middle = Instant::now();
    let proved = prove(model, rule, limit);
    let times = [middle - start, middle.elapsed()];
    match contradiction(&tested, &proved) {
        Some(what) => Err(format!(
            "{what}: tested {tested:?}, proved {proved:?}, {rule:?}"
        )),
        None => Ok(Both {
            tested,
            proved,
            times,
        }),
    }
}

/// Why both answers cannot be right.
pub fn contradiction(
    tested: &Result<Inputs, Failure>,
    proved: &Result<Answer, String>,
) -> Option<&'static str> {
    match (tested, proved) {
        (Err(Failure::Example(_)), Ok(Answer::Proved)) => Some("a proved rule is wrong"),
        (Err(Failure::Error(_)), Ok(Answer::Proved)) => Some("the tester cannot run a proved rule"),
        (Ok(_) | Err(Failure::Example(_) | Failure::NearlyAllSkipped(_)), Err(never))
            if never == NEVER =>
        {
            Some("a rule that can never apply did")
        }

        _ => None,
    }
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
