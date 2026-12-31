//! Calculates the hash of the simulator's source code, which stored measurements depend on.
use std::path::Path;

use source_hash::packages::{Packages, watch_choice};

fn main() -> Result<(), String> {
    let packages = Packages::of_build_script()?;
    let simulator = "sim";
    packages.watch(simulator)?;
    println!(
        "cargo::rustc-env=VB_SIMULATOR={}",
        packages.hash(simulator)?
    );
    // For a test.
    let names = packages.names(simulator)?.join(" ");
    println!("cargo::rustc-env=VB_SIMULATOR_CRATES={names}");

    let own = std::env::var("CARGO_MANIFEST_DIR").map_err(|error| error.to_string())?;
    let workspace = Path::new(&own).ancestors().nth(2);
    watch_choice(workspace.ok_or("this crate is not in crates/ of the workspace")?);
    Ok(())
}
