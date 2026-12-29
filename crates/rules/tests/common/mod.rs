#![allow(dead_code)] // Each test file uses a part of this.
//! Rules for a target, and what the random tester and the prover say about them.
use std::time::Duration;

use isa_abi::Abi;
use isa_spec::{isa_specification::Instruction, machine::Machine};
use model::TargetModel;
use prover::{Answer, prove};
use rules::{RuleSet, test::test};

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

/// Reads rules, and tests and proves each one. The error is the tester's.
#[track_caller]
pub fn check(target: impl Target, text: &str) -> Result<(), String> {
    target.with(|model| {
        let set = RuleSet::parse(model, text)?;
        let mut rules = set.rules.iter();
        rules.try_for_each(|rule| {
            let tested = test(model, rule, RUNS);
            let proved = prove(model, rule, LIMIT);
            match (&tested, &proved) {
                (Ok(()), Ok(Answer::Proved)) => {}
                (Err(_), Ok(Answer::Wrong(_) | Answer::Unsupported(_))) => {}
                (Err(error), Err(never))
                    if error.contains("applied to none") && never.contains("never apply") => {}
                // Both read the rule in the same way.
                (Err(error), Err(same)) if error == same => {}
                _ => panic!("{}: tested {tested:?}, proved {proved:?}", rule.name),
            }
            tested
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
