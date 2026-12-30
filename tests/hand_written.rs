//! Finds the hand-written rules of an ISA. Tests of several crates include this file.
use std::path::{Path, PathBuf};

/// The proofs are beside it, with the ending `.proofs`. Files move from `unproved-rules` to
/// `hand-written-rules` once all of their rules are proved.
pub fn rule_file(isa: &str) -> PathBuf {
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests");
    let files = ["hand-written-rules", "unproved-rules"]
        .map(|folder| tests.join(folder).join(isa).with_extension("rules"));
    let [_, unproved] = &files;
    let found = files.iter().find(|file| file.exists());
    found.unwrap_or(unproved).clone()
}
