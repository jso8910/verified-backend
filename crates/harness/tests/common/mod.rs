//! Shared by the tests of `harness`, `server` and `runner`.
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use model::{QUESTION_LIMIT, TargetModel};
use proofs::Versions;

/// Enough for every rule in these tests.
pub const LIMIT: Duration = Duration::from_secs(60);

/// A new model of a toy ISA, which lives until the tests end.
pub fn model(name: &str) -> &'static TargetModel<'static> {
    model_within(name, QUESTION_LIMIT)
}

/// With another limit for each question about the work list. The model itself always gets
/// enough time.
pub fn model_within(name: &str, limit: Duration) -> &'static TargetModel<'static> {
    let mut all = toy_isas::all().into_iter();
    let target = all.find(|(machine, _)| machine.name == name).unwrap();
    let (machine, abi) = Box::leak(Box::new(target));
    let mut model = TargetModel::derive(machine, abi).unwrap();
    model.question_limit = limit;
    Box::leak(Box::new(model))
}

/// What the proofs for a toy ISA depend on.
pub fn versions(model: &TargetModel) -> Versions {
    Versions::new(model, "toy-isas").unwrap()
}

/// Where a test of this crate has its files.
pub fn path(name: &str) -> PathBuf {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/tests/");
    Path::new(folder).join(env!("CARGO_PKG_NAME")).join(name)
}

/// The path of a folder that does not exist yet.
pub fn folder(name: &str) -> PathBuf {
    let folder = path(name);
    let _ = fs::remove_dir_all(&folder);
    folder
}
