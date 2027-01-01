//! Reads the secret file once, and writes only the visible names.
//!
//! No error may have a name, a number of groups, or anything else from the secret file. So all
//! errors after it is open are fixed texts that only say which check failed.
use std::{
    fs::{self, File, Permissions},
    io::Write,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use cli::{
    benchmark,
    secret::{ensure_locked, open_and_lock, pairs_of, read_halves},
};

pub const NAME: &str = "visible-half.txt";

const HEADER: &str = "\
# The visible half of the benchmark: one group of tests/benchmark.txt in each line, sorted.
# The example `visible-half` wrote this file. Nobody changes it. docs/testing.md explains it.
";

pub struct Files {
    pub secret: PathBuf,
    /// The public hash of the secret file.
    pub hash: PathBuf,
    /// What this writes.
    pub visible: PathBuf,
}

impl Files {
    pub fn in_test_folder(folder: &Path) -> Self {
        Self {
            secret: folder.join("secret/half.txt"),
            hash: folder.join("half.sha256"),
            visible: folder.join(NAME),
        }
    }
}

/// Writes the visible names, and prints one line. `list` has all groups.
pub fn run(list: &str, files: &Files) -> Result<()> {
    let Files {
        secret,
        hash,
        visible,
    } = files;
    // All that can fail without the secret file comes first.
    let new = visible.with_extension("new");
    for path in [visible, &new] {
        // Also true for a link that leads nowhere.
        let exists = path.symlink_metadata().is_ok();
        ensure!(!exists, "{} exists already", path.display());
    }
    let expected = fs::read_to_string(hash).with_context(|| hash.display().to_string())?;
    let pairs = pairs_of(list)?;

    let [_, mut names] = read_halves(open_once(secret)?, secret, &expected, &pairs)?;
    // The secret file has them in the order of the pairs.
    names.sort();
    let names = format!("{HEADER}{}\n", names.join("\n"));
    // Its error has numbers, so it is not shown.
    let is_readable = benchmark::visible(list, &names).is_ok();
    ensure!(
        is_readable,
        "the tool could not read the list of visible names"
    );

    write_new(visible, &new, &names)?;
    println!(
        "{} is written. Commit it with: git add tests/{NAME} && \
         git commit -m \"Add the visible half of the benchmark\" && git push",
        visible.display()
    );
    Ok(())
}

/// Opens a file that has no permissions. Only its owner can read it for a moment.
pub fn open_once(path: &Path) -> Result<File> {
    ensure_locked(path)?;
    // Nothing between these two lines may return or panic.
    let unlocked = fs::set_permissions(path, Permissions::from_mode(0o400));
    let file = open_and_lock(path);
    unlocked.with_context(|| path.display().to_string())?;
    file
}

/// Writes a file completely or not at all, and never replaces one. `new` is the file until it is
/// complete.
fn write_new(path: &Path, new: &Path, text: &str) -> Result<()> {
    let mut file = File::create_new(new).with_context(|| new.display().to_string())?;
    let written = file
        .write_all(text.as_bytes())
        .and_then(|()| file.sync_all())
        // Unlike `rename`, this fails if the file exists.
        .and_then(|()| fs::hard_link(new, path));
    let removed = fs::remove_file(new);
    written.with_context(|| path.display().to_string())?;
    removed.with_context(|| new.display().to_string())
}
