//! The choice of the hidden half. No error may say anything about the result.
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    os::unix::fs::OpenOptionsExt,
    path::Path,
};

use anyhow::{Context, Result, anyhow, ensure};
use cli::benchmark::read;
pub use cli::benchmark::{Pair, pairs};
use sha2::{Digest, Sha256};

const SEED_BYTES: usize = 32;
/// The seed, and then 128 bits that only make it impossible to guess what was hashed.
pub const RANDOM_BYTES: usize = SEED_BYTES + 16;

const WARNING: &str = "\
# WARNING: this is the hidden half of the benchmark. Agents and developers of
# verified-backend must not read it before the last run. If you see this by accident,
# stop here and report it. See \"Test programs\" in docs/decisions.md.
";

/// The hidden groups and the visible ones. Each pair has a bit of the seed.
pub fn split<'a>(pairs: &[Pair<'a>], seed: &[u8]) -> [Vec<&'a str>; 2] {
    let mut halves = [vec![], vec![]];
    for (number, pair) in pairs.iter().enumerate() {
        let bit = usize::from(seed[number / 8] >> (number % 8) & 1);
        halves[0].push(pair[bit]);
        halves[1].push(pair[1 - bit]);
    }
    halves
}

/// Writes the choice to the file `secret`, and only the hash of this file to `hash`.
/// Refuses if one of them exists, so that nobody can try until they like the result.
pub fn once(list: &str, secret: &Path, hash: &Path, random: &[u8; RANDOM_BYTES]) -> Result<()> {
    let groups = read(list).map_err(|error| anyhow!(error))?;
    let pairs = pairs(&groups).map_err(|error| anyhow!(error))?;
    ensure!(pairs.len() <= SEED_BYTES * 8, "the seed is too short");
    for path in [secret, hash] {
        // Also true for a link that leads nowhere.
        let exists = path.symlink_metadata().is_ok();
        ensure!(!exists, "already chosen: {} exists", path.display());
    }
    let folder = secret.parent().context("no folder for the secret file")?;
    fs::create_dir_all(folder)?;
    let mut hash_file = File::create_new(hash)?;
    let mut secret_file = create_locked(secret)?;

    let (seed, unguessable) = random.split_at(SEED_BYTES);
    let [hidden, visible] = split(&pairs, seed).map(|names| names.join("\n"));
    let text = format!(
        "{WARNING}\nSHA-256 of tests/benchmark.txt: {}\nSeed: {}\nAgainst guessing: {}\n\n\
         Hidden:\n{hidden}\n\nVisible:\n{visible}\n",
        sha256(list),
        hexadecimal(seed),
        hexadecimal(unguessable),
    );
    secret_file.write_all(text.as_bytes())?;
    secret_file.sync_all()?;
    // The format of `sha256sum --check`.
    let name = secret.file_name().context("no name")?.display();
    writeln!(hash_file, "{}  {name}", sha256(&text))?;
    hash_file.sync_all()?;
    // The names of new files are in their folders.
    for path in [secret, hash] {
        File::open(path.parent().context("no folder")?)?.sync_all()?;
    }
    Ok(())
}

/// A new file that nobody can open without `chmod`, so also not by accident. It has no
/// permissions from the first moment, because the script can be stopped while it writes.
/// Only the file that this returns can be written.
pub fn create_locked(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true).mode(0).open(path)
}

pub fn sha256(text: &str) -> String {
    hexadecimal(&Sha256::digest(text))
}

fn hexadecimal(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
