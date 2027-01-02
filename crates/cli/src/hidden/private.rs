//! A folder in memory that only this program and its children see. It is never in swap, and it
//! is gone with the last of these processes, also after SIGKILL or a power cut.
use std::{env, fs, os::unix::process::CommandExt, path::Path, process::Command};

use anyhow::{Context, Result, anyhow, ensure};

/// Set for the program that [`enter`] starts.
const ENTERED: &str = "VB_HAS_PRIVATE_FOLDER";

/// Mounts the folder `$1`, drops all rights that this needed, and becomes the program after it.
/// In this namespace, the user has the number 0. Without the last options, every program could
/// read files without permissions.
const SCRIPT: &str = "\
    mount -t ramfs -o mode=700 none \"$1\"
    shift
    exec setpriv --inh-caps=-all --bounding-set=-all \"$@\"";

/// Goes on if `folder` is such a folder. Otherwise, this process starts the same program from the
/// beginning, with the same arguments, in a namespace of its own that has the folder. It needs no
/// root, but `unshare`, `mount` and `setpriv` of util-linux.
pub fn enter(folder: &Path) -> Result<()> {
    fs::create_dir_all(folder)?;
    let folder = folder.canonicalize()?;
    let mounts = fs::read_to_string("/proc/self/mounts")?;
    // A path with a space is written in another way there, so it is never found.
    let is_mounted = mounts.lines().any(|line| {
        let mut words = line.split(' ').skip(1);
        words.next() == folder.to_str() && words.next() == Some("ramfs")
    });
    if is_mounted {
        return Ok(());
    }
    ensure!(
        env::var_os(ENTERED).is_none(),
        "{} could not become a folder in memory",
        folder.display()
    );
    let mut command = Command::new("unshare");
    command
        .args(["--user", "--map-root-user", "--mount"])
        .args(["sh", "-euc", SCRIPT, "sh"])
        .arg(&folder)
        .arg(env::current_exe()?)
        .args(env::args_os().skip(1))
        .env(ENTERED, "1")
        // Clang puts object files there if it also links.
        .env("TMPDIR", &folder);
    // The process stays the same one, so whoever stops it stops this program.
    Err(anyhow!(command.exec())).context("unshare")
}
