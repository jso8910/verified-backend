//! Tests how `vb generate` treats rule files.
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

const RULES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/unproved-rules");

/// Runs `vb generate` for toymin, and gives the target's directory or the error.
fn generate(name: &str, options: &[&str]) -> Result<PathBuf, String> {
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let mut command = Command::new(env!("CARGO_BIN_EXE_vb"));
    command.arg("generate").arg(&directory).args(options);
    let output = command.arg("toymin").output().unwrap();
    match output.status.success() {
        true => Ok(directory.join("VBToymin")),
        false => Err(String::from_utf8(output.stderr).unwrap()),
    }
}

#[test]
fn refuses_unproved_rules() {
    let error = generate("unproved", &["--rules", RULES]).unwrap_err();
    assert!(error.contains("--allow-unproved"), "{error}");
}

#[test]
fn refuses_incomplete_rules() {
    let rules = fs::read_to_string(Path::new(RULES).join("toymin.rules")).unwrap();
    let is_sub = |rule: &&str| rule.starts_with("select sub\n");
    assert_eq!(rules.split("\n\n").filter(is_sub).count(), 1);
    let rest: Vec<_> = rules.split("\n\n").filter(|rule| !is_sub(rule)).collect();
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR")).join("incomplete-rules");
    fs::create_dir_all(&directory).unwrap();
    fs::write(directory.join("toymin.rules"), rest.join("\n\n")).unwrap();

    let options = ["--rules", directory.to_str().unwrap(), "--allow-unproved"];
    let error = generate("incomplete", &options).unwrap_err();
    assert!(
        error.contains("no rule covers") && error.contains("sub"),
        "{error}"
    );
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
