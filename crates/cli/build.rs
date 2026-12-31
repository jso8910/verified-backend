//! Finds out which commit the program is built from. The log of a run names it.
#[path = "src/commit.rs"]
mod commit;

use std::{env, path::Path};

fn main() {
    let root = Path::new(&env::var("CARGO_MANIFEST_DIR").expect("Cargo sets it")).join("../..");
    for path in commit::watched(&root) {
        println!("cargo::rerun-if-changed={}", path.display());
    }
    let (hash, is_changed) = commit::commit(&root).unwrap_or_default();
    println!("cargo::rustc-env=VB_COMMIT={hash}");
    println!("cargo::rustc-env=VB_IS_CHANGED={is_changed}");
}
