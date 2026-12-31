//! The git commit of the source code. The build script asks for it, so that the program knows
//! what it was built from, also after somebody commits, or copies the program elsewhere.
use std::{
    path::{Path, PathBuf},
    process::Command,
};

/// Everything in the repository that can get into the program. An agent gets `docs/rules.md`.
const SOURCES: [&str; 8] = [
    ".cargo",
    "Cargo.lock",
    "Cargo.toml",
    "crates",
    "docs/rules.md",
    "llvm",
    "prompts",
    "tests",
];

/// The hash of the commit, and whether a source file is changed, new or missing. `None` if
/// `root` is not the main folder of a git checkout, or if git does not work: then nobody
/// knows it. A checkout around it does not count, because it can be another project.
pub fn commit(root: &Path) -> Option<(String, bool)> {
    let checkout = git(root, &["rev-parse", "--show-toplevel"])?;
    if Path::new(checkout.trim_end()).canonicalize().ok()? != root.canonicalize().ok()? {
        return None;
    }
    let hash = git(root, &["rev-parse", "--verify", "HEAD"])?;
    let status = ["status", "--porcelain", "--untracked-files=all", "--"];
    let changes = git(root, &[&status[..], &SOURCES].concat())?;
    Some((hash.trim_end().into(), !changes.is_empty()))
}

/// The files and folders that can change the answer. Only those that exist: Cargo would run
/// the build script every time for a missing one.
pub fn watched(root: &Path) -> Vec<PathBuf> {
    let mut paths: Vec<_> = SOURCES.map(|path| root.join(path)).into();
    // The second one gets a line for every commit. A worktree has its own ones.
    for file in ["HEAD", "logs/HEAD"] {
        let path = git(root, &["rev-parse", "--git-path", file]);
        paths.extend(path.map(|path| root.join(path.trim_end())));
    }
    paths.retain(|path| path.exists());
    paths
}

/// What git prints, if it succeeds. It writes nothing, not even its index.
fn git(root: &Path, arguments: &[&str]) -> Option<String> {
    let mut command = Command::new("git");
    command.arg("--no-optional-locks").args(arguments);
    // A hook of git sets them for its own repository.
    for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"] {
        command.env_remove(name);
    }
    let output = command.current_dir(root).output().ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    output.status.success().then_some(text)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn a_commit_is_known_only_in_its_own_checkout() {
        // Inside of our own checkout, whose commit is not the answer.
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/tests/commit");
        let root = Path::new(root);
        let _ = fs::remove_dir_all(root);
        fs::create_dir_all(root.join("crates")).unwrap();
        fs::write(root.join("crates/a"), "1").unwrap();
        assert_eq!(commit(root), None);
        assert_eq!(commit(Path::new("/")), None);
        assert_eq!(commit(&root.join("missing")), None);

        let git = |arguments: &str| {
            let user = ["-c", "user.name=a", "-c", "user.email=a@example.com"];
            let user = [&user[..], &["-c", "commit.gpgsign=false"]].concat();
            let arguments: Vec<_> = user.into_iter().chain(arguments.split(' ')).collect();
            git(root, &arguments).unwrap_or_else(|| panic!("{arguments:?}"))
        };
        git("init -q");
        // There is no commit yet.
        assert_eq!(commit(root), None);
        git("add crates");
        git("commit -q -m first");
        let (first, is_changed) = commit(root).unwrap();
        assert!(first.len() >= 40 && !is_changed);
        assert!(watched(root).iter().any(|path| path.ends_with("logs/HEAD")));

        // Only source files count.
        fs::write(root.join("notes"), "").unwrap();
        assert_eq!(commit(root), Some((first.clone(), false)));
        let file = |name: &str| root.join("crates").join(name);
        fs::write(file("new"), "").unwrap();
        assert_eq!(commit(root), Some((first.clone(), true)));
        fs::remove_file(file("new")).unwrap();
        fs::write(file("a"), "2").unwrap();
        assert_eq!(commit(root), Some((first.clone(), true)));
        fs::remove_file(file("a")).unwrap();
        assert_eq!(commit(root), Some((first.clone(), true)));
        fs::write(file("a"), "2").unwrap();
        git("commit -q -a -m second");
        let (second, is_changed) = commit(root).unwrap();
        assert!(second != first && !is_changed);
        // A folder of the checkout is not its main folder.
        assert_eq!(commit(&root.join("crates")), None);
        fs::remove_dir_all(root).unwrap();
    }
}
