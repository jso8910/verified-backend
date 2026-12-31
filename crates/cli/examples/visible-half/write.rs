//! Reads the secret file once, and writes only the visible names.
//!
//! No error may have a name, a number of groups, or anything else from the secret file. So all
//! errors after it is open are fixed texts that only say which check failed.
use std::{
    fs::{self, File, Permissions},
    io::{Read, Write},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, anyhow, ensure};
use cli::benchmark::{self, Pair};

use super::choose::{halves, hash_line};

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
    let groups = benchmark::read(list).map_err(|error| anyhow!(error))?;
    let pairs = benchmark::pairs(&groups).map_err(|error| anyhow!(error))?;

    let mut text = String::new();
    let read = open_once(secret)?.read_to_string(&mut text);
    ensure!(read.is_ok(), "the secret file cannot be read as text");
    let is_right = hash_line(&text, secret)? == expected;
    ensure!(is_right, "the secret file does not have the public hash");
    let halves = halves(&text).context("the secret file does not have the format of the draw")?;
    ensure!(
        have_one_of_each_pair(&halves, &pairs),
        "the two halves do not have exactly one group of each pair of the list"
    );
    let [_, mut names] = halves;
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

/// Opens a file that has no permissions. It has none again before anybody reads from the result,
/// so neither an error nor a stop later on can leave it open for others.
pub fn open_once(path: &Path) -> Result<File> {
    let explain = || path.display().to_string();
    let found = path.symlink_metadata().with_context(explain)?;
    ensure!(found.is_file(), "{} is not a file", path.display());
    ensure!(
        found.permissions().mode() & 0o7777 == 0,
        "{} has permissions, but should have none. Somebody may have opened it, or this command \
         was stopped. Do not read it. Find out why, before `chmod 000` takes them away",
        path.display()
    );
    // Nothing between these three lines may return or panic.
    let unlocked = fs::set_permissions(path, Permissions::from_mode(0o400));
    let file = File::open(path);
    let locked = fs::set_permissions(path, Permissions::from_mode(0o000));
    locked.with_context(|| {
        format!(
            "the permissions could not be taken away. Run `chmod 000 {}`",
            path.display()
        )
    })?;
    unlocked.with_context(explain)?;
    file.with_context(explain)
}

/// Whether each half has one group of each pair, and nothing else.
fn have_one_of_each_pair([hidden, visible]: &[Vec<&str>; 2], pairs: &[Pair]) -> bool {
    // No group is in two pairs. So with these lengths, there is no room for others.
    let lengths = [hidden.len(), visible.len()];
    let is_split = |a, b| hidden.contains(a) && visible.contains(b);
    let mut pairs_are_split = pairs.iter().map(|[a, b]| is_split(a, b) || is_split(b, a));
    lengths == [pairs.len(); 2] && pairs_are_split.all(|is_split| is_split)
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
