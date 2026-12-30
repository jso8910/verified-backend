//! Finds out the versions of the specification and of the tool, which a saved result
//! of the search depends on.
#[path = "src/files.rs"]
mod files;

use std::{
    env,
    error::Error,
    fs,
    path::{Path, PathBuf},
};

use files::FILES;

fn main() -> Result<(), Box<dyn Error>> {
    let root = Path::new(&env::var("CARGO_MANIFEST_DIR").expect("Cargo sets it")).join("../..");
    let hash = source_hash::for_build_script(&root, &FILES.map(PathBuf::from))?;
    println!("cargo::rustc-env=VB_TOOL={hash}");
    let lock = fs::read_to_string(root.join("Cargo.lock"))?;
    // What is in a folder can change, so there is no version if one replaces a crate.
    let is_replaced = source_hash::replaced::for_build_script(&root.canonicalize()?)?;
    let specification = specification(&lock).filter(|_| !is_replaced);
    let specification = specification.unwrap_or_default();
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
