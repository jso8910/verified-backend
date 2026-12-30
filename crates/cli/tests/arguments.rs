use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn vb(arguments: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_vb"));
    command.args(arguments).output().unwrap()
}

#[test]
fn prints_the_same_model_every_time() {
    let [first, second] = [(); 2].map(|()| vb(&["model", "or1k"]));
    assert!(first.status.success());
    assert!(first.stdout.starts_with(b"target VBOr1k, triple vbor1k\n"));
    assert_eq!(first.stdout, second.stdout);
}

#[test]
fn generates_only_what_changed() {
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR")).join("generated");
    let _ = fs::remove_dir_all(&directory);
    let generate = || {
        let output = vb(&["generate", directory.to_str().unwrap(), "or1k", "toymin"]);
        assert!(output.status.success(), "{output:?}");
    };
    generate();
    let [table, changed] = ["Forms.inc", "Forms.h"].map(|name| {
        let path = directory.join("VBOr1k/MCTargetDesc").join(name);
        (fs::read(&path).unwrap(), path)
    });
    assert!(directory.join("VBToymin/MCTargetDesc/Forms.inc").exists());
    let time = |path| fs::metadata(path).unwrap().modified().unwrap();
    let before = time(&table.1);
    fs::write(&changed.1, "changed").unwrap();
    let stale = directory.join("VBOr1k/Old/stale.cpp");
    fs::create_dir_all(stale.parent().unwrap()).unwrap();
    fs::write(&stale, "").unwrap();
    generate();
    assert_eq!(time(&table.1), before);
    assert_eq!(fs::read(&changed.1).unwrap(), changed.0);
    assert!(!stale.exists());
}

#[test]
fn rejects_wrong_arguments() {
    for (arguments, message) in [
        (&["model", "z80"][..], "unknown ISA z80"),
        (&["model"], "usage"),
        (&["generate", "directory"], "usage"),
        (&["build", "or1k"], "usage"),
        // The time limit has no default yet.
        (&["prove", "toymin", "file"], "usage"),
        (
            &["prove", "toymin", "file", "--seconds", "x"],
            "whole seconds",
        ),
        (
            &["prove", "toymin", "no file", "--seconds", "1"],
            "cannot read",
        ),
        (
            &["prove", "toymin", "file", "--seconds", "1", "--all"],
            "usage",
        ),
        (
            &[
                "generate",
                "directory",
                "--rules",
                "r",
                "--allow-all",
                "toymin",
            ],
            "usage",
        ),
        (&["generate", "directory", "--rules", "r"], "usage"),
        (&["find-operations"], "usage"),
        (&["find-operations", "toymin", "--seconds"], "usage"),
        (
            &["find-operations", "toymin", "--seconds", "x"],
            "whole seconds",
        ),
        (&["work-list", "toymin", "file", "--seconds"], "usage"),
        (
            &["work-list", "toymin", "file", "--seconds", "x"],
            "whole seconds",
        ),
        (
            &["work-list", "toymin", "file", "--json", "--seconds", "1"],
            "usage",
        ),
        (&[], "usage"),
    ] {
        let output = vb(arguments);
        assert!(!output.status.success() && output.stdout.is_empty());
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(error.contains(message), "{error}");
    }
}

#[test]
fn finds_operations_without_a_given_limit() {
    let output = vb(&["find-operations", "toyshort"]);
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(output.status.success());
    assert!(
        text.contains("0 candidates were not decided, with 60 seconds for each."),
        "{text}"
    );
    assert!(text.contains("\n  (add $a $b)\n  ADD "), "{text}");
}

/// Only a file whose rules are all proved is a success, however many others are.
#[test]
fn prints_an_answer_for_every_rule() {
    let sum = "select sum\n (add $a $b)\n ADD rd=$dst ra=$a rb=$b\n";
    let wrong = "select wrong\n (sub $a $b)\n ADD rd=$dst ra=$a rb=$b\n";
    let never = "select never\n (add $a #c)\n if c < 0 && c > 0\n ADDI rd=$dst ra=$a imm=c\n";
    let file = Path::new(env!("CARGO_TARGET_TMPDIR")).join("answers.rules");
    let prove = |text: String, seconds: &str| {
        fs::write(&file, text).unwrap();
        // Otherwise the proofs of the last call would count.
        let _ = fs::remove_file(file.with_extension("proofs"));
        let output = vb(&[
            "prove",
            "toymin",
            file.to_str().unwrap(),
            "--seconds",
            seconds,
        ]);
        let [text, error] = [output.stdout, output.stderr].map(|o| String::from_utf8(o).unwrap());
        (output.status.success(), text, error)
    };
    let (is_success, text, _) = prove(sum.into(), "60");
    assert!(is_success && text.contains("1 proved"), "{text}");
    for (rule, seconds, answer, count) in [
        (wrong, "60", "wrong: ", "1 wrong"),
        (never, "60", "error: it can never apply", "1 errors"),
        // Random inputs show the mistake without the solver, but prove nothing.
        (wrong, "0", "wrong: ", "0 proved, 1 wrong, 1 unknown"),
    ] {
        let (is_success, text, error) = prove(format!("{sum}\n{rule}"), seconds);
        assert!(!is_success && text.contains(answer), "{text}{error}");
        assert!(error.contains(count), "{error}");
    }
}

/// A rule that applies to nearly none of the random inputs is no pass, and only the
/// solver says whether it is right.
#[test]
fn shows_rules_that_were_hardly_tested() {
    let file = Path::new(env!("CARGO_TARGET_TMPDIR")).join("hardly-tested.rules");
    let file = file.to_str().unwrap();
    let few = "it could hardly be tested, because nearly all random inputs were skipped: ";
    for (condition, hidden) in [
        ("c == 50", few),
        (
            "c == 1234",
            "it could not be tested, because it applied to none of the random inputs: 0 passed, ",
        ),
    ] {
        let rule =
            format!("select rare\n (add $a #c)\n if {condition}\n ADDI rd=$dst rs1=$a imm=c\n");
        fs::write(file, rule).unwrap();
        let checked = vb(&["check-rules", "rv32im", file]);
        let error = String::from_utf8(checked.stderr).unwrap();
        assert!(!checked.status.success(), "{error}");
        assert!(error.contains(&format!("rare: {hidden}")), "{error}");

        let proved = vb(&["prove", "rv32im", file, "--seconds", "60", "--again"]);
        let text = String::from_utf8(proved.stdout).unwrap();
        assert!(proved.status.success(), "{text}");
        assert!(
            text.contains(&format!(": proved\n  random inputs: {hidden}")),
            "{text}"
        );
        assert!(
            text.contains("passed, ") && text.contains("skipped: the condition is false"),
            "{text}"
        );
    }
}

/// Every target has a complete set of rules that pass random tests.
#[test]
fn stand_in_rules_are_complete() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/unproved-rules");
    let expected = Path::new(env!("CARGO_MANIFEST_DIR")).join("expected");
    let isas = fs::read_dir(expected).unwrap();
    std::thread::scope(|scope| {
        for isa in isas {
            let isa = isa.unwrap().path().file_stem().unwrap().to_owned();
            let file = directory.join(&isa).with_extension("rules");
            scope.spawn(move || {
                let output = vb(&["check-rules", isa.to_str().unwrap(), file.to_str().unwrap()]);
                assert!(output.status.success(), "{output:?}");
                let text = String::from_utf8(output.stdout).unwrap();
                assert!(text.contains("\nMost inputs skipped: "), "{text}");
                let most = "skipped: add_too_high_first, 1000 passed, ";
                assert_eq!(text.contains(most), isa == "arm7tdmi", "{text}");
            });
        }
    });
}
