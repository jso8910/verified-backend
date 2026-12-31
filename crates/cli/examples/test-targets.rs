//! Writes the LLVM targets that the tests of generated compilers use:
//!
//!     cargo run --package cli --example test-targets DIRECTORY [--only-required] ISA...
//!
//! Like `vb generate` with the hand-written rules, but it asks the prover for answers that
//! the stored proofs do not have. See `RuleSource::for_tests`. With all rules, the target
//! of `test_rules::ISA` gets more, which only some tests use.
use std::{path::Path, process::ExitCode};

use anyhow::{Error, Result, bail};
use cli::{
    generate::{self, generate},
    rule_files::RuleSource,
    unseen::{self, Scope},
};
use model::QUESTION_LIMIT;

#[path = "../../../tests/hand_written.rs"]
mod hand_written;
#[path = "../tests/common/random_number.rs"]
mod random_number;
#[path = "../tests/common/test_rules.rs"]
mod test_rules;

/// For an unseen ISA, this prints only "passed" or "not passed", like `vb`.
fn main() -> ExitCode {
    unseen::run(unseen::TARGETS, write_targets)
}

fn write_targets(scope: &Scope<'_>, arguments: &[&str]) -> Result<()> {
    let (directory, only_required, isas) = match arguments {
        [directory, "--only-required", isas @ ..] => (directory, true, isas),
        [directory, isas @ ..] => (directory, false, isas),
        [] => bail!("expected a directory and ISAs"),
    };
    if isas.is_empty() || isas.iter().any(|isa| isa.starts_with('-')) {
        bail!("expected a directory and ISAs");
    }
    for isa in isas {
        if *isa == test_rules::ISA && !only_required {
            generate_with_test_rules(scope, directory)?;
            continue;
        }
        let rules = hand_written::rule_file(isa);
        let rules = RuleSource::for_tests(rules.parent().unwrap(), only_required);
        generate(scope, directory, Some(rules), &[isa], QUESTION_LIMIT)?;
    }
    Ok(())
}

fn generate_with_test_rules(scope: &Scope<'_>, directory: &str) -> Result<()> {
    scope.with_model(test_rules::ISA, QUESTION_LIMIT, |model, machine_number| {
        let (set, _) = test_rules::all_rules(model);
        let note = "UNPROVED: nothing has proved these rules. Use them only in tests.";
        let files = emit::emit(model, machine_number, Some(&set), note).map_err(Error::msg)?;
        generate::write(scope, &Path::new(directory).join(&model.names.id), files)
    })
}
