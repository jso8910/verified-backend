//! What goes wrong is an error, not a panic. Needs no LLVM: the shell stands in for its
//! programs. `scripts/e2e.sh ISA mc` tests the rest, with real compilers.
use std::{
    ffi::OsStr,
    fs,
    os::unix::{ffi::OsStrExt, fs::PermissionsExt},
    path::{Path, PathBuf},
};

use programs::{
    ElfFile, Output, Tools, c_files, compile_file, library, link, programs, set_machine_number,
    stem,
};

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

/// Otherwise nobody would read what the linker says about a program that works.
#[test]
fn a_warning_of_the_linker_is_an_error() {
    let stand_ins = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/stand-ins");
    let warned = link(&tools(stand_ins), "warned", &[], &[], &[]);
    assert_eq!(warned, Err("ld.lld: warning: reason\n".to_owned()));
}

/// `programs_have_limits` tests that such a limit ends a program.
#[test]
fn processor_time_is_limited() {
    let limit = |tools: &Tools| tools.try_run("sh", &["-c", "ulimit -t"], &[]).unwrap();
    let tools = tools("/bin");
    assert_eq!(limit(&tools.with_processor_time(7)).output, "7\n");
    assert_ne!(limit(&tools).output, "7\n");
}

#[test]
fn missing_programs_and_files_are_errors() {
    let tools = tools("/nonexistent");
    let program = &programs().unwrap()[0];
    assert!(compile_file(&tools, "", program, Output::Object, &[]).is_err());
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

/// The shell stands in for Clang, and writes its options to the file that it should make.
#[test]
fn objects_and_assembly_have_their_own_files() {
    let tools = tools("/nonexistent");
    let script = "#!/bin/sh\nall=$*\nwhile [ \"$1\" != -o ]; do shift; done\necho $all >\"$2\"\n";
    let clang = tools.write("stand-in", script).unwrap();
    fs::set_permissions(&clang, fs::Permissions::from_mode(0o700)).unwrap();
    let tools = tools.with_clang(&clang, "none", "outputs").unwrap();
    let program = &programs().unwrap()[0];
    for (output, extension, option) in [(Output::Object, "o", "-c"), (Output::Assembly, "s", "-S")]
    {
        let (file, _) = compile_file(&tools, "p-", program, output, &["-O2"]).unwrap();
        assert_eq!(
            file,
            tools.path(&format!("p-{}.{extension}", stem(program)))
        );
        let options = fs::read_to_string(file).unwrap();
        let options: Vec<_> = options.split_whitespace().collect();
        assert!(options.contains(&option) && options.contains(&"-O2"));
        assert_eq!(
            options.iter().filter(|o| ["-c", "-S"].contains(o)).count(),
            1
        );
    }
}

/// Bytes 18 and 19 are the machine number, and byte 5 says in which order.
#[test]
fn an_object_file_gets_another_machine_number() {
    let tools = tools("/nonexistent");
    let script = "#!/bin/sh\nwhile [ \"$1\" != -o ]; do shift; done\n\
        printf '\\177ELF\\1\\2--------------------' >\"$2\"\n";
    let clang = tools.write("stand-in-elf", script).unwrap();
    fs::set_permissions(&clang, fs::Permissions::from_mode(0o700)).unwrap();
    let tools = tools.with_clang(&clang, "none", "numbers").unwrap();
    let tools = tools.with_machine_number(0x1234);
    let program = &programs().unwrap()[0];
    let made = |output| {
        let (file, _) = compile_file(&tools, "n-", program, output, &[]).unwrap();
        (fs::read(&file).unwrap(), file)
    };
    let (mut elf, file) = made(Output::Object);
    assert_eq!(elf, *b"\x7fELF\x01\x02------------\x12\x34------");
    // Assembly has no such number.
    assert!(!made(Output::Assembly).0.contains(&0x12));

    elf[5] = 1;
    fs::write(&file, &elf).unwrap();
    set_machine_number(&file, 0x5678).unwrap();
    assert_eq!(fs::read(&file).unwrap()[18..20], [0x78, 0x56]);
    fs::write(&file, "short").unwrap();
    let error = set_machine_number(&file, 1).unwrap_err();
    assert!(error.ends_with("it is no ELF file"), "{error}");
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
