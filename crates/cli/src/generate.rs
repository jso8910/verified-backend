//! Writes the targets of ISAs, with the rules of a folder.
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Error, Result, anyhow, bail};
use emit::{Files, trial};
use harness::missing;
use model::TargetModel;
use rules::{
    RuleSet,
    work_list::{Entry, State, WorkList},
};

use crate::{
    rule_files::RuleSource,
    unseen::{Scope, is_protected},
    with_model_within,
};

/// Writes the targets of ISAs. Those of an unseen ISA must be in the folder for it.
pub fn generate(
    scope: &Scope<'_>,
    directory: &str,
    rules: Option<RuleSource>,
    isas: &[&str],
    question_limit: Duration,
) -> Result<()> {
    for isa in isas {
        scope.with_model(isa, question_limit, |model, machine_number| {
            let rules = rules.as_ref();
            let rules = rules.map(|source| read_rules(scope, model, source, isa));
            let rules = rules.transpose()?;
            let (rules, note) = match &rules {
                Some((rules, note)) => (Some(rules), note.as_str()),
                None => (None, ""),
            };
            let files = emit::emit(model, machine_number, rules, note);
            let files = files.map_err(|error| anyhow!("{isa}: {error}"))?;
            write(scope, &Path::new(directory).join(&model.names.id), files)
        })?;
    }
    Ok(())
}

/// The folder of an ISA's target for trials. An older target there is read, and an error
/// could quote it, so this refuses a protected folder or file first, also behind a link.
fn trial_folder(scope: &Scope<'_>, directory: &str, model: &TargetModel) -> Result<PathBuf> {
    let directory = Path::new(directory).join(&model.names.id);
    scope.prepare_folder(&directory)?;
    refuse_protected(scope, &trial::described_file(&directory))?;
    Ok(directory)
}

/// For a file that `emit` reads, which knows nothing about protected ones. It explains
/// other errors itself, such as a missing file.
fn refuse_protected(scope: &Scope<'_>, file: &Path) -> Result<()> {
    match scope.read(file) {
        Err(error) if is_protected(&error) => Err(error),
        _ => Ok(()),
    }
}

/// Writes the targets of compilers for trials, which load their rules. If such a target is
/// there already, it still knows the pseudo-instructions that it had.
pub fn generate_for_trials(
    scope: &Scope<'_>,
    directory: &str,
    rules: &RuleSource,
    isas: &[&str],
    question_limit: Duration,
) -> Result<()> {
    for isa in isas {
        with_model_within(isa, question_limit, |model, machine_number| {
            let directory = trial_folder(scope, directory, model)?;
            let (rules, note) = read_rules(scope, model, rules, isa)?;
            let target = trial::Target::new(model, machine_number, &rules, &note, &directory);
            let target = target.map_err(|error| anyhow!("{isa}: {error}"))?;
            write(scope, &directory, target.files)
        })?;
    }
    Ok(())
}

/// Compiles the rules of an ISA as a library for the compiler for trials in LLVM's build
/// directory `build`, which was built from the targets in `directory`. Prints what the
/// library says about its rules, and a warning if the final compiler has fewer register
/// classes.
pub fn trial_rules(
    scope: &Scope<'_>,
    [directory, build, library]: [&str; 3],
    rules: &RuleSource,
    isa: &str,
    question_limit: Duration,
) -> Result<trial::Outcome> {
    with_model_within(isa, question_limit, |model, machine_number| {
        let directory = trial_folder(scope, directory, model)?;
        refuse_protected(scope, &trial::commands_file(Path::new(build)))?;
        let (rules, note) = read_rules(scope, model, rules, isa)?;
        let target = trial::Target::new(model, machine_number, &rules, &note, &directory);
        let target = target.map_err(Error::msg)?;
        let outcome = trial::build(&target, &directory, Path::new(build), Path::new(library));
        let outcome = outcome.map_err(Error::msg)?;
        if let trial::Outcome::Library(_) = outcome {
            eprint!("{note}");
            if let Some(warning) = target.warning() {
                eprintln!("{isa}: warning: {warning}");
            }
        }
        Ok(outcome)
    })
}

/// Makes the folder of a target contain exactly these files. Those about an unseen ISA get
/// the warning.
pub fn write(scope: &Scope<'_>, directory: &Path, mut files: Files) -> Result<()> {
    for (path, text) in &mut files {
        scope.add_warning(path, text)?;
    }
    scope.prepare_folder(directory)?;
    emit::write(directory, &files).with_context(|| format!("cannot write {}", directory.display()))
}

/// Reads an ISA's rules, which must cover every required entry of its work list without the
/// `combine` rules. Also gives what the generated code must say about them.
pub fn read_rules(
    scope: &Scope<'_>,
    model: &TargetModel,
    source: &RuleSource,
    isa: &str,
) -> Result<(RuleSet, String)> {
    let (rules, note) = source.read(scope, model)?;
    let (mut rules, mut combines) = rules.split_combines();
    let explain = |error| anyhow!("{isa}: {error}");
    let mut list = WorkList::with_combines(model, &rules, &combines).map_err(explain)?;
    let missing = missing(&list);
    if !missing.is_empty() {
        bail!("{isa}: {}", missing.join("\n"));
    }
    if source.only_required {
        rules = rules.only_required(model).map_err(explain)?;
        // No entry of the list requires one.
        combines.clear();
        list = WorkList::new(model, &rules).map_err(explain)?;
    }
    let is_open = |entry: &&Entry| entry.state == State::Open;
    let open = list.entries.iter().filter(is_open);
    let open: Vec<_> = open.map(|entry| &*entry.name).collect();
    if !open.is_empty() {
        eprintln!(
            "{isa}: no rule covers these, which is allowed: {}",
            open.join(", ")
        );
    }
    let without_effect = rules.check_combines(&combines).map_err(explain)?;
    for warning in list.warnings.iter().chain(&without_effect) {
        eprintln!("{isa}: {warning}");
    }
    rules.rules.extend(combines);
    Ok((rules, note))
}
