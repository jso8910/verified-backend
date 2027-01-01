//! Reads rule files and the proofs beside them.
use std::{
    io,
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Error, Result, anyhow, bail};
use model::TargetModel;
use proofs::{Allowed, ProofFile};
use prover::STACK_POINTER_LIMIT;
use rules::{Rule, RuleSet};

use crate::{unseen::Scope, versions};

/// Where a backend gets its rules, and which.
#[derive(Clone, Copy)]
pub struct RuleSource<'r> {
    pub directory: &'r Path,
    pub allowed: Allowed,
    /// Only those for required entries of the work list.
    pub only_required: bool,
    /// For tests: asks the prover for each answer about the stack pointer that no valid
    /// proof has, with this limit, and fails if there is still none. Otherwise a rule that
    /// is not proved gets no permission for the stack pointer, and nobody hears about it.
    pub ask: Option<Duration>,
}

impl<'r> RuleSource<'r> {
    /// For the tests of generated compilers. Outdated proofs are allowed, because every
    /// change of the prover makes them so, but no answer may be missing.
    pub fn for_tests(directory: &'r Path, only_required: bool) -> Self {
        Self {
            directory,
            allowed: Allowed {
                hand_written: true,
                unproved: true,
            },
            only_required,
            ask: Some(STACK_POINTER_LIMIT),
        }
    }

    /// The rule file of an ISA.
    pub fn file(&self, model: &TargetModel) -> PathBuf {
        self.directory
            .join(&model.machine.name)
            .with_extension("rules")
    }

    /// Reads the rules of an ISA with their proofs. Each needs a valid one, unless
    /// something else is allowed. Leaves out nothing yet. Also gives what the generated
    /// code must say about the rules.
    pub fn read(&self, scope: &Scope<'_>, model: &TargetModel) -> Result<(RuleSet, String)> {
        let path = self.file(model);
        let file = path.display();
        let mut rules =
            RuleSet::parse(model, &scope.read(&path)?).map_err(|e| anyhow!("{file}: {e}"))?;
        let versions = versions(model)?;
        let proofs = match read_proofs(scope, &path)? {
            Some(proofs) => proofs,
            None if self.allowed.unproved => ProofFile {
                versions: versions.clone(),
                entries: vec![],
            },
            None => bail!(
                "{file}: nothing has proved these rules, so using them needs --allow-unproved"
            ),
        };
        let note = proofs.allow(model, &versions, &mut rules, self.allowed);
        let note = note.map_err(|error| anyhow!("{file}: these rules cannot be used:\n{error}"))?;
        if let Some(limit) = self.ask {
            let answered = prover::mark_all(model, &mut rules, limit);
            answered.map_err(|error| anyhow!("{file}: {error}"))?;
        }
        Ok((rules, note))
    }
}

/// Writes [`rules::Rule::moves_sp`] for each rule of a file. Takes the answers of the valid
/// proofs beside it, and asks the prover for all others.
///
/// If the proofs cannot be read or belong to more than one run, it asks about every rule.
/// That is no error here, because only `vb generate` decides which rules may be used.
pub fn mark(scope: &Scope<'_>, model: &TargetModel, file: &Path, set: &mut RuleSet) -> Result<()> {
    if let Ok(Some(proofs)) = read_proofs(scope, file)
        && let Ok(versions) = versions(model)
    {
        // A rule without a valid proof gets the mark for "no answer". An error marks nothing.
        let everything = Allowed {
            hand_written: true,
            unproved: true,
        };
        let _ = proofs.allow(model, &versions, set, everything);
    }
    prover::mark_missing(model, set, STACK_POINTER_LIMIT).map_err(Error::msg)
}

/// The rules for a work list, and the `combine` rules. Names the second ones on stderr,
/// because no entry of the list says anything about them.
pub fn split_combines(set: RuleSet) -> (RuleSet, Vec<Rule>) {
    let (rules, combines) = set.split_combines();
    if !combines.is_empty() {
        let names: Vec<_> = combines.iter().map(|rule| &*rule.name).collect();
        eprintln!(
            "These `combine` rules cover nothing in the work list: {}",
            names.join(", ")
        );
    }
    (rules, combines)
}

/// Where the proofs of a rule file are.
pub fn proofs_of(rules: &Path) -> PathBuf {
    rules.with_extension("proofs")
}

/// The proofs beside a rule file, if there are any.
pub fn read_proofs(scope: &Scope<'_>, rules: &Path) -> Result<Option<ProofFile>> {
    let path = proofs_of(rules);
    let file = read_if_there(scope, &path)?.map(|text| {
        let file = ProofFile::read(&text).map_err(|error| anyhow!("{error}"));
        file.with_context(|| format!("cannot read {}", path.display()))
    });
    file.transpose()
}

/// The text of a file, or `None` if there is no such file.
pub(crate) fn read_if_there(scope: &Scope<'_>, file: &Path) -> Result<Option<String>> {
    let is_missing = |error: &Error| {
        let error = error.downcast_ref::<io::Error>();
        error.is_some_and(|error| error.kind() == io::ErrorKind::NotFound)
    };
    match scope.read(file) {
        Ok(text) => Ok(Some(text)),
        Err(error) if is_missing(&error) => Ok(None),
        Err(error) => Err(error),
    }
}
