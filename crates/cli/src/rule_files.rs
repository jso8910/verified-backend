//! Reads rule files and the proofs beside them.
use std::{
    io,
    path::{Path, PathBuf},
};

use anyhow::{Context, Error, Result, anyhow, bail};
use model::TargetModel;
use proofs::{Allowed, ProofFile};
use rules::RuleSet;

use crate::{unseen::Scope, versions};

/// Where a backend gets its rules, and which.
pub struct RuleSource<'r> {
    pub directory: &'r Path,
    pub allowed: Allowed,
    /// Only those for required entries of the work list.
    pub only_required: bool,
}

impl RuleSource<'_> {
    /// Reads the rules of an ISA with their proofs. Each needs a valid one, unless
    /// something else is allowed. Leaves out nothing yet. Also gives what the generated
    /// code must say about the rules.
    pub fn read(&self, scope: &Scope<'_>, model: &TargetModel) -> Result<(RuleSet, String)> {
        let path = self
            .directory
            .join(&model.machine.name)
            .with_extension("rules");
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
        Ok((rules, note))
    }
}

/// Where the proofs of a rule file are.
pub fn proofs_of(rules: &Path) -> PathBuf {
    rules.with_extension("proofs")
}

/// The proofs beside a rule file, if there are any.
pub fn read_proofs(scope: &Scope<'_>, rules: &Path) -> Result<Option<ProofFile>> {
    let path = proofs_of(rules);
    let is_missing = |error: &Error| {
        let error = error.downcast_ref::<io::Error>();
        error.is_some_and(|error| error.kind() == io::ErrorKind::NotFound)
    };
    match scope.read(&path) {
        Ok(text) => {
            let file = ProofFile::read(&text).map_err(|error| anyhow!("{error}"));
            file.map(Some)
                .with_context(|| format!("cannot read {}", path.display()))
        }
        Err(error) if is_missing(&error) => Ok(None),
        Err(error) => Err(error),
    }
}
