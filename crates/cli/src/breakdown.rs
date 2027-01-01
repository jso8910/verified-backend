//! `vb breakdown`: what a run did, from its log, for `docs/runs/`.
//!
//! Before the last run, nothing about hidden programs or an unseen ISA may be in it. So:
//!
//! - It works only for public ISAs, and refuses a protected log.
//! - The runner puts no results of programs in it.
//! - A text from the log that names an unseen ISA, or any program of the benchmark, is
//!   withheld. Nobody may know which programs are hidden, so all count.
use std::{borrow::Cow, cell::Cell, env, path::Path};

use anyhow::{Error, Result, bail};
use harness::{
    default_folder, files_of, full_name,
    log::{complete, parse},
    log_of, proofs_in,
};
use runner::breakdown::{self, Options, Origins};

use crate::{
    benchmark::names_program,
    rule_files::read_if_there,
    unseen::{Protected, Scope, is_protected, names_unseen, require_public_text},
    with_model,
};

/// The folder for the files of all finished runs. In git, so the commands that use it belong
/// in the main folder of the repository.
pub const RULES: &str = runner::RULES;

pub fn usage() -> &'static str {
    "       vb breakdown <run>[/<optimization>] [--hand-written <file>] [--rules <folder of the rules of all runs>]"
}

/// Reads the log of the run in the default folder, and its files in the folder for all
/// finished runs. Also says why the result of the run does not count, or why nobody knows
/// whether it does.
pub fn breakdown(
    scope: &Scope,
    name: &str,
    hand_written: Option<&str>,
    finished: &Path,
) -> Result<(String, Option<String>)> {
    let folder = default_folder().map_err(Error::msg)?;
    breakdown_with(scope, &folder, name, hand_written, finished)
}

pub fn breakdown_in(
    scope: &Scope,
    folder: &Path,
    name: &str,
    hand_written: Option<&str>,
) -> Result<String> {
    breakdown_with(scope, folder, name, hand_written, Path::new(RULES)).map(|(text, _)| text)
}

/// The same for other folders, and also says whether the result counts.
pub fn breakdown_with(
    scope: &Scope,
    folder: &Path,
    name: &str,
    hand_written: Option<&str>,
    finished: &Path,
) -> Result<(String, Option<String>)> {
    // The name is in the breakdown.
    if !may_show(name)? {
        bail!("the name of the run is about something that a breakdown may not show");
    }
    let log = scope.read(log_of(folder, name).map_err(Error::msg)?)?;
    let hand_written = hand_written.map(|file| scope.read(file)).transpose()?;
    // Before anything else, because an error about a line can quote it.
    require_public_text(log.lines().next().unwrap_or_default())?;
    let whole = complete(log.as_bytes());
    let lines = parse(whole).map_err(showable)?;
    let isa = breakdown::isa(&lines).map_err(showable)?;
    let proofs = proofs_in(&files_of(finished, isa, name), isa);
    let rules = read_if_there(scope, &proofs.with_extension("rules"))?;
    let proofs = read_if_there(scope, &proofs)?;
    let text = with_model(isa, |model, _| {
        let (rules, proofs) = (rules.as_deref(), proofs.as_deref());
        let is_protected_log = Cell::new(false);
        let (run, _) = name.split_once('/').unwrap_or((name, ""));
        // The other logs that the start of an optimization names.
        let other = |wanted: Option<&str>| {
            let name = wanted.map_or(run.into(), |part| full_name(run, part));
            let log = scope.read(log_of(folder, &name)?).map_err(|error| {
                is_protected_log.set(is_protected_log.get() || is_protected(&error));
                format!("the log of {name} cannot be read")
            })?;
            parse(complete(log.as_bytes())).map(Cow::Owned)
        };
        let origins = breakdown::origins(model, name, &lines, rules, proofs, &other);
        if is_protected_log.get() {
            bail!(Protected);
        }
        let origins = origins.map_err(Error::msg)?;
        let options = Options {
            name,
            hand_written: hand_written.as_deref(),
            // The list of programs is part of the tool, and was read above.
            may_show: &|text| may_show(text).unwrap_or(false),
            origins: &origins,
        };
        let is_cut = whole.len() < log.len();
        let text = breakdown::breakdown(model, &lines, is_cut, &options).map_err(Error::msg)?;
        Ok((text, origins))
    });
    // Also the error for an unknown ISA, which quotes the log.
    let (text, origins) = text.map_err(|error| match is_protected(&error) {
        true => error,
        false => showable(error.to_string()),
    })?;
    // In case that one got in at a place where nobody expected it.
    require_public_text(&text)?;
    if !may_show(&text)? {
        bail!("the breakdown would have something that it may not show");
    }
    Ok((text, problem(breakdown::is_contradicted(&lines), &origins)))
}

/// Without names of rules. The breakdown has the details.
fn problem(is_contradicted: bool, origins: &Origins) -> Option<String> {
    let does_not_count = "the result of this run does not count";
    match origins {
        _ if is_contradicted => Some(format!(
            "{does_not_count}: two answers about a rule contradict each other"
        )),
        Origins::Mismatch(_) => Some(format!("{does_not_count}: its files do not match its log")),
        Origins::NoFiles => Some(
            "the origins of the rules were not checked, because files of the run are missing. Its \
             result does not count as final until they are"
                .into(),
        ),
        Origins::UnknownFiles => Some(
            "the origins of the rules were not checked, because the log of the run does not say \
             that it wrote its files. Its result does not count as final until they are"
                .into(),
        ),
        Origins::NothingWritten | Origins::Same => None,
    }
}

/// An error about a log can quote it, so it follows the same rules.
fn showable(error: String) -> Error {
    match may_show(&error) {
        Ok(true) => Error::msg(error),
        _ => {
            Error::msg("the log or the rule file has a mistake, and the text about it is withheld")
        }
    }
}

/// Also withholds paths in the home folder, because the breakdown becomes public.
fn may_show(text: &str) -> Result<bool> {
    let home = env::home_dir().map(|home| home.to_string_lossy().into_owned());
    let is_private = home.is_some_and(|home| home.len() > 1 && text.contains(&home));
    Ok(!is_private && !names_unseen(text) && !names_program(text).map_err(Error::msg)?)
}
