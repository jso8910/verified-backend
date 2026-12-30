//! Finds out the versions of the specification and of the tool, which a saved result
//! of the search depends on.
use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

/// What can change the result of the search.
const FILES: [&str; 6] = [
    "Cargo.lock",
    "crates/model/src",
    "crates/prover/src",
    "crates/rules/src",
    "crates/search/src",
    "crates/toy-isas/src",
];

fn main() -> io::Result<()> {
    let root = Path::new(&env::var("CARGO_MANIFEST_DIR").expect("Cargo sets it")).join("../..");
    let hash = source_hash::for_build_script(&root, &FILES.map(PathBuf::from))?;
    println!("cargo::rustc-env=VB_TOOL={hash}");
    let lock = fs::read_to_string(root.join("Cargo.lock"))?;
    let specification = specification(&lock).unwrap_or_default();
    println!("cargo::rustc-env=VB_SPECIFICATION={specification}");
    Ok(())
}

/// The revision of `isa-spec` in `Cargo.lock`. It has none if a folder replaces it.
fn specification(lock: &str) -> Option<&str> {
    let mut packages = lock.split("[[package]]");
    let package = packages.find(|package| package.contains("name = \"isa-spec\"\n"))?;
    let source = package
        .lines()
        .find_map(|line| line.strip_prefix("source = "))?;
    Some(source.trim_matches('"').rsplit_once('#')?.1)
}
