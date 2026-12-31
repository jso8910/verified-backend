//! Replaces files with results. This is for every crate that stores some. It is in this small
//! crate because a change of anything that the crate `proofs` uses makes all stored proofs
//! invalid.
use std::{
    fs::{self, File},
    io::{self, Write},
    path::Path,
    process,
    sync::atomic::{AtomicUsize, Ordering},
};

/// Replaces a file, or makes it. If the program or the computer stops meanwhile, the whole
/// old file or the whole new one is there, and the same for everybody who reads it.
pub fn replace(path: &Path, text: &str) -> io::Result<()> {
    // Two threads can write the same file.
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let new = path.with_added_extension(format!("{}-{number}.new", process::id()));
    let written = File::create(&new).and_then(|mut file| {
        file.write_all(text.as_bytes())?;
        // Otherwise, the name could be on the disk before the content.
        file.sync_all()?;
        fs::rename(&new, path)?;
        File::open(folder_of(path))?.sync_all()
    });
    if written.is_err() {
        // The first error says more than one about this file.
        let _ = fs::remove_file(&new);
    }
    written
}

/// The folder of a file.
pub fn folder_of(file: &Path) -> &Path {
    let folder = file.parent().filter(|path| !path.as_os_str().is_empty());
    folder.unwrap_or(Path::new("."))
}
