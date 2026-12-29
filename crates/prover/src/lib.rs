//! Decides whether a rule is correct for all inputs.
//!
//! [`prove`] is the only way in. `docs/prover.md` says what a proof means and what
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
use rules::{Action, Rule, check};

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

/// Decides about one rule, in about `limit` at most.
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
