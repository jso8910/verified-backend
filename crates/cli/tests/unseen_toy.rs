//! Tests a real compiler for an invented ISA that is marked as unseen: `toymin` with another
//! name, which only the feature `unseen-toy` adds. `tests/unseen.rs` tests the same script with
//! stubs, and more ways to fail.
//!
//!     cargo test -p cli --features unseen-toy --test unseen_toy -- --include-ignored
//!
//! No error here says what a compiler or a test printed. That is in
//! `target/unseen-isa/logs`, as for a real unseen ISA.
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    time::SystemTime,
};

use cli::unseen;

const DETAILS: &str = "--show-unseen-details";
/// The stage of `scripts/e2e.sh`. The rules are only those that the work list requires.
const STAGE: &str = "required";
/// Calls Cargo. After the targets are written, it changes a file there if a mistake says so.
/// For a mistake, only the named tests run.
const CARGO: &str = r#"#!/bin/sh
case "$*" in
*test-targets*)
    "$REAL_CARGO" "$@" || exit
    [ -z "$MISTAKE_FILE" ] || sed -i "$MISTAKE" "$MISTAKE_FILE"
    ;;
*--ignored*) exec "$REAL_CARGO" "$@" $ONLY_TESTS ;;
*) exec "$REAL_CARGO" "$@" ;;
esac
"#;

struct Mistake {
    step: &'static str,
    /// In the generated target, or the rule file if this is `None`.
    file: Option<&'static str>,
    /// A command for `sed`.
    change: &'static str,
    /// The tests that notice it, or none if they must not even start.
    tests: &'static str,
    /// What the log must have, so that the test knows that this step failed, and that there
    /// was something to hide.
    logged: &'static [&'static str],
}

const MISTAKES: [Mistake; 5] = [
    Mistake {
        step: "generating",
        file: None,
        change: "s/SUB rd=$dst ra=$a/SUB rd=$dst wrong=$a/",
        tests: "",
        logged: &["toysecret.rules", "SUB", "wrong"],
    },
    Mistake {
        step: "building",
        file: Some("Rules.cpp"),
        change: r#"s/^#include "Rules.h"$/&\nint Wrong = SUB_of_toysecret;/"#,
        tests: "",
        logged: &["Rules.cpp", "SUB_of_toysecret"],
    },
    Mistake {
        step: "assembling",
        file: Some("MCTargetDesc/Forms.inc"),
        change: r#"s/{"sub ", -1}/{"wrongsub ", -1}/"#,
        tests: "round_trips",
        logged: &["wrongsub"],
    },
    Mistake {
        step: "compiling",
        file: Some("InstructionSelector.cpp"),
        change: r#"s/^  if (MI.isCopy())$/  report_fatal_error("no SUB of toysecret");\n&/"#,
        tests: "c_programs",
        logged: &["no SUB of toysecret"],
    },
    // The compiler does what the rule says, so only running the code shows the mistake.
    Mistake {
        step: "simulating",
        file: None,
        change: "s/SUB rd=$dst ra=$a rb=$b/SUB rd=$dst ra=$b rb=$a/",
        tests: "c_programs",
        logged: &["C programs run in the simulator", " in the simulator: "],
    },
];

fn repository() -> PathBuf {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    path.canonicalize().unwrap()
}

/// Puts the old text back, also if the test fails.
struct Restore(PathBuf, String);

impl Drop for Restore {
    fn drop(&mut self) {
        fs::write(&self.0, &self.1).unwrap();
    }
}

/// `scripts/e2e.sh` with the feature and a folder of its own for the wrapper of Cargo and for
/// temporary files.
fn script(folder: &Path, mistake: Option<&Mistake>, options: &[&str]) -> Output {
    let isa = unseen::TARGETS[0].name;
    let programs = std::env::split_paths(&std::env::var_os("PATH").unwrap()).collect::<Vec<_>>();
    let path = [vec![folder.join("programs")], programs].concat();
    let mut command = Command::new("scripts/e2e.sh");
    command
        .args([isa, STAGE])
        .args(options)
        .current_dir(repository())
        .env("PATH", std::env::join_paths(path).unwrap())
        .env("TMPDIR", folder.join("tmp"))
        .env("REAL_CARGO", env!("CARGO"))
        .env("VB_FEATURES", "unseen-toy")
        .env("ONLY_TESTS", mistake.map_or("", |mistake| mistake.tests))
        .env("MISTAKE", mistake.map_or("", |mistake| mistake.change))
        .env_remove("MISTAKE_FILE")
        .stdin(Stdio::null());
    if let Some(file) = mistake.and_then(|mistake| mistake.file) {
        let targets = repository().join("target/unseen-isa/llvm-targets-required");
        command.env("MISTAKE_FILE", targets.join("VBToysecret").join(file));
    }
    command.output().unwrap()
}

/// Files outside of the folders for unseen ISAs that are new and have the name of the ISA in
/// their path or text. Without Cargo's own files: they contain the name because of the
/// feature.
fn escaped(folder: &Path, start: SystemTime, found: &mut usize) {
    for entry in fs::read_dir(folder).unwrap() {
        // Others may use the same folders at this moment.
        let Ok(entry) = entry else { continue };
        let (path, Ok(metadata)) = (entry.path(), entry.metadata()) else {
            continue;
        };
        let cargo = ["debug", "release", ".git"].map(|name| path.ends_with(name));
        if path.ends_with("unseen-isa") || cargo.contains(&true) {
            continue;
        }
        if metadata.is_dir() {
            escaped(&path, start, found);
        } else if metadata.is_file() && metadata.modified().unwrap() >= start {
            let text = [path.as_os_str().as_encoded_bytes(), b"\n"].concat();
            let text = [text, fs::read(&path).unwrap_or_default()].concat();
            let name = unseen::TARGETS[0].name.as_bytes();
            let is_there = |part: &[u8]| part.eq_ignore_ascii_case(name);
            *found += usize::from(text.windows(name.len()).any(is_there));
        }
    }
}

/// Whether the terminal shows only this status.
fn is_status(output: &Output, passed: bool) -> bool {
    let expected: &[u8] = if passed { b"passed\n" } else { b"not passed\n" };
    output.status.code() == Some(i32::from(!passed))
        && output.stdout == expected
        && output.stderr.is_empty()
}

fn check_status(output: &Output, passed: bool, check: &str) {
    assert!(is_status(output, passed), "{check}: not only the status");
}

#[test]
fn only_tests_may_read_the_rules() {
    let isa = unseen::TARGETS[0].name;
    let rules = repository().join("tests/unseen-isa");
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("toy/target/unseen-isa/out");
    let vb = |options: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_vb"));
        command.args(["generate", folder.to_str().unwrap()]);
        command.args(options).arg(isa).output().unwrap()
    };
    let allow = ["--allow-hand-written", "--allow-unproved"];
    let options = [&["--rules", rules.to_str().unwrap()], &allow[..]].concat();
    check_status(&vb(&options), false, "rules");
    assert!(!folder.exists(), "it wrote files");
    let output = vb(&[&options[..], &[DETAILS]].concat());
    let errors = String::from_utf8_lossy(&output.stderr);
    let refusal = "this command has no protected output workflow";
    assert!(!output.status.success() && errors.contains(refusal));
    assert!(!folder.exists(), "it wrote files");
    // It knows the ISA, so the feature is on.
    check_status(&vb(&[]), true, "without rules");
    fs::remove_dir_all(folder.ancestors().nth(3).unwrap()).unwrap();
}

#[test]
fn direct_tests_of_a_compiler_refuse_it() {
    let isa = unseen::TARGETS[0].name;
    // The script sets this in a process of its own.
    assert!(std::env::var_os("VB_UNSEEN_OUTPUT").is_none());
    let error = unseen::with_test_scope(isa, |_| Ok(())).unwrap_err();
    assert_eq!(format!("{error:?}"), "not passed");
    unseen::with_test_scope("toymin", |scope| {
        assert!(scope.is_public());
        Ok(())
    })
    .unwrap();
}

#[test]
#[ignore = "builds LLVM"]
fn end_to_end() {
    let start = SystemTime::now();
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("unseen-toy");
    let _ = fs::remove_dir_all(&folder);
    let (programs, temporary) = (folder.join("programs"), folder.join("tmp"));
    fs::create_dir_all(&programs).unwrap();
    fs::create_dir(&temporary).unwrap();
    let cargo = programs.join("cargo");
    fs::write(&cargo, CARGO).unwrap();
    fs::set_permissions(&cargo, fs::Permissions::from_mode(0o755)).unwrap();

    let logs = repository().join("target/unseen-isa/logs");
    let root = std::env::var_os("VB_ROOT").map(PathBuf::from);
    let root = root.unwrap_or_else(|| {
        let home = PathBuf::from(std::env::var_os("HOME").unwrap());
        home.join("Research/compiler/llvm-verified-backend")
    });
    // Keeps the log, and gives what it says.
    let check = |step: &str| {
        let log = logs.join(step).with_extension("log");
        fs::rename(logs.join(STAGE).with_extension("log"), &log).unwrap();
        let text = fs::read(&log).unwrap();
        let text = String::from_utf8_lossy(&text).into_owned();
        let warning = unseen::warning(unseen::TARGETS[0].warning_name);
        assert!(text.starts_with(&format!("> {warning}\n")), "{step}: log");
        let mut found = 0;
        for place in [repository().join("target"), root.join("build")] {
            escaped(&place, start, &mut found);
        }
        assert!(found == 0, "{step}: {found} files outside of the folder");
        let left = fs::read_dir(&temporary).unwrap().count();
        assert!(left == 0, "{step}: {left} temporary files");
        text
    };

    let output = script(&folder, None, &[]);
    let text = check("correct");
    check_status(&output, true, "correct");
    assert!(text.contains("test result: ok."), "the tests did not run");

    let rules = repository().join("tests/unseen-isa/toysecret.rules");
    // Building LLVM takes long, so one run tries all of them.
    let mut failed = vec![];
    for mistake in &MISTAKES {
        let step = mistake.step;
        let old = fs::read_to_string(&rules).unwrap();
        let _restore = Restore(rules.clone(), old);
        if mistake.file.is_none() {
            let mut sed = Command::new("sed");
            let status = sed.args(["-i", mistake.change]).arg(&rules).status();
            assert!(status.unwrap().success());
        }
        let output = script(&folder, Some(mistake), &[]);
        let text = check(step);
        if !is_status(&output, false) {
            failed.push(format!("{step}: something else than the status"));
        }
        if !mistake.logged.iter().all(|part| text.contains(part)) {
            failed.push(format!("{step}: the log does not have the mistake"));
        }
        // Otherwise an earlier step failed, or a later one.
        let tests_ran = text.contains("test result: FAILED. 0 passed; 1 failed");
        if tests_ran == mistake.tests.is_empty() {
            failed.push(format!("{step}: another step failed"));
        }
        // The option shows it, but only after the warning.
        if step == "generating" {
            let output = script(&folder, Some(mistake), &[DETAILS]);
            let warning = unseen::warning(unseen::TARGETS[0].warning_name);
            let errors = String::from_utf8_lossy(&output.stderr);
            assert!(!output.status.success() && output.stdout.starts_with(warning.as_bytes()));
            assert!(errors.starts_with(&warning), "no warning before details");
            let all = mistake.logged.iter().all(|part| errors.contains(part));
            assert!(all, "no details");
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
    fs::remove_dir_all(&folder).unwrap();
}
