//! Tests how `vb generate` treats rule files.
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

const RULES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/unproved-rules");

/// Runs `vb` and gives its error, if there is one.
fn run(arguments: &[&str]) -> Result<(), String> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_vb"));
    let output = command.args(arguments).output().unwrap();
    match output.status.success() {
        true => Ok(()),
        false => Err(String::from_utf8(output.stderr).unwrap()),
    }
}

/// Runs `vb generate` for toymin, and gives the target's directory or the error.
fn generate(name: &str, options: &[&str]) -> Result<PathBuf, String> {
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    run(&[
        &["generate", directory.to_str().unwrap()],
        options,
        &["toymin"],
    ]
    .concat())?;
    Ok(directory.join("VBToymin"))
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

/// `vb generate` and `vb check-rules` refuse a rule that may need a copy between
/// a comparison and an instruction that reads its flags, if all copies change
/// flags. The compiler once wrote `cmp`, `adds`, `muleq`.
#[test]
fn refuses_rules_that_need_a_clean_copy() {
    let rules = fs::read_to_string(Path::new(RULES).join("arm7tdmi.rules")).unwrap();
    let copy = "select copy\n  (copy $a)\n  MOV_R rd=$dst rm=$a\n";
    let with_flags = "select copy_with_flags\n  (copy $a)\n  ADDS_I rd=$dst rn=$a imm=0\n";
    // The compiler can also copy by adding or subtracting 0.
    let [add, sub] = [
        "ADD_I rd=$dst rn=$a imm=c\n",
        "SUB_I rd=$dst rn=$a imm=-c\n",
    ];
    // Its result cannot be in the register of `$c`, so `$c` is copied to it.
    let needs_copy = "select select_product\n";
    let texts = [copy, with_flags, add, sub, needs_copy];
    assert!(texts.iter().all(|text| rules.matches(text).count() == 1));

    let write = |name: &str, rules: &str| {
        let directory = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join("arm7tdmi.rules"), rules).unwrap();
        directory.to_str().unwrap().to_owned()
    };
    let generate = |name: &str, rules: &str| {
        let directory = write(name, rules);
        let target = [&directory, "/target"].concat();
        let options = ["--rules", &directory, "--allow-unproved", "arm7tdmi"];
        run(&[&["generate", &target], &options[..]].concat())
    };
    let without_copy = rules.replace(copy, "");
    assert_eq!(generate("clean-copy", &rules), Ok(()));
    assert_eq!(generate("clean-addition", &without_copy), Ok(()));

    let without_clean = without_copy.replace(add, &add.replace("ADD_I", "ADDS_I"));
    let without_clean = without_clean.replace(sub, &sub.replace("SUB_I", "SUBS_I"));
    // An addition that is never used for 0 cannot copy.
    let never_zero = |rules: &str, step| rules.replace(step, &format!("if c != 0\n  {step}"));
    let without_zero = never_zero(&never_zero(&without_copy, add), sub);
    let file = write("no-clean-copy", &without_clean) + "/arm7tdmi.rules";
    for error in [
        generate("no-clean-copy", &without_clean),
        run(&["check-rules", "arm7tdmi", &file]),
        generate("no-addition-of-zero", &without_zero),
    ] {
        let error = error.unwrap_err();
        for part in [
            "`select_product`",
            "MUL_COND",
            "without changing anything else",
        ] {
            assert!(error.contains(part), "{error}");
        }
    }
    // LLVM never needs a copy there for the other rules, which is no reason to
    // refuse them.
    let others = without_clean
        .split("\n\n")
        .filter(|rule| !rule.contains(needs_copy));
    let others = others.collect::<Vec<_>>().join("\n\n");
    assert_eq!(generate("no-need-for-a-copy", &others), Ok(()));
}
