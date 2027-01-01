//! The secret file with both halves of the benchmark: where it is, how it is opened, and what is
//! checked before anything uses it.
//!
//! No error may have a name, a number of groups, or anything else from this file. So all errors
//! after it is open are fixed texts that only say which check failed.
use std::{
    fs::{self, File, Permissions},
    io::Read,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, anyhow, ensure};
use sha2::{Digest, Sha256};

use crate::benchmark::{self, Pair};

/// What stands before the names of each half, one in each line.
pub const HIDDEN: &str = "Hidden:\n";
pub const VISIBLE: &str = "\n\nVisible:\n";

/// Only its hash is public.
pub const HASH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tests/hidden-half.sha256"
);

/// The secret file. Nobody reads it, except the example `visible-half`, once, and
/// `vb hidden-half` when the designer wants it.
pub fn secret_path() -> Result<PathBuf> {
    let home = std::env::home_dir().context("no home directory")?;
    Ok(home.join(".local/share/verified-backend-hidden-half/hidden-half.txt"))
}

/// The public file about a secret file with this text, in the format of `sha256sum --check`.
pub fn hash_line(text: &str, secret: &Path) -> Result<String> {
    let name = secret.file_name().context("no name")?.display();
    Ok(format!("{}  {name}\n", sha256(text)))
}

pub fn sha256(text: &str) -> String {
    hexadecimal(&Sha256::digest(text))
}

pub fn hexadecimal(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The pairs of a list, one of which is hidden.
pub fn pairs_of(list: &str) -> Result<Vec<Pair<'_>>> {
    let groups = benchmark::read(list).map_err(|error| anyhow!(error))?;
    benchmark::pairs(&groups).map_err(|error| anyhow!(error))
}

/// The permissions of the secret file. Fails if it is no file, also if it is a link to one.
pub fn permissions(path: &Path) -> Result<u32> {
    let found = path.symlink_metadata();
    let found = found.with_context(|| path.display().to_string())?;
    ensure!(found.is_file(), "{} is not a file", path.display());
    Ok(found.permissions().mode() & 0o7777)
}

/// Fails if anybody could read the secret file now.
pub fn ensure_locked(path: &Path) -> Result<()> {
    ensure!(
        permissions(path)? == 0,
        "{} has permissions, but should have none. Somebody may have opened it, or this command \
         was stopped. Do not read it. Find out why, before `chmod 000` takes them away",
        path.display()
    );
    Ok(())
}

/// Opens the secret file, which somebody has unlocked. It has no permissions again before
/// anybody reads from the result, so neither an error nor a stop later on can leave it open for
/// others.
pub fn open_and_lock(path: &Path) -> Result<File> {
    // Nothing between these two lines may return or panic.
    let file = File::open(path);
    let locked = fs::set_permissions(path, Permissions::from_mode(0o000));
    locked.with_context(|| {
        format!(
            "the permissions could not be taken away. Run `chmod 000 {}`",
            path.display()
        )
    })?;
    file.with_context(|| path.display().to_string())
}

/// The names of the hidden groups and of the visible ones. `path` is that of the open file,
/// `hash` is the text of the public file about it, and `pairs` are those of the list.
pub fn read_halves(
    mut file: File,
    path: &Path,
    hash: &str,
    pairs: &[Pair],
) -> Result<[Vec<String>; 2]> {
    let mut text = String::new();
    let read = file.read_to_string(&mut text);
    ensure!(read.is_ok(), "the secret file cannot be read as text");
    let is_right = hash_line(&text, path)? == hash;
    ensure!(is_right, "the secret file does not have the public hash");
    let halves = halves(&text).context("the secret file does not have the format of the draw")?;
    ensure!(
        have_one_of_each_pair(&halves, pairs),
        "the two halves do not have exactly one group of each pair of the list"
    );
    Ok(halves.map(|names| names.into_iter().map(str::to_owned).collect()))
}

/// The hidden groups and the visible ones in the text that the example `hidden-half` wrote.
fn halves(text: &str) -> Option<[Vec<&str>; 2]> {
    let (_, names) = text.split_once(&format!("\n\n{HIDDEN}"))?;
    let (hidden, visible) = names.split_once(VISIBLE)?;
    Some([hidden, visible].map(|names| names.lines().collect()))
}

/// Whether each half has one group of each pair, and nothing else.
fn have_one_of_each_pair([hidden, visible]: &[Vec<&str>; 2], pairs: &[Pair]) -> bool {
    // No group is in two pairs. So with these lengths, there is no room for others.
    let lengths = [hidden.len(), visible.len()];
    let is_split = |a, b| hidden.contains(a) && visible.contains(b);
    let mut pairs_are_split = pairs.iter().map(|[a, b]| is_split(a, b) || is_split(b, a));
    lengths == [pairs.len(); 2] && pairs_are_split.all(|is_split| is_split)
}
