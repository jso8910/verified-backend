//! Tests how `vb generate` treats rule files.
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::LazyLock,
};

const RULES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/unproved-rules");

/// What [`generate_all`] gives for all of these rules. Several tests look at it.
static WITH_RULES: LazyLock<(Option<PathBuf>, String)> =
    LazyLock::new(|| generate_all("with-rules", &["--rules", RULES, "--allow-unproved"]));

fn vb(arguments: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_vb"));
    command.args(arguments).output().unwrap()
}

/// Runs `vb` and gives its error, if there is one.
fn run(arguments: &[&str]) -> Result<(), String> {
    let output = vb(arguments);
    match output.status.success() {
        true => Ok(()),
        false => Err(String::from_utf8(output.stderr).unwrap()),
    }
}

/// Runs `vb generate` for toymin, and gives the target's directory or the error.
fn generate(name: &str, options: &[&str]) -> Result<PathBuf, String> {
    let (directory, messages) = generate_all(name, options);
    directory.ok_or(messages)
}

/// The target's directory if there is no error, and all messages.
fn generate_all(name: &str, options: &[&str]) -> (Option<PathBuf>, String) {
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let output = vb(&[
        &["generate", directory.to_str().unwrap()],
        options,
        &["toymin"],
    ]
    .concat());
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
    let (directory, messages) = &*WITH_RULES;
    assert!(directory.is_some(), "{messages}");
    let mut lines = messages.lines();
    let open = lines.next().unwrap();
    assert!(
        open.contains("which is allowed") && open.contains("`mul`") && !open.contains("`ne`"),
        "{open}"
    );
    assert!(lines.any(|line| line.contains("the rule `load32`: it is never used")));

    let has_optional = |directory: &Path| {
        let table = fs::read_to_string(directory.join("Rules.inc")).unwrap();
        assert!(table.contains(r#"{"sub", "#));
        table.contains(r#"{"eq_zero", "#)
    };
    assert!(has_optional(directory.as_ref().unwrap()));
    let options = ["--rules", RULES, "--allow-unproved", "--only-required"];
    assert!(!has_optional(&generate("only-required", &options).unwrap()));
}

#[test]
fn generates_with_and_without_rules() {
    let (with, messages) = &*WITH_RULES;
    let with = with.as_ref().expect(messages);
    let without = generate("without-rules", &[]).unwrap();
    let table = |target: &Path| fs::read_to_string(target.join("Rules.inc")).unwrap();
    let with = table(with);
    assert!(with.contains(r#"{"add_constant", "#));
    assert!(with.starts_with("// UNPROVED"), "{}", &with[..80]);
    assert!(table(&without).contains("ArrayRef<Rule> Rules = {};"));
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

/// Rules that could be proved, but gave a wrong program. The first one loads its
/// constant from a word near the code, the second one has too many parts for the
/// compiler, and the third one relies on a register that other code can change.
#[test]
fn every_command_refuses_rules_that_give_wrong_programs() {
    let complete = fs::read_to_string(Path::new(RULES).join("toyshort.rules")).unwrap();
    let sum = format!("{}$a{}", "(add ".repeat(16), " $b)".repeat(16));
    let wrong = [
        (
            "select branch_eq_pool\n (branch (eq $a #c) @l)\n LDPC rd=$t target=pool(c)\n \
             CMP rs=$a rb=$t\n BEQ target=@l"
                .to_owned(),
            "cannot be `pool(...)` in a rule for `branch`",
        ),
        (
            format!("rewrite sum\n {sum}\n (add $a (shl $b 4))"),
            "the pattern has 33 parts",
        ),
        (
            "rewrite copy_via_r0\n (copy $a)\n (sub (add r0 $a) r0)".to_owned(),
            "`r0` has no known value",
        ),
    ];
    for (index, (rule, reason)) in wrong.into_iter().enumerate() {
        let name = format!("wrong-program-{index}");
        let directory = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        fs::create_dir_all(&directory).unwrap();
        let file = directory.join("toyshort.rules");
        fs::write(&file, format!("{complete}\n{rule}\n")).unwrap();
        let target = directory.join("target");
        let [target, directory, file] =
            [&target, &directory, &file].map(|path| path.to_str().unwrap());
        let generate = ["generate", target, "--rules", directory];
        for arguments in [
            &["check-rules", "toyshort", file][..],
            &["work-list", "toyshort", file],
            &["prove", "toyshort", file, "--seconds", "10"],
            &[&generate[..], &["--allow-unproved", "toyshort"]].concat(),
        ] {
            let error = run(arguments).unwrap_err();
            assert!(error.contains(reason), "{arguments:?}: {error}");
        }
    }
}
