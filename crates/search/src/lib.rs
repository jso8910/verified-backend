//! Finds rules without an LLM, by trying instructions.
//!
//! 1. A source makes candidates: rules that may be right. The only one so far is
//!    [`candidates`], which tries single instructions. It sorts out most wrong ones
//!    itself, because that is much faster for many at once.
//! 2. [`judge`] decides about candidates from any source. It knows nothing about
//!    how they were made.
//!
//! `docs/search.md` describes both. Only the prover has to be right.
mod code;
mod constant;
mod found;
mod instructions;
pub mod judge;
mod numbers;
pub mod pairs;
pub mod pattern;
mod trial;

use model::TargetModel;
use rules::Rule;

pub use found::{Compared, Found, LIMIT, Undecided, Versions, Work, Works, find, find_and_measure};

use pattern::Pattern;

/// Rules with one instruction for each pattern, in the order of the patterns. They
/// are right for a few inputs, or could not be tried. Also says how many
/// instructions with operands were tried.
pub fn candidates(model: &TargetModel, patterns: &[Pattern]) -> (Vec<Vec<Rule>>, usize) {
    let mut trials = trial::Trials::new(model);
    let mut found = vec![vec![]; patterns.len()];
    let mut count = 0;
    let mut shapes = vec![];
    for pattern in patterns {
        if !shapes.contains(&pattern.shape) {
            shapes.push(pattern.shape);
        }
    }
    for form in 0..model.syntax.forms.len() {
        for shape in &shapes {
            let same = patterns.iter().enumerate();
            let same: Vec<_> = same.filter(|(_, p)| p.shape == *shape).collect();
            let mut keep = |index: usize, rule| found[index].push(rule);
            count += instructions::rules(model, form, *shape, &same, Some(&mut trials), &mut keep);
        }
    }
    (found, count)
}
