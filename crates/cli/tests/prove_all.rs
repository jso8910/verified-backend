//! Tests how `scripts/prove-all.sh` treats the ways in which `vb prove` can end. Both `vb` and
//! `cargo` are small scripts here.
use std::{
    env, fs,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Output},
};

fn write_program(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, format!("#!/usr/bin/env bash\n{text}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

/// Runs the script for two ISAs. `vb prove` proves everything for the first one, and does
/// this for the second one.
fn prove_all(second: &str) -> Output {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("prove-all");
    let _ = fs::remove_dir_all(&folder);
    let rules = folder.join("tests/hand-written-rules");
    fs::create_dir_all(&rules).unwrap();
    for isa in ["first", "second"] {
        fs::write(rules.join(isa).with_extension("rules"), "").unwrap();
    }
    let script = include_str!("../../../scripts/prove-all.sh");
    write_program(&folder.join("scripts/prove-all.sh"), script);
    let done = "2 proved, 0 wrong, 0 unknown, 0 unsupported, 0 errors, with a limit of 60s";
    let vb = format!("if [[ $2 == first ]]; then echo '{done}'; else {second}\nfi");
    write_program(&folder.join("target/debug/vb"), &vb);
    write_program(&folder.join("bin/cargo"), "echo \"cargo $1\"");
    let path = env::var("PATH").unwrap();
    let mut command = Command::new(folder.join("scripts/prove-all.sh"));
    command
        .arg("--again")
        // It has its turn already.
        .env("VB_HEAVY", "1")
        .env("CARGO_TARGET_DIR", folder.join("target"))
        .env("PATH", format!("{}:{path}", folder.join("bin").display()));
    command.output().unwrap()
}

#[test]
fn every_run_must_reach_its_end() {
    let summary = |answers: &str| format!("rules: {answers}, with a limit of 60s for the solver");
    let unknown = summary("1 proved, 0 wrong, 1 unknown, 0 unsupported, 0 errors");
    let contradiction = summary("1 proved, 1 wrong, 0 unknown, 0 unsupported, 0 errors")
        + ". The prover has a mistake, because two answers contradict each other: add.";
    let alarm = "echo '  this contradicts the stored answer: Proved'";
    let stopped = "`vb prove` stopped before it had stored all answers";
    for (second, reason) in [
        // The tests with `cargo` decide whether this rule may be unknown.
        (format!("echo '{unknown}' >&2; exit 1"), None),
        (
            format!("echo '{contradiction}' >&2; exit 1"),
            Some("Both answers are in"),
        ),
        // It stops because of one rule, is killed, or cannot write the file.
        ("echo 'add: cannot say' >&2; exit 1".into(), Some(stopped)),
        ("kill -9 $$".into(), Some(stopped)),
        ("exit 1".into(), Some(stopped)),
        (
            "echo '7 proved, but cannot write' >&2; exit 1".into(),
            Some(stopped),
        ),
        (format!("{alarm}; exit 1"), Some("Both answers are in")),
        (format!("{alarm}; exit 1"), Some(stopped)),
    ] {
        let output = prove_all(&second);
        let [text, error] = [output.stdout, output.stderr].map(|o| String::from_utf8(o).unwrap());
        assert_eq!(
            output.status.success(),
            reason.is_none(),
            "{second}: {error}"
        );
        assert!(
            error.contains(reason.unwrap_or_default()),
            "{second}: {error}"
        );
        // The tests at the end say nothing about a run that has stopped.
        let has_tests = text.contains("cargo test");
        assert_eq!(has_tests, reason.is_none(), "{second}: {text}");
    }
}
