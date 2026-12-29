//! Tests how `vb generate` treats rule files.
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

const RULES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/unproved-rules");

/// Runs `vb generate` for toymin, and gives the target's directory or the error.
fn generate(name: &str, options: &[&str]) -> Result<PathBuf, String> {
    let (directory, messages) = run(name, options);
    directory.ok_or(messages)
}

/// The target's directory if there is no error, and all messages.
fn run(name: &str, options: &[&str]) -> (Option<PathBuf>, String) {
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let mut command = Command::new(env!("CARGO_BIN_EXE_vb"));
    command.arg("generate").arg(&directory).args(options);
    let output = command.arg("toymin").output().unwrap();
    let is_done = output.status.success();
    let messages = String::from_utf8(output.stderr).unwrap();
    (is_done.then(|| directory.join("VBToymin")), messages)
}

#[test]
fn refuses_unproved_rules() {
    let error = generate("unproved", &["--rules", RULES]).unwrap_err();
    assert!(error.contains("--allow-unproved"), "{error}");
}

#[test]
fn refuses_incomplete_rules() {
    let rules = fs::read_to_string(Path::new(RULES).join("toymin.rules")).unwrap();
    // One for programs, and one for stack frames.
    let removed = ["select sub", "select load32_offset"];
    let is_removed = |rule: &&str| removed.contains(&rule.lines().next().unwrap_or_default());
    assert_eq!(rules.split("\n\n").filter(is_removed).count(), 2);
    let rest: Vec<_> = rules.split("\n\n").filter(|r| !is_removed(r)).collect();
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR")).join("incomplete-rules");
    fs::create_dir_all(&directory).unwrap();
    fs::write(directory.join("toymin.rules"), rest.join("\n\n")).unwrap();

    let options = ["--rules", directory.to_str().unwrap(), "--allow-unproved"];
    let error = generate("incomplete", &options).unwrap_err();
    for name in ["`sub`", "loading a register near `r14`"] {
        let line = format!("no rule covers {name}");
        assert!(error.contains(&line), "{error}");
    }
    assert!(!error.contains("no rule covers `add`"), "{error}");
}

#[test]
fn shows_what_is_only_optional() {
    let options = ["--rules", RULES, "--allow-unproved"];
    let (directory, messages) = run("optional", &options);
    assert!(directory.is_some(), "{messages}");
    let mut lines = messages.lines();
    let open = lines.next().unwrap();
    assert!(
        open.contains("which is allowed") && open.contains("`mul`") && !open.contains("`ne`"),
        "{open}"
    );
    assert!(lines.any(|line| line.contains("the rule `load32`: it is never used")));

    let has_optional = |directory: PathBuf| {
        let table = fs::read_to_string(directory.join("Rules.inc")).unwrap();
        assert!(table.contains(r#"{"sub", "#));
        table.contains(r#"{"eq_zero", "#)
    };
    assert!(has_optional(directory.unwrap()));
    let options = [&options[..], &["--only-required"]].concat();
    assert!(!has_optional(generate("only-required", &options).unwrap()));
}

#[test]
fn generates_with_and_without_rules() {
    let with = generate("with-rules", &["--rules", RULES, "--allow-unproved"]).unwrap();
    let without = generate("without-rules", &[]).unwrap();
    let table = |target: PathBuf| fs::read_to_string(target.join("Rules.inc")).unwrap();
    let with = table(with);
    assert!(with.contains(r#"{"add_constant", "#));
    assert!(with.starts_with("// UNPROVED"), "{}", &with[..80]);
    assert!(table(without).contains("ArrayRef<Rule> Rules = {};"));
}
