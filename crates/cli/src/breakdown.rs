//! `vb breakdown`: what a run did, from its log, for `docs/runs/`.
//!
//! Before the last run, nothing about hidden programs or an unseen ISA may be in it. So:
//!
//! - It works only for public ISAs, and refuses a protected log.
//! - The runner puts no results of programs in it.
//! - A text from the log that names an unseen ISA, or any program of the benchmark, is
//!   withheld. Nobody may know which programs are hidden, so all count.
use std::{env, path::Path};

use anyhow::{Error, Result, bail};
use harness::{
    default_folder,
    log::{complete, parse},
    log_of,
};
use runner::breakdown::{self, Options};

use crate::{
    benchmark::names_program,
    unseen::{Scope, is_protected, names_unseen, require_public_text},
    with_model,
};

pub fn usage() -> &'static str {
    "       vb breakdown <run> [--hand-written <file>]"
}

/// Reads the log of the run in the default folder. Also says whether two answers contradicted
/// each other in this run, so that its result does not count.
pub fn breakdown(scope: &Scope, name: &str, hand_written: Option<&str>) -> Result<(String, bool)> {
    let folder = default_folder().map_err(Error::msg)?;
    read(scope, &folder, name, hand_written)
}

pub fn breakdown_in(
    scope: &Scope,
    folder: &Path,
    name: &str,
    hand_written: Option<&str>,
) -> Result<String> {
    read(scope, folder, name, hand_written).map(|(text, _)| text)
}

fn read(
    scope: &Scope,
    folder: &Path,
    name: &str,
    hand_written: Option<&str>,
) -> Result<(String, bool)> {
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
    let options = Options {
        name,
        hand_written: hand_written.as_deref(),
        // The list of programs is part of the tool, and was read above.
        may_show: &|text| may_show(text).unwrap_or(false),
    };
    let text = with_model(isa, |model, _| {
        breakdown::breakdown(model, &lines, whole.len() < log.len(), &options).map_err(Error::msg)
    });
    // Also the error for an unknown ISA, which quotes the log.
    let text = text.map_err(|error| match is_protected(&error) {
        true => error,
        false => showable(error.to_string()),
    })?;
    // In case that one got in at a place where nobody expected it.
    require_public_text(&text)?;
    if !may_show(&text)? {
        bail!("the breakdown would have something that it may not show");
    }
    Ok((text, breakdown::is_contradicted(&lines)))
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
