//! Writes the LLVM targets that the tests of generated compilers use:
//!
//!     cargo run --package cli --example test-targets DIRECTORY [--only-required] ISA...
//!
//! Like `vb generate` with the hand-written rules, but it asks the prover for answers that
//! the stored proofs do not have. See `RuleSource::for_tests`.
use anyhow::{Result, bail};
use cli::{generate::generate, rule_files::RuleSource, unseen::PUBLIC};
use model::QUESTION_LIMIT;

#[path = "../../../tests/hand_written.rs"]
mod hand_written;

fn main() -> Result<()> {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let arguments: Vec<_> = arguments.iter().map(String::as_str).collect();
    let (directory, only_required, isas) = match &arguments[..] {
        [directory, "--only-required", isas @ ..] => (directory, true, isas),
        [directory, isas @ ..] => (directory, false, isas),
        [] => bail!("expected a directory and ISAs"),
    };
    if isas.is_empty() || isas.iter().any(|isa| isa.starts_with('-')) {
        bail!("expected a directory and ISAs");
    }
    for isa in isas {
        let rules = hand_written::rule_file(isa);
        let rules = RuleSource::for_tests(rules.parent().unwrap(), only_required);
        generate(&PUBLIC, directory, Some(rules), &[isa], QUESTION_LIMIT)?;
    }
    Ok(())
}
