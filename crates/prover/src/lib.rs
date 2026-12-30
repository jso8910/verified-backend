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

/// The error of [`prove`] if no inputs fit a rule.
pub const NEVER: &str = "it can never apply";

/// In every error of [`decide`] that says that random inputs and the solver contradict
/// each other, and in no other one.
const CONTRADICTION: &str = "so the random tester or the prover has a mistake";

/// Whether an error of [`decide`] is a [`contradiction`]. Then nobody can trust the
/// prover any more, and all work must stop.
pub fn is_contradiction(error: &str) -> bool {
    error.contains(CONTRADICTION)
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
    let tested = random_inputs(model, rule);
    let answer = combine(&tested, || prove(model, rule, limit))?;
    Ok(Decision { tested, answer })
}

/// The random inputs that [`decide`] tries first, the same ones each time. For whoever
/// wants to refuse a wrong rule before it asks the solver anything.
pub fn random_inputs(model: &TargetModel, rule: &Rule) -> Result<test::Inputs, test::Failure> {
    test_within(model, rule, RUNS, RANDOM_LIMIT)
}

/// The answer after random inputs. Asks the solver if they show nothing wrong. Both
/// must agree, so the error says so if they do not.
fn combine(
    tested: &Result<test::Inputs, test::Failure>,
    solve: impl FnOnce() -> Result<Answer, String>,
) -> Result<Answer, String> {
    if let Err(test::Failure::Example(example)) = tested {
        return Ok(Answer::Wrong(example.clone()));
    }
    let proved = solve();
    let shown = match tested {
        Ok(inputs) => inputs.to_string(),
        Err(failure) => failure.to_string(),
    };
    if let Some(what) = contradiction(tested, &proved) {
        let answer = match proved {
            Ok(answer) => format!("{answer:?}"),
            Err(error) => error,
        };
        return Err(format!(
            "{what}, {CONTRADICTION}. Random inputs: {shown}. Solver: {answer}"
        ));
    }
    // The solver may have an answer of its own, however little the inputs show.
    proved.map_err(|error| match tested {
        Err(test::Failure::Error(_)) => format!("{error}. Random inputs: {shown}"),
        _ => error,
    })
}

/// Why the answers of the random tester and the solver cannot both be right. Then
/// one of them has a mistake, and `docs/prover.md` says what to do.
pub fn contradiction(
    tested: &Result<test::Inputs, test::Failure>,
    proved: &Result<Answer, String>,
) -> Option<&'static str> {
    use test::Failure::{Error, Example, NearlyAllSkipped, NeverApplied, Timeout};

    let applied = match tested {
        Ok(_) | Err(Example(_) | NearlyAllSkipped(_)) => true,
        Err(Timeout(inputs)) => inputs.passed > 0,
        Err(NeverApplied(_) | Error(_)) => false,
    };
    match (tested, proved) {
        (Err(Example(_)), Ok(Answer::Proved)) => Some("a proved rule is wrong"),
        (Err(Error(_)), Ok(Answer::Proved)) => Some("the tester cannot run a proved rule"),
        (_, Err(never)) if never == NEVER && applied => Some("a rule that can never apply did"),
        _ => None,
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
        let proved = || Ok(Answer::Proved);
        let inputs = test::Inputs::default;
        for undecided in [
            Ok(inputs()),
            Err(test::Failure::NeverApplied(inputs())),
            Err(test::Failure::NearlyAllSkipped(inputs())),
            Err(test::Failure::Timeout(inputs())),
        ] {
            assert_eq!(combine(&undecided, unknown), unknown());
            assert_eq!(combine(&undecided, proved), proved());
        }

        let example = Err(test::Failure::Example("example".into()));
        let answer = combine(&example, || panic!("the solver has nothing to do"));
        assert_eq!(answer, Ok(Answer::Wrong("example".into())));
    }

    #[test]
    fn both_answers_count() {
        let passed = |passed| test::Inputs {
            passed,
            ..Default::default()
        };
        let stuck = Err(test::Failure::Error("stuck".into()));
        let late = |count| Err(test::Failure::Timeout(passed(count)));
        let unsupported = || Ok(Answer::Unsupported("product".into()));
        let wrong = || Ok(Answer::Wrong("solver".into()));
        let failed = || Err("Z3 failed".to_owned());
        let never = || Err(NEVER.to_owned());
        let few = Err(test::Failure::NearlyAllSkipped(passed(3)));
        let none = Err(test::Failure::NeverApplied(passed(0)));

        for tested in [&Ok(passed(5)), &stuck, &late(5), &few, &none] {
            assert_eq!(combine(tested, wrong), wrong());
            assert_eq!(combine(tested, unsupported), unsupported());
        }
        for tested in [&Ok(passed(5)), &late(5), &few, &none, &stuck] {
            let error = combine(tested, failed).unwrap_err();
            assert_eq!(error == "Z3 failed", tested != &stuck);
            assert!(!is_contradiction(&error), "{error}");
        }
        for tested in [&late(0), &none] {
            assert_eq!(combine(tested, never), never());
        }
        // Nobody reads only one half of these.
        for (tested, solve, parts) in [
            (
                &Ok(passed(5)),
                never as fn() -> _,
                ["did, so", "5 passed", NEVER],
            ),
            (&late(5), never, ["did, so", "5 passed", NEVER]),
            (&few, never, ["did, so", "3 passed", NEVER]),
            (
                &stuck,
                || Ok(Answer::Proved),
                ["a proved rule, so", "stuck", "Proved"],
            ),
            (&stuck, failed, ["Z3 failed", "Random inputs", "stuck"]),
            (&stuck, never, [NEVER, "Random inputs", "stuck"]),
        ] {
            let error = combine(tested, solve).unwrap_err();
            assert!(parts.iter().all(|part| error.contains(part)), "{error}");
            let is_expected = contradiction(tested, &solve()).is_some();
            assert_eq!(is_contradiction(&error), is_expected, "{error}");
        }
    }
}
