//! Writes the targets of ISAs, with the rules of a folder.
use std::{path::Path, time::Duration};

use anyhow::{Context, Result, anyhow, bail};
use emit::Files;
use harness::missing;
use model::TargetModel;
use rules::{
    RuleSet,
    work_list::{Entry, State, WorkList},
};

use crate::{rule_files::RuleSource, unseen::Scope};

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

/// Makes the folder of a target contain exactly these files. Those about an unseen ISA get
/// the warning.
pub fn write(scope: &Scope<'_>, directory: &Path, mut files: Files) -> Result<()> {
    for (path, text) in &mut files {
        scope.add_warning(path, text)?;
    }
    scope.prepare_folder(directory)?;
    emit::write(directory, &files).with_context(|| format!("cannot write {}", directory.display()))
}

/// Reads an ISA's rules, which must cover every required entry of its work list. Also
/// gives what the generated code must say about them.
fn read_rules(
    scope: &Scope<'_>,
    model: &TargetModel,
    source: &RuleSource,
    isa: &str,
) -> Result<(RuleSet, String)> {
    let (mut rules, note) = source.read(scope, model)?;
    let explain = |error| anyhow!("{isa}: {error}");
    let mut list = WorkList::new(model, &rules).map_err(explain)?;
    let missing = missing(&list);
    if !missing.is_empty() {
        bail!("{isa}: {}", missing.join("\n"));
    }
    if source.only_required {
        rules = rules.only_required(model).map_err(explain)?;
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
    for warning in &list.warnings {
        eprintln!("{isa}: {warning}");
    }
    Ok((rules, note))
}
