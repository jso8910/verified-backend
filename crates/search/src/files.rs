//! The files that can change the result of the search. The build script makes a hash of
//! them, and also contains this file.

/// The files and folders, from the root of the repository.
pub const FILES: [&str; 17] = [
    "Cargo.lock",
    // It has the features of the libraries, which `Cargo.lock` does not have.
    "Cargo.toml",
    // They decide which specification and ABI the name of an ISA means.
    "crates/cli/Cargo.toml",
    "crates/cli/src/lib.rs",
    "crates/model/Cargo.toml",
    "crates/model/src",
    "crates/prover/Cargo.toml",
    "crates/prover/src",
    "crates/rules/Cargo.toml",
    "crates/rules/src",
    "crates/search/Cargo.toml",
    "crates/search/build.rs",
    "crates/search/src",
    "crates/source-hash/Cargo.toml",
    "crates/source-hash/src",
    "crates/toy-isas/Cargo.toml",
    "crates/toy-isas/src",
];

#[cfg(test)]
mod tests {
    use std::{collections::BTreeSet, fs, path::Path};

    use super::FILES;

    /// The names in the sections of a `Cargo.toml` for which `is_wanted` holds.
    fn names(manifest: &str, is_wanted: impl Fn(&str) -> bool) -> Vec<&str> {
        let sections = manifest.split("\n[");
        let wanted = sections.filter(|section| is_wanted(section.split(']').next().unwrap()));
        let lines = wanted.flat_map(|section| section.lines().skip(1));
        let names = lines.filter_map(|line| line.split(['.', ' ', '=']).next());
        names.filter(|name| !name.is_empty()).collect()
    }

    /// Every file of the crates here that `search` is built from, and of the toy ISAs.
    #[test]
    fn nothing_is_left_out() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let read = |path: &str| fs::read_to_string(root.join(path)).unwrap();
        let workspace = read("Cargo.toml");
        let is_local = |name: &str| {
            let line = format!("\n{name} = {{ path = \"crates/{name}\"");
            workspace.contains(&line)
        };
        // Nothing needs the toy ISAs to be built. `targets()` in `cli` has them.
        let mut crates = vec!["search".to_owned(), "toy-isas".to_owned()];
        let mut next = 0;
        let mut expected = BTreeSet::from(
            [
                "Cargo.lock",
                "Cargo.toml",
                "crates/cli/Cargo.toml",
                "crates/cli/src/lib.rs",
            ]
            .map(str::to_owned),
        );
        while let Some(name) = crates.get(next).cloned() {
            next += 1;
            let manifest = read(&format!("crates/{name}/Cargo.toml"));
            // Each dependency must be a line that `names` finds.
            assert!(!manifest.contains("dependencies."), "{name}");
            // Also those for the build script or for one platform.
            let is_built = |section: &str| {
                section.ends_with("dependencies") && !section.ends_with("dev-dependencies")
            };
            for needed in names(&manifest, is_built) {
                if is_local(needed) && !crates.iter().any(|known| known == needed) {
                    crates.push(needed.to_owned());
                }
            }
            for file in fs::read_dir(root.join("crates").join(&name)).unwrap() {
                let file = file.unwrap().file_name().into_string().unwrap();
                // Tests change no result.
                if file != "tests" {
                    expected.insert(format!("crates/{name}/{file}"));
                }
            }
        }
        assert!(crates.contains(&"source-hash".to_owned()), "{crates:?}");
        let files: BTreeSet<_> = FILES.map(str::to_owned).into();
        assert_eq!(files, expected);
    }
}
