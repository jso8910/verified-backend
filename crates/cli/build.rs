//! Finds out which commit the program is built from, and the hashes of the source code that
//! can change a measurement. The log of a run names them.
#[path = "src/commit.rs"]
mod commit;

use std::{env, path::Path};

use source_hash::packages::{Packages, watch_choice};

fn main() {
    let root = Path::new(&env::var("CARGO_MANIFEST_DIR").expect("Cargo sets it")).join("../..");
    for path in commit::watched(&root) {
        println!("cargo::rerun-if-changed={}", path.display());
    }
    let (hash, is_changed) = commit::commit(&root).unwrap_or_default();
    println!("cargo::rustc-env=VB_COMMIT={hash}");
    println!("cargo::rustc-env=VB_IS_CHANGED={is_changed}");

    let packages = Packages::of_build_script().expect("Cargo knows its crates");
    for (variable, name) in [("VB_GENERATOR", "emit"), ("VB_SIMULATOR", "sim")] {
        packages.watch(name).expect("the crate has files");
        let hash = packages.hash(name).expect("the crate has files");
        println!("cargo::rustc-env={variable}={hash}");
    }
    watch_choice(&root);
}
