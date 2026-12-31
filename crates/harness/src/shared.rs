//! What the harnesses share: the files and folders of a run.
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use emit::Files;
use model::TargetModel;
use proofs::store_contradictions;
use prover::STACK_POINTER_LIMIT;
use rules::RuleSet;

use crate::{
    log::{Contradiction, Event, Log},
    proved::NotAgain,
};

/// Where the logs of all runs are: `$VB_RUNS`, or a folder beside LLVM.
pub fn default_folder() -> Result<PathBuf, String> {
    programs::outside("VB_RUNS", "vb-runs")
}

/// What a run does with the rules for larger patterns that its search finds. If there are
/// very many, checking them together takes long.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub enum LargerRules {
    /// Takes them if there are at most this many. With more, the run stops after the search,
    /// and waits until somebody continues it with one of the others.
    UpTo(usize),
    Take,
    LeaveOut,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct Settings {
    /// The time of the solver for each rule. It gets a default as soon as one is chosen
    /// from measured times.
    pub proof_limit: Duration,
    /// The time of the solver for the question whether a rule may move the stack pointer.
    /// Only tests change it.
    pub stack_pointer_limit: Duration,
    /// The time of the solver for all proofs of one pattern together, in the search.
    pub pattern_limit: Duration,
    pub larger_rules: LargerRules,
    /// How many instructions `find_instructions` shows with their full meaning.
    pub full_matches: usize,
    /// How long all arguments of one call can be together, as JSON, with the name of the tool.
    pub call_bytes: usize,
    /// How long the earlier submissions can be that `work_list` shows for an entry, and
    /// the new versions of rules that a refusal shows.
    pub shown_characters: usize,
    /// How long the text of the rules in one submission can be.
    pub submission_bytes: usize,
    /// How many rules one submission can have. Each can use the whole time of the solver.
    pub submission_rules: usize,
    /// How many instructions one call can run. The answer has a line for each.
    pub run_instructions: usize,
    pub report_characters: usize,
    /// For each agent.
    pub calls_at_once: usize,
}

impl Settings {
    pub fn new(proof_limit: Duration) -> Self {
        Self {
            proof_limit,
            stack_pointer_limit: STACK_POINTER_LIMIT,
            pattern_limit: ::search::PATTERN_LIMIT,
            larger_rules: LargerRules::UpTo(200),
            full_matches: 20,
            call_bytes: 128 << 10,
            shown_characters: 100_000,
            submission_bytes: 64 << 10,
            submission_rules: 50,
            run_instructions: 50,
            report_characters: 10_000,
            calls_at_once: 4,
        }
    }
}

/// What everybody hears if there are contradictions.
pub fn reason_of(all: &[Contradiction]) -> Option<String> {
    let reasons: Vec<_> = all.iter().map(|why| &*why.reason).collect();
    (!reasons.is_empty()).then(|| reasons.join("\n"))
}

/// The error if rules are not proved again. Contradictions also go into the log, so that
/// nobody can try again, and then into the file with the proofs, if there can be one.
pub fn not_again(
    model: &TargetModel,
    log: &mut Log,
    proofs: Option<&Path>,
    why: NotAgain,
) -> String {
    match why {
        NotAgain::Unproved(reason) => reason,
        NotAgain::Wrong(all) => {
            let mut reason = reason_of(&all).unwrap_or_default();
            if let Err(error) = log.append(Event::Contradicted(all.clone())) {
                reason += &format!(". Also, {error}");
            }
            with_files(model, reason, &all, proofs)
        }
    }
}

/// Writes contradictions into the file with the proofs, so that no compiler uses these
/// rules any more. Returns the reason, and why this was not possible.
pub fn with_files(
    model: &TargetModel,
    mut reason: String,
    all: &[Contradiction],
    proofs: Option<&Path>,
) -> String {
    let Some(proofs) = proofs else {
        return reason;
    };
    let (mut rules, mut errors) = (vec![], vec![]);
    for why in all {
        match RuleSet::parse(model, &why.rule) {
            Ok(set) => rules.extend(set.rules.into_iter().map(|rule| (rule, why.about()))),
            Err(error) => errors.push(error),
        }
    }
    let missing = match store_contradictions(proofs, model, &rules) {
        Ok(missing) => missing,
        Err(error) => {
            errors.push(error);
            vec![]
        }
    };
    if !errors.is_empty() {
        reason += &format!(
            ". Also, the file with the proofs of this run does not say this, so nobody may use \
             its rules: {}",
            errors.join("; ")
        );
    }
    if !missing.is_empty() {
        reason += &format!(
            ". Also, the file with the proofs of this run does not have this rule, under any name, \
             so it does not say this: `{}`",
            missing.join("`, `")
        );
    }
    reason
}

/// The folder with the files of a run, inside of the one for all finished runs.
pub fn files_of(finished: &Path, isa: &str, run: &str) -> PathBuf {
    finished.join(isa).join(run)
}

/// The file with the proofs in the folder of a run.
pub fn proofs_in(files: &Path, isa: &str) -> PathBuf {
    files.join(format!("{isa}.proofs"))
}

/// Writes a folder completely or not at all. It may exist already with the same files,
/// if the program was killed right after it had written them, or with those of `earlier`,
/// which this replaces.
///
/// If the program is killed in between, the folder has all old files, all new files, or
/// does not exist. Then the old ones are beside it, and writing again repairs it.
pub fn write_whole(folder: &Path, files: &Files, earlier: &[Files]) -> Result<(), String> {
    let explain = |error| format!("cannot write {}: {error}", folder.display());
    let name = folder.file_name().expect("it is the name of the run");
    let beside = |what: &str| folder.with_file_name(format!(".{}.{what}", name.display()));
    let (new, old) = (beside("new"), beside("old"));
    let remove_old = || match old.exists() {
        true => fs::remove_dir_all(&old).map_err(explain),
        false => Ok(()),
    };
    if folder.exists() {
        // They were replaced, or are from a time when the folder was written again.
        remove_old()?;
        let count = fs::read_dir(folder).map_err(explain)?.count();
        let has = |files: &Files| {
            let is_same = |(name, text): (&String, &String)| {
                fs::read_to_string(folder.join(name)).is_ok_and(|old| old == *text)
            };
            count == files.len() && files.iter().all(is_same)
        };
        if has(files) {
            return Ok(());
        }
        if !earlier.iter().any(has) {
            return Err(format!("{} has other files already", folder.display()));
        }
    }
    emit::write(&new, files).map_err(explain)?;
    if folder.exists() {
        fs::rename(folder, &old).map_err(explain)?;
    }
    fs::rename(&new, folder).map_err(explain)?;
    remove_old()
}

/// The file with the log of a run, for whoever only reads it.
pub fn log_of(folder: &Path, name: &str) -> Result<PathBuf, String> {
    let file = folder_of(folder, name)?.join(crate::log::FILE);
    match file.is_file() {
        true => Ok(file),
        false => Err(format!("there is no log of a run {name}")),
    }
}

/// A run is a folder inside of the folder of all runs, and nothing else.
pub fn folder_of(folder: &Path, name: &str) -> Result<PathBuf, String> {
    let is_plain = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    if name.is_empty() || !name.chars().all(is_plain) {
        return Err(format!(
            "`{name}` cannot be the name of a run: use letters, digits, `-` and `_`"
        ));
    }
    Ok(folder.join(name))
}
