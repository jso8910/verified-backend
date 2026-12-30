//! Finds rules without an LLM, by trying instructions.
//!
//! 1. A source makes candidates: rules that may be right. The only one so far is
//!    [`candidates`], which tries single instructions. It sorts out most wrong ones
//!    itself, because that is much faster for many at once.
//! 2. [`judge`] decides about candidates from any source. It knows nothing about
//!    how they were made.
//!
//! `docs/search.md` describes both. Only the prover has to be right.
#[cfg(test)]
mod files;
mod found;
mod instructions;
pub mod judge;
mod numbers;
mod parallel;
pub mod pattern;
mod trial;

use model::TargetModel;
use rules::Rule;

pub use found::{Compared, Found, LIMIT, TRIED, Undecided, Versions, find};
pub use parallel::{in_parallel, try_in_parallel};

use pattern::{Pattern, by_shape};

/// Rules with one instruction for each pattern, in the order of the patterns. They
/// are right for a few inputs, or could not be tried. Also says how many
/// instructions with operands were tried. An error means that a question about the
/// target has no answer.
pub fn candidates(
    model: &TargetModel,
    patterns: &[Pattern],
) -> Result<(Vec<Vec<Rule>>, usize), String> {
    let mut trials = trial::Trials::new(model);
    let mut found = vec![vec![]; patterns.len()];
    let mut count = 0;
    let shapes = by_shape(patterns);
    for form in 0..model.syntax.forms.len() {
        for (shape, same) in &shapes {
            let mut keep = |index: usize, rule| found[index].push(rule);
            count += instructions::rules(model, form, *shape, same, Some(&mut trials), &mut keep)?;
        }
    }
    Ok((found, count))
}
