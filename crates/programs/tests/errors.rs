//! What goes wrong is an error, not a panic. Needs no LLVM: the shell stands in for its
//! programs. `scripts/e2e.sh ISA mc` tests the rest, with real compilers.
use std::{
    ffi::OsStr,
    fs,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
};

use programs::{ElfFile, Tools, c_files, compile_file, library, link, programs, stem};

fn tools(bin: &str) -> Tools {
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR")).join("errors");
    Tools::new(bin.into(), "none".to_owned(), directory).unwrap()
}

#[test]
fn failures_of_tools_are_errors() {
    let shell = |script| tools("/bin").try_run("sh", &["-c", script], &[]);
    let error = |script| shell(script).err().unwrap();
    assert!(error("echo reason >&2; kill -ABRT $$").contains("reason"));
    assert!(error(r"printf '\377'").contains("invalid utf-8"));
    let failed = shell("echo reason >&2; exit 1").unwrap();
    assert!(!failed.success && failed.errors == "reason\n");
    // Even a verifier that ends with a signal has only failed.
    let verifier = shell("echo '*** Bad machine code' >&2; kill -ABRT $$").unwrap();
    assert!(!verifier.success);
}

#[test]
fn missing_programs_and_files_are_errors() {
    let tools = tools("/nonexistent");
    let program = &programs().unwrap()[0];
    assert!(compile_file(&tools, "", program, &[]).is_err());
    assert!(link(&tools, "missing", &[], &[], &[]).is_err());
    let missing = Path::new("/nonexistent");
    assert!(c_files(missing).unwrap_err().starts_with("/nonexistent: "));
    let object = tools.write("text.o", "no object file").unwrap();
    for file in [missing, &object] {
        let error = ElfFile::read(file).err().unwrap();
        assert!(error.starts_with(&format!("{}: ", file.display())));
    }
    fs::remove_file(object).unwrap();
    let name = PathBuf::from(OsStr::from_bytes(b"/nonexistent/\xff"));
    let tools = Tools::new(PathBuf::new(), String::new(), name);
    assert!(tools.err().unwrap().contains("not UTF-8"));
}

#[test]
fn library_needs_every_file() {
    let llvm = Path::new("/llvm");
    let all = library(llvm, |file| Ok(file.to_owned())).unwrap();
    assert!(all.iter().any(|file| file.starts_with(llvm)));
    assert!(all.iter().any(|file| file.ends_with("tests/c/runtime.c")));
    let failed = library(llvm, |file| match stem(file) {
        "runtime" => Err("reason".to_owned()),
        _ => Ok(file.to_owned()),
    });
    assert_eq!(failed, Err("reason".to_owned()));
    // The runtime is no program.
    assert!(
        !programs()
            .unwrap()
            .iter()
            .any(|file| stem(file) == "runtime")
    );
}
