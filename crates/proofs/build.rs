//! Calculates the hashes of the source code that a stored proof depends on.
use std::path::Path;

use source_hash::packages::{Packages, watch_choice};

fn main() -> Result<(), String> {
    let packages = Packages::of_build_script()?;
    // This crate uses the prover. It counts too, because it decides what is stored
    // as proved.
    let prover = "proofs";
    packages.watch(prover)?;
    println!("cargo::rustc-env=VB_PROVER={}", packages.hash(prover)?);
    // For a test.
    let names = packages.names(prover)?.join(" ");
    println!("cargo::rustc-env=VB_PROVER_CRATES={names}");

    // The crates of ISAs, each with its hash. They have an ABI, and know nothing about
    // the tool.
    let mut isas = vec![];
    for name in packages.users("isa-abi") {
        if !packages.uses(name, "model")? {
            packages.watch(name)?;
            isas.push(format!("{name} {}", packages.hash(name)?));
        }
    }
    println!("cargo::rustc-env=VB_ISAS={}", isas.join(" "));

    let own = std::env::var("CARGO_MANIFEST_DIR").map_err(|error| error.to_string())?;
    let workspace = Path::new(&own).ancestors().nth(2);
    watch_choice(workspace.ok_or("this crate is not in crates/ of the workspace")?);
    Ok(())
}
