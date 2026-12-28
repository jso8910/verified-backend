//! Writes the LLVM target for a [`TargetModel`], as `llvm/README.md` describes.
//!
//! Most of a target is fixed C++ in `templates`, which reads generated tables.
//! So the C++ can be reviewed once, and what changes with the ISA is data.
mod forms;
pub mod names;
pub mod operands;
mod template;

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

use model::TargetModel;

/// File contents by path, relative to the target's directory.
pub type Files = BTreeMap<String, String>;

/// Every file of the target.
pub fn emit(model: &TargetModel) -> Result<Files, String> {
    names::check(model)?;
    forms::emit(model)
}

/// Makes `directory` contain exactly `files`. Unchanged files keep their time,
/// so that a build compiles only what changed.
pub fn write(directory: &Path, files: &Files) -> io::Result<()> {
    fs::create_dir_all(directory)?;
    for path in existing_files(directory)? {
        let relative = path.strip_prefix(directory).expect("inside the directory");
        if !relative.to_str().is_some_and(|p| files.contains_key(p)) {
            fs::remove_file(path)?;
        }
    }
    for (path, contents) in files {
        let path = directory.join(path);
        if fs::read(&path).is_ok_and(|old| old == contents.as_bytes()) {
            continue;
        }
        fs::create_dir_all(path.parent().expect("has a file name"))?;
        fs::write(path, contents)?;
    }
    Ok(())
}

fn existing_files(directory: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = vec![];
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        match entry.file_type()?.is_dir() {
            true => files.extend(existing_files(&entry.path())?),
            false => files.push(entry.path()),
        }
    }
    Ok(files)
}
