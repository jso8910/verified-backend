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
mod division;
mod method;
mod question;
mod rewrite;
mod select;
pub mod whole;

use std::time::Duration;

use model::TargetModel;
use rules::{
    Action, Rule, check,
    test::{self, test_within},
};

use method::Budget;
use question::Failure;

pub use method::{Method, Times};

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

/// The answer for a rule, and what the random inputs showed before it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decision {
    pub tested: Result<test::Inputs, test::Failure>,
    pub answer: Answer,
    /// Of the solver.
    pub times: Times,
}

/// How many random inputs a rule gets before the solver.
const RUNS: usize = 1000;
/// For all of them together.
const RANDOM_LIMIT: Duration = Duration::from_secs(1);

/// Decides about one rule. The solver only runs if random inputs show nothing
/// wrong. `method` and `limit` are those of [`prove_with`].
///
/// Random inputs never make a rule count as proved.
pub fn decide(
    model: &TargetModel,
    rule: &Rule,
    method: Option<Method>,
    limit: Duration,
) -> Result<Decision, String> {
    check(model, rule)?;
    let tested = test_within(model, rule, RUNS, RANDOM_LIMIT);
    let mut times = Times::default();
    let answer = combine(&tested, || {
        let (answer, used) = prove_with(model, rule, method, limit)?;
        times = used;
        Ok(answer)
    })?;
    Ok(Decision {
        tested,
        answer,
        times,
    })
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
            "{what}, so the random tester or the prover has a mistake. Random inputs: {shown}. \
             Solver: {answer}"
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

/// Decides about one rule with the solver alone. See [`prove_with`], without a
/// chosen method.
pub fn prove(model: &TargetModel, rule: &Rule, limit: Duration) -> Result<Answer, String> {
    prove_with(model, rule, None, limit).map(|(answer, _)| answer)
}

/// Decides about one rule with the solver alone, and says how long that took.
///
/// Without a chosen method, the solver gets bits. If they need more than `limit`,
/// whole numbers get up to `limit` again for what is still open. A chosen method
/// is the only one.
///
/// An error means that there is no answer: the rule can never apply, it is not a
/// rule at all, or the prover itself has a mistake.
pub fn prove_with(
    model: &TargetModel,
    rule: &Rule,
    method: Option<Method>,
    limit: Duration,
) -> Result<(Answer, Times), String> {
    check(model, rule)?;
    let budget = Budget::new(method, limit);
    let answer = match &rule.action {
        Action::Select(steps) => select::prove(model, rule, steps, &budget),
        Action::Rewrite(replacement) => rewrite::prove(model, rule, replacement, &budget),
    };
    let answer = match answer {
        Ok(()) => Answer::Proved,
        Err(Failure::Wrong(example)) => Answer::Wrong(example),
        Err(Failure::Unknown(reason)) => Answer::Unknown(budget.explain(reason)),
        Err(Failure::Unsupported(reason)) => Answer::Unsupported(reason),
        Err(Failure::Error(error)) => return Err(error),
    };
    Ok((answer, budget.times()))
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
        for tested in [&Ok(passed(5)), &late(5), &few, &none] {
            assert_eq!(combine(tested, failed), failed());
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
        }
    }
}
