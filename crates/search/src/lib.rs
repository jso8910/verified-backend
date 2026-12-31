//! Finds rules without an LLM, by trying instructions.
//!
//! 1. A source makes candidates: rules that may be right. [`candidates`] tries single
//!    instructions, `constant` the same for single constants, and [`pairs`] sequences
//!    of two. They sort out most wrong ones themselves, because that is much faster for
//!    many at once. [`reading`] goes the other way for larger patterns: from what an
//!    instruction does to the pattern.
//! 2. [`judge`] decides about candidates from any source. It knows nothing about
//!    how they were made.
//!
//! `docs/search.md` describes both. Only the prover has to be right.
mod code;
mod constant;
#[cfg(test)]
mod files;
mod found;
mod instructions;
pub mod judge;
mod limits;
mod numbers;
pub mod pairs;
mod parallel;
pub mod pattern;
mod progress;
pub mod reading;
mod trial;

use model::TargetModel;
use rules::Rule;

pub use found::{
    Compared, Found, SHAPE_LIMIT, TRIED, Undecided, Unread, Versions, Work, Works, find,
    find_and_measure, find_in_parts, find_larger,
};
pub use limits::{LIMIT, Limits, PATTERN_LIMIT};
pub use parallel::{in_parallel, try_in_parallel};
pub use progress::{Looked, Progress};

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
