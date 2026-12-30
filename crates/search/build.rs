//! Finds out the versions of the specification and of the tool, which a saved result
//! of the search depends on.
use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

use sha2::{Digest, Sha256};

/// The crates whose code can change what the search finds.
const CRATES: [&str; 5] = ["model", "prover", "rules", "search", "toy-isas"];

fn main() -> io::Result<()> {
    let crates = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("Cargo sets it"));
    let root = crates.join("../..");
    let lock = root.join("Cargo.lock");
    let mut files = vec![lock.clone()];
    for name in CRATES {
        collect(&root.join("crates").join(name).join("src"), &mut files)?;
    }
    files.sort();
    let mut hash = Sha256::new();
    for file in files {
        println!("cargo::rerun-if-changed={}", file.display());
        let name = file.strip_prefix(&root).expect("it is in the workspace");
        let content = fs::read(&file)?;
        // With the lengths, two different lists of files never look the same.
        for part in [name.as_os_str().as_encoded_bytes(), &content] {
            hash.update((part.len() as u64).to_le_bytes());
            hash.update(part);
        }
    }
    for name in CRATES {
        // For new files.
        println!(
            "cargo::rerun-if-changed={}",
            root.join("crates").join(name).join("src").display()
        );
    }
    let hash: String = hash
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    println!("cargo::rustc-env=VB_TOOL={hash}");
    println!(
        "cargo::rustc-env=VB_SPECIFICATION={}",
        specification(&fs::read_to_string(lock)?).unwrap_or_default()
    );
    Ok(())
}

fn collect(folder: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        match path.is_dir() {
            true => collect(&path, files)?,
            false => files.push(path),
        }
    }
    Ok(())
}

/// The revision of `isa-spec` in `Cargo.lock`. It has none if a folder replaces it.
fn specification(lock: &str) -> Option<&str> {
    let packages = lock.split("[[package]]");
    let package = packages
        .into_iter()
        .find(|package| package.contains("name = \"isa-spec\"\n"))?;
    let source = package
        .lines()
        .find_map(|line| line.strip_prefix("source = "))?;
    Some(source.trim_matches('"').rsplit_once('#')?.1)
}
