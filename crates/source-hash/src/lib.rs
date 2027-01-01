//! Hashes for results that are only valid for what made them, such as source files.
//! Build scripts use most of it.
pub mod files;
pub mod packages;

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use sha2::{Digest, Sha256};

/// The SHA-256 of several parts, one after the other.
#[derive(Default)]
pub struct Hash(Sha256);

impl Hash {
    /// With the length, two different lists of parts never look the same.
    pub fn add(&mut self, part: &[u8]) {
        self.0.update((part.len() as u64).to_le_bytes());
        self.0.update(part);
    }

    /// 64 hexadecimal digits.
    pub fn text(self) -> String {
        let bytes = self.0.finalize();
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }
}

/// The files and folders to look at, with their paths from `root`. Tells Cargo to run
/// the build script again when one of them changes.
pub fn for_build_script(root: &Path, paths: &[PathBuf]) -> io::Result<String> {
    for path in paths {
        println!("cargo::rerun-if-changed={}", root.join(path).display());
    }
    hash(root, paths)
}

/// The SHA-256 of the names and contents of all files, also those in folders.
pub fn hash(root: &Path, paths: &[PathBuf]) -> io::Result<String> {
    let mut files = vec![];
    for path in paths {
        collect(root, path, &mut files)?;
    }
    files.sort();
    let mut hash = Hash::default();
    for file in files {
        hash.add(file.as_os_str().as_encoded_bytes());
        hash.add(&fs::read(root.join(&file))?);
    }
    Ok(hash.text())
}

fn collect(root: &Path, path: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    if !root.join(path).is_dir() {
        files.push(path.into());
        return Ok(());
    }
    for entry in fs::read_dir(root.join(path))? {
        collect(root, &path.join(entry?.file_name()), files)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_change_counts() {
        let root = std::env::temp_dir().join(format!("source-hash-{}", std::process::id()));
        let hash_of = |files: &[(&str, &str)]| {
            let _ = fs::remove_dir_all(&root);
            for (name, content) in files {
                let file = root.join(name);
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                fs::write(file, content).unwrap();
            }
            hash(&root, &["src".into(), "lock".into()]).unwrap()
        };
        let first = hash_of(&[("lock", "1"), ("src/a", "x"), ("src/b/c", "y")]);
        assert_eq!(first.len(), 64);
        for other in [
            &[("lock", "2"), ("src/a", "x"), ("src/b/c", "y")][..],
            &[("lock", "1"), ("src/a", "x"), ("src/b/c", "z")],
            &[("lock", "1"), ("src/a", "x"), ("src/b/d", "y")],
            &[
                ("lock", "1"),
                ("src/a", "x"),
                ("src/b/c", "y"),
                ("src/e", ""),
            ],
            // The same letters in another file.
            &[("lock", "1"), ("src/a", ""), ("src/b/c", "xy")],
        ] {
            assert_ne!(hash_of(other), first);
        }
        // A file that is not named does not count, nor does the order.
        let same = &[
            ("src/b/c", "y"),
            ("src/a", "x"),
            ("lock", "1"),
            ("other", ""),
        ];
        assert_eq!(hash_of(same), first);
        fs::remove_dir_all(&root).unwrap();
    }
}
