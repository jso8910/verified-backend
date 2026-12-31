//! What holds for the files about an unseen ISA, wherever a program writes them: they are in a
//! folder that searches leave out, and each text file starts with a warning. The crate `cli`
//! knows which ISAs these are, and has the rest of the protection.
use std::{ffi::OsStr, fs, path::Path};

use crate::at;

/// Searches leave out every folder with this name.
pub const FOLDER: &str = "unseen-isa";
/// The file with the warning at the top of a folder with generated files.
pub const TOP_FILE: &str = "README.md";
/// Every warning has these words, whatever the name.
pub const MARK: &str = "is our unseen test ISA";

/// How a comment starts in this kind of file. LLVM's assembler accepts `#` at the start of a
/// line for every target.
pub fn comment(path: &Path) -> Result<&'static str, String> {
    match path.extension().and_then(OsStr::to_str) {
        Some("c" | "cpp" | "h" | "inc" | "def" | "td") => Ok("//"),
        Some(
            "txt" | "cmake" | "mir" | "yaml" | "s" | "log" | "problems" | "quality" | "skipped",
        ) => Ok("#"),
        Some("ll") => Ok(";"),
        _ => Err(at(path, "no warning is possible in this kind of file")),
    }
}

/// Writes a text file. In a folder for an unseen ISA, it starts with the warning
/// from the file at the top of that folder.
pub fn write(path: &Path, text: &str) -> Result<(), String> {
    let text = with_warning(path, text.into())?;
    fs::write(path, text).map_err(|error| at(path, error))
}

/// What [`write`] writes into this file.
pub fn with_warning(path: &Path, text: String) -> Result<String, String> {
    let Some(top) = top(path) else {
        return Ok(text);
    };
    let line = format!("{} {}\n", comment(path)?, warning(top)?);
    // So that messages of the compiler have the same line numbers as without the warning.
    let number = if is_c(path) { "#line 1\n" } else { "" };
    Ok(line + number + &*text)
}

/// Makes a folder of builds that searches leave out, with the warning of the protected
/// folder that `path` is in. `scripts/e2e.sh` does the same.
pub fn protect(folder: &Path, path: &Path) -> Result<(), String> {
    let top = top(path).ok_or("this is no folder for an unseen ISA")?;
    let warning = warning(top)?;
    fs::create_dir_all(folder).map_err(|error| at(folder, error))?;
    let files = [
        (TOP_FILE, format!("> {warning}\n")),
        (".ignore", format!("# {warning}\n*\n")),
    ];
    for (name, text) in files {
        let file = folder.join(name);
        fs::write(&file, text).map_err(|error| at(&file, error))?;
    }
    Ok(())
}

/// The outermost protected folder that the path is in.
fn top(path: &Path) -> Option<&Path> {
    let folders = path.ancestors().filter(|folder| folder.ends_with(FOLDER));
    folders.last()
}

/// The warning at the top of a protected folder.
fn warning(top: &Path) -> Result<String, String> {
    let top_file = top.join(TOP_FILE);
    let warning = fs::read_to_string(&top_file).map_err(|error| at(&top_file, error))?;
    let warning = warning
        .lines()
        .next()
        .and_then(|line| line.strip_prefix("> "));
    let warning = warning.filter(|line| line.contains(MARK));
    let warning = warning.ok_or("the folder has no warning")?;
    Ok(warning.into())
}

/// By how much `write` makes the line numbers in messages about a file larger.
pub fn added_lines(path: &Path) -> usize {
    usize::from(is_in_protected_folder(path) && !is_c(path))
}

fn is_c(path: &Path) -> bool {
    path.extension().is_some_and(|extension| extension == "c")
}

/// Whether the path has a folder that searches leave out.
pub fn is_in_protected_folder(path: &Path) -> bool {
    path.components().any(|part| part.as_os_str() == FOLDER)
}
