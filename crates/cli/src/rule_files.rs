//! Reads rule files and the proofs beside them.
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, anyhow, bail};
use model::TargetModel;
use proofs::{Allowed, ProofFile};
use rules::RuleSet;

use crate::versions;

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
    pub fn read(&self, model: &TargetModel) -> Result<(RuleSet, String)> {
        let path = self
            .directory
            .join(&model.machine.name)
            .with_extension("rules");
        let file = path.display();
        let mut rules = RuleSet::parse(model, &read(&path)?).map_err(|e| anyhow!("{file}: {e}"))?;
        let versions = versions(model)?;
        let proofs = match read_proofs(&path)? {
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

pub fn read(file: &Path) -> Result<String> {
    fs::read_to_string(file).with_context(|| format!("cannot read {}", file.display()))
}

/// Where the proofs of a rule file are.
pub fn proofs_of(rules: &Path) -> PathBuf {
    rules.with_extension("proofs")
}

/// The proofs beside a rule file, if there are any.
pub fn read_proofs(rules: &Path) -> Result<Option<ProofFile>> {
    let path = proofs_of(rules);
    let explain = || format!("cannot read {}", path.display());
    match fs::read_to_string(&path) {
        Ok(text) => {
            let file = ProofFile::read(&text).map_err(|error| anyhow!("{error}"));
            file.map(Some).with_context(explain)
        }
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(explain),
    }
}
