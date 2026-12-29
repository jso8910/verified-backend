//! Decides whether a rule is correct for all inputs.
//!
//! [`decide`] tries random inputs first, and then calls [`prove`]. Tests of the
//! solver call `prove` alone. `docs/prover.md` says what a proof means and what
//! it trusts. This crate only puts the claim together:
//!
//! - `model::sequence` says what instructions do, and asks the solver.
//! - `rules::tree` says what patterns and replacements do, and when that is
//!   undefined.
//! - `rules::registers` says which registers LLVM can choose.
//! - `rules::test` runs every counterexample again in the evaluator.
//!
//! Whatever a claim assumes makes more rules look correct. So every assumption is
//! added with [`question::Question::assume`], beside a comment that says why it
//! always holds.
mod question;
mod rewrite;
mod select;

use std::time::Duration;

use model::TargetModel;
use rules::{
    Action, Rule, check,
    test::{self, test_within},
};

use question::Failure;

/// What is known about a rule. Only one of these lets it be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// It is correct for all inputs to which it applies.
    Proved,
    /// It is wrong for the inputs in this text. The evaluator has confirmed that.
    Wrong(String),
    /// The solver did not decide it in time. It may be correct or wrong.
    Unknown(String),
    /// It uses something that the prover cannot describe.
    Unsupported(String),
}

/// The answer for a rule, and what the random inputs showed before it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decision {
    pub tested: Result<test::Inputs, test::Failure>,
    pub answer: Answer,
}

/// How many random inputs a rule gets before the solver.
const RUNS: usize = 1000;
/// For all of them together.
const RANDOM_LIMIT: Duration = Duration::from_secs(1);

/// Decides about one rule. The solver only runs if random inputs show nothing
/// wrong, and has about `limit` for its part.
///
/// Random inputs never make a rule count as proved.
pub fn decide(model: &TargetModel, rule: &Rule, limit: Duration) -> Result<Decision, String> {
    check(model, rule)?;
    let tested = test_within(model, rule, RUNS, RANDOM_LIMIT);
    let answer = combine(&tested, || prove(model, rule, limit))?;
    Ok(Decision { tested, answer })
}

/// The answer after random inputs. Asks the solver if they show nothing wrong.
fn combine(
    tested: &Result<test::Inputs, test::Failure>,
    solve: impl FnOnce() -> Result<Answer, String>,
) -> Result<Answer, String> {
    match tested {
        Err(test::Failure::Example(example)) => Ok(Answer::Wrong(example.clone())),
        // The solver may have an answer of its own, but not that all is well.
        Err(test::Failure::Error(error)) => match solve()? {
            Answer::Proved => Err(format!(
                "the solver calls it proved, but the random tester cannot run it: {error}"
            )),
            answer => Ok(answer),
        },
        // No matter how many inputs passed or were skipped.
        Ok(_)
        | Err(
            test::Failure::NeverApplied(_)
            | test::Failure::NearlyAllSkipped(_)
            | test::Failure::Timeout(_),
        ) => solve(),
    }
}

/// Decides about one rule with the solver alone, in about `limit` at most.
///
/// An error means that there is no answer: the rule can never apply, it is not a
/// rule at all, or the prover itself has a mistake.
pub fn prove(model: &TargetModel, rule: &Rule, limit: Duration) -> Result<Answer, String> {
    check(model, rule)?;
    let answer = match &rule.action {
        Action::Select(steps) => select::prove(model, rule, steps, limit),
        Action::Rewrite(replacement) => rewrite::prove(model, rule, replacement, limit),
    };
    match answer {
        Ok(()) => Ok(Answer::Proved),
        Err(Failure::Wrong(example)) => Ok(Answer::Wrong(example)),
        Err(Failure::Unknown(reason)) => Ok(Answer::Unknown(reason)),
        Err(Failure::Unsupported(reason)) => Ok(Answer::Unsupported(reason)),
        Err(Failure::Error(error)) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_solver_proves() {
        let unknown = || Ok(Answer::Unknown("time".into()));
        let wrong = || Ok(Answer::Wrong("solver".into()));
        let proved = || Ok(Answer::Proved);
        let inputs = test::Inputs::default;
        for undecided in [
            Ok(inputs()),
            Err(test::Failure::NeverApplied(inputs())),
            Err(test::Failure::NearlyAllSkipped(inputs())),
            Err(test::Failure::Timeout(inputs())),
        ] {
            assert_eq!(combine(&undecided, unknown), unknown());
            assert_eq!(combine(&undecided, wrong), wrong());
            assert_eq!(combine(&undecided, proved), proved());
        }

        let example = Err(test::Failure::Example("example".into()));
        let answer = combine(&example, || panic!("the solver has nothing to do"));
        assert_eq!(answer, Ok(Answer::Wrong("example".into())));

        let error = Err(test::Failure::Error("stuck".into()));
        assert_eq!(combine(&error, unknown), unknown());
        let answer = combine(&error, proved);
        assert!(answer.is_err_and(|text| text.contains("stuck")));
    }
}
