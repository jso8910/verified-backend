//! Tests how `vb generate` treats rule files.
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    thread,
    time::Duration,
};

use cli::{
    rule_files::{RuleSource, proofs_of, read_proofs},
    targets,
    unseen::PUBLIC,
    with_model,
};
use emit::trial;
use harness::{Run, Settings, tools::Answer};
use rules::{Rule, RuleSet, stack_pointer::StackPointer};
use serde_json::json;

#[path = "../../harness/tests/common/mod.rs"]
mod common;
#[path = "../../../tests/hand_written.rs"]
mod hand_written;
#[path = "../../harness/tests/common/saved.rs"]
mod saved;

/// Hand-written rules without a proof need both.
const ALLOW: [&str; 2] = ["--allow-hand-written", "--allow-unproved"];

fn vb(arguments: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_vb"));
    // So that a test can name what is in this folder with a relative path.
    let command = command.current_dir(env!("CARGO_TARGET_TMPDIR"));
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

/// A new directory with these rules for toymin.
fn write_rules(name: &str, text: &str) -> PathBuf {
    write_rules_of("toymin", name, text)
}

fn write_rules_of(isa: &str, name: &str, text: &str) -> PathBuf {
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&directory);
    fs::create_dir_all(&directory).unwrap();
    fs::write(directory.join(format!("{isa}.rules")), text).unwrap();
    directory
}

/// A generated compiler is tested with every permission for the stack pointer, also if
/// the proofs are out of date. If the prover has no answer, the tests fail.
#[test]
fn tests_never_miss_an_answer() {
    use StackPointer::{May, Unknown};
    let isa = "arm7tdmi";
    let rules = "select copy\n (copy $a)\n MOV_R rd=$dst rm=$a\n\n\
                 select is_equal\n (eq $a $b)\n CMP_R rn=$a rm=$b\n \
                 MOV_I rd=$zero imm=0\n MOV_I_COND rd=$zero -> $dst imm=1 cond=eq\n";
    let directory = write_rules_of(isa, "missing-answers", rules);
    let file = directory.join(isa).with_extension("rules");
    let tests = RuleSource::for_tests(&directory, false);
    with_model(isa, |model, _| {
        let marks = |ask| {
            let source = RuleSource { ask, ..tests };
            let (set, _) = source.read(&PUBLIC, model)?;
            let marks = set.rules.iter().map(|rule| rule.moves_sp.unwrap());
            Ok::<_, anyhow::Error>(marks.collect::<Vec<_>>())
        };
        let check_missing = || {
            // Like `vb generate`, which asks nobody.
            assert_eq!(marks(None).unwrap(), [May, Unknown]);
            assert_eq!(marks(tests.ask).unwrap(), [May, May]);
            let error = marks(Some(Duration::ZERO)).unwrap_err().to_string();
            assert!(error.ends_with(": is_equal"), "{error}");
        };
        assert!(tests.ask.is_some());
        check_missing();

        let file_name = file.to_str().unwrap();
        run(&["prove", isa, file_name, "--seconds", "60"]).unwrap();
        // Now nobody has to ask.
        assert_eq!(marks(None).unwrap(), [May, May]);
        assert_eq!(marks(Some(Duration::ZERO)).unwrap(), [May, May]);

        let mut proofs = read_proofs(&PUBLIC, &file).unwrap().unwrap();
        proofs.versions.prover = "0".repeat(64);
        proofs.save(&proofs_of(&file)).unwrap();
        check_missing();
        Ok(())
    })
    .unwrap();
}

/// One overlooked error must not be enough to use a rule about which two answers
/// contradict each other. No answer is no contradiction.
#[test]
fn a_contradiction_stays_until_something_changes() {
    let text = fs::read_to_string(hand_written::rule_file("toymin")).unwrap();
    let directory = write_rules("contradiction", &text);
    let [rules, proofs] = ["rules", "proofs"].map(|e| directory.join("toymin").with_extension(e));
    let from = ["--rules", directory.to_str().unwrap()];
    let prove = |seconds: &str, options: &[&str]| {
        let file = rules.to_str().unwrap();
        let output = vb(&[&["prove", "toymin", file, "--seconds", seconds], options].concat());
        let [text, error] = [output.stdout, output.stderr].map(|o| String::from_utf8(o).unwrap());
        (output.status.success(), text, error)
    };
    let use_them = || generate("contradiction-target", &[&from, &ALLOW[..1]].concat());
    let read = || fs::read_to_string(&proofs).unwrap();
    // The file with another answer for `add`.
    let with = |file: &str, answer: &str| {
        let is_add = |line: &&str| line.starts_with("add ");
        let line = file.lines().find(is_add).unwrap();
        let changed = line.replace("proved bits", answer);
        assert_ne!(changed, line);
        file.replace(line, &changed)
    };

    // A timeout first, for all rules. Then nothing is in the way of the proofs.
    assert!(!prove("0", &[]).0);
    assert!(read().contains(" unknown hand-written\n"));
    let (is_success, _, error) = prove("60", &[]);
    assert!(is_success, "{error}");
    let proved = read();
    for missing in ["unknown", "unsupported", "error"] {
        fs::write(&proofs, with(&proved, missing)).unwrap();
        assert!(use_them().is_err());
        let (is_success, _, error) = prove("60", &[]);
        assert!(is_success, "{missing}: {error}");
        assert_eq!(read(), proved);
        assert!(use_them().is_ok());
    }

    // It was wrong, and now it is proved. Another rule has no entry yet, and gets one.
    let wrong = with(&proved, "wrong");
    let last = wrong.trim_end().rfind('\n').unwrap() + 1;
    fs::write(&proofs, &wrong[..last]).unwrap();
    let contradicted = with(&proved, "wrong contradicted");
    for (seconds, options) in [
        ("60", &[][..]),
        ("60", &[]),
        ("60", &["--again"]),
        ("60", &["--again"]),
        // No answer in between does not hide it.
        ("0", &[]),
        ("60", &[]),
    ] {
        let (is_success, text, error) = prove(seconds, options);
        assert!(!is_success, "{text}");
        if seconds == "60" {
            let add = text.split("\nadd (").nth(1).unwrap();
            let add: Vec<_> = add.lines().take(2).collect();
            assert!(add[0].contains(": proved with bits"), "{text}");
            assert_eq!(add[1], "  this contradicts the stored answer: Wrong");
        }
        assert!(error.contains("contradict each other: add."), "{error}");
        assert_eq!(read(), contradicted);
        let error = use_them().unwrap_err();
        assert!(
            error.contains("add: the stored answer is `wrong`"),
            "{error}"
        );
    }

    // A changed prover is asked as if nobody had answered before.
    let hash = contradicted.split(' ').nth(1).unwrap();
    fs::write(&proofs, contradicted.replacen(hash, &"0".repeat(64), 1)).unwrap();
    let (is_success, _, error) = prove("60", &[]);
    assert!(is_success, "{error}");
    assert_eq!(read(), proved);
    // So is a changed rule.
    fs::write(&proofs, &contradicted).unwrap();
    let add = "(add $a $b)";
    fs::write(&rules, text.replacen(add, "(add $b $a)", 1)).unwrap();
    let (is_success, _, error) = prove("60", &[]);
    assert!(is_success, "{error}");
    assert!(use_them().is_ok());
}

/// A rule with `not-sp` is proved, so a plain `vb prove` does not ask again.
#[test]
fn a_contradiction_about_the_stack_pointer_stays() {
    let rules = "select may\n (add sp #c) -> sp\n if c == 32\n \
                 ADDI rd=sp rs1=sp imm=16\n ADDI rd=sp rs1=sp imm=16\n";
    let file = write_rules_of("toymixed", "not-sp", rules).join("toymixed.rules");
    let prove = |seconds: &str, options: &[&str]| {
        let file = file.to_str().unwrap();
        run(&[&["prove", "toymixed", file, "--seconds", seconds], options].concat())
    };
    let read = || fs::read_to_string(proofs_of(&file)).unwrap();
    prove("60", &[]).unwrap();
    let yes = read();
    let no = yes.replace(" sp hand-written", " not-sp hand-written");
    assert_ne!(yes, no);
    fs::write(proofs_of(&file), &no).unwrap();
    // It was not asked, so nothing contradicts it.
    prove("60", &[]).unwrap();

    let proved = " proved bits not-sp contradicted hand-written\n";
    let late = " unknown not-sp contradicted hand-written\n";
    for (seconds, options, stored) in [
        // No answer in time comes first, and does not hide the contradiction.
        ("0", &["--again"][..], " unknown not-sp hand-written\n"),
        ("60", &[], proved),
        ("60", &[], proved),
        ("60", &["--again"], proved),
        ("0", &["--again"], late),
        ("0", &[], late),
        ("60", &[], proved),
    ] {
        let error = prove(seconds, options).unwrap_err();
        let is_named = error.contains("contradict each other: may.");
        assert_eq!(is_named, stored.contains("contradicted"), "{error}");
        assert!(read().ends_with(stored), "{}", read());
    }
}

/// Nothing may hide a contradiction, also if nobody waits for the end of the run. While it
/// runs, no other one can replace the file.
#[test]
fn a_killed_run_has_stored_the_contradiction() {
    let text = fs::read_to_string(hand_written::rule_file("or1k")).unwrap();
    let rule = |header: &str| {
        let mut rules = text.split("\n\n");
        let is_it = |rule: &&str| rule.lines().any(|line| line == header);
        rules.find(is_it).unwrap()
    };
    // Nobody can prove the second one, so the run is still there after the first one.
    let rules = [
        &rule("select add").replace("(add ", "(sub "),
        rule("rewrite clmul"),
    ]
    .join("\n\n");
    let file = write_rules_of("or1k", "killed-run", &rules).join("or1k.rules");
    let name = file.to_str().unwrap();
    let proofs = proofs_of(&file);
    // Random inputs need no time of the solver.
    let error = run(&["prove", "or1k", name, "--seconds", "0"]).unwrap_err();
    assert!(error.contains("1 wrong, 1 unknown"), "{error}");
    let wrong = fs::read_to_string(&proofs).unwrap();
    let forged = wrong.replace(" wrong ", " proved bits ");
    assert_ne!(forged, wrong);
    fs::write(&proofs, forged).unwrap();

    let arguments = ["prove", "or1k", name, "--seconds", "60", "--again"];
    let mut command = Command::new(env!("CARGO_BIN_EXE_vb"));
    let command = command.args(arguments).stdout(Stdio::piped());
    let mut running = command.spawn().unwrap();
    let mut lines = BufReader::new(running.stdout.take().unwrap()).lines();
    let alarm = lines.find(|line| line.as_ref().unwrap().contains("contradicts the stored"));
    let stored = fs::read_to_string(&proofs).unwrap();
    let second = run(&arguments);
    // First, so that no failure below leaves it behind.
    running.kill().unwrap();
    let is_killed = !running.wait().unwrap().success();
    assert!(alarm.is_some() && is_killed);
    assert_eq!(stored, wrong.replace(" wrong ", " wrong contradicted "));
    assert_eq!(fs::read_to_string(&proofs).unwrap(), stored);
    let error = second.unwrap_err();
    assert!(
        error.contains("another `vb prove` may be at work"),
        "{error}"
    );
}

/// Q382. A run replaces its whole folder while `vb prove` is at work on the files in it. The new
/// ones stay as they are, with a contradiction that the old ones did not have. The same if only
/// the file with the proofs is replaced (Q482).
#[test]
fn replaced_files_are_not_overwritten() {
    let text = fs::read_to_string(hand_written::rule_file("or1k")).unwrap();
    let rule = |header: &str| {
        let mut rules = text.split("\n\n");
        let is_it = |rule: &&str| rule.lines().any(|line| line == header);
        rules.find(is_it).unwrap()
    };
    let add = rule("select add");
    let wrong = rule("select sub").replace("(sub ", "(add ");
    // Nobody can prove it, so there is time to replace the files.
    let slow = rule("rewrite clmul");
    // What is replaced.
    const FOLDER: &str = "or1k.rules";
    const PROOFS: &str = "or1k.proofs";
    let (before, at_once) = ("add", "this contradicts the stored answer");
    thread::scope(|scope| {
        for (name, rules, signal, replaced) in [
            ("before-the-first-save", vec![add, slow], before, FOLDER),
            ("between-two-saves", vec![&wrong, slow], at_once, FOLDER),
            (
                "before-a-contradiction",
                vec![add, slow, &wrong],
                before,
                FOLDER,
            ),
            ("only-proofs-before", vec![add, slow], before, PROOFS),
            ("only-proofs-between", vec![&wrong, slow], at_once, PROOFS),
            ("not-replaced", vec![&wrong, slow], at_once, ""),
        ] {
            let is_replaced = !replaced.is_empty();
            scope.spawn(move || {
                let rules = rules.join("\n\n");
                let folder = write_rules_of("or1k", &format!("replaced-{name}"), &rules);
                let file = folder.join("or1k.rules");
                let proofs = proofs_of(&file);
                let read = || fs::read_to_string(&proofs).unwrap();
                let file_name = file.to_str().unwrap();
                // Random inputs need no time of the solver.
                run(&["prove", "or1k", file_name, "--seconds", "0"]).unwrap_err();
                let forged = read().replace(" wrong ", " proved bits ");
                fs::write(&proofs, &forged).unwrap();
                let marked = forged.replace(" unknown ", " unknown contradicted ");
                assert_ne!(marked, forged);

                let mut command = Command::new(env!("CARGO_BIN_EXE_vb"));
                command.args(["prove", "or1k", file_name, "--seconds", "3", "--again"]);
                command.stdout(Stdio::piped()).stderr(Stdio::piped());
                let mut running = command.spawn().unwrap();
                let mut lines = BufReader::new(running.stdout.take().unwrap()).lines();
                let mut lines = lines.by_ref().map(Result::unwrap);
                let is_there = lines.any(|line| line.contains(signal));
                let first = read();
                if replaced == FOLDER {
                    // Like `write_whole`. The rules have the same text.
                    let old = folder.with_extension("old");
                    let _ = fs::remove_dir_all(&old);
                    fs::rename(&folder, &old).unwrap();
                    write_rules_of("or1k", &format!("replaced-{name}"), &rules);
                    fs::write(&proofs, &marked).unwrap();
                    fs::remove_dir_all(&old).unwrap();
                } else if is_replaced {
                    fs::write(&proofs, &marked).unwrap();
                }
                let printed = lines.collect::<Vec<_>>().join("\n");
                let output = running.wait_with_output().unwrap();
                let error = String::from_utf8(output.stderr).unwrap();
                assert!(is_there && !output.status.success(), "{name}: {error}");
                // The replacement did not come too late.
                assert!(printed.contains("clmul"), "{name}: {printed}");
                // What was saved before it.
                assert_eq!(first != forged, signal == at_once, "{name}: {first}");
                let says_it = error.contains("somebody has replaced or removed")
                    && error.contains(&format!("{replaced} since"))
                    && error.contains("Call `vb prove` again");
                assert_eq!(says_it, is_replaced, "{name}: {error}");
                // The summary says that everything is stored.
                let has_summary = [&printed, &error].map(|text| text.contains(" with a limit of "));
                assert_eq!(
                    has_summary,
                    [false, !is_replaced],
                    "{name}: {printed}{error}"
                );
                if is_replaced {
                    assert_eq!(read(), marked, "{name}");
                    assert_eq!(fs::read_dir(&folder).unwrap().count(), 2, "{name}");
                } else {
                    assert!(
                        read().contains(" wrong contradicted "),
                        "{name}: {}",
                        read()
                    );
                }
                if name == "before-a-contradiction" {
                    // It cannot be stored, so it must be printed.
                    assert!(printed.contains(at_once), "{name}: {printed}");
                }
            });
        }
    });
}

/// Q382. A run replaces the files after `vb prove` has read the rules, and before it has the lock.
/// The lock is then on the new file, so the answers must be about the rules in that one too.
#[test]
fn proves_the_rules_that_are_locked() {
    let rule = |name: &str| {
        let instruction = name.to_uppercase();
        format!("select {name}\n  ({name} $a $b)\n  {instruction} rd=$dst ra=$a rb=$b\n")
    };
    let folder = write_rules("replaced-before-the-lock", &rule("sub"));
    let file = folder.join("toymin.rules");
    run(&["prove", "toymin", file.to_str().unwrap(), "--seconds", "60"]).unwrap();
    let proofs = fs::read_to_string(proofs_of(&file)).unwrap();
    let marked = proofs.replace(" proved bits ", " wrong contradicted ");
    assert_ne!(marked, proofs);
    fs::write(proofs_of(&file), &marked).unwrap();

    // At first, a pipe has the name of the rule file, so `vb prove` waits while it reads.
    let new = folder.join("new");
    fs::rename(&file, &new).unwrap();
    let made = Command::new("mkfifo").arg(&file).status().unwrap();
    assert!(made.success());
    let mut command = Command::new(env!("CARGO_BIN_EXE_vb"));
    command.args(["prove", "toymin", file.to_str().unwrap(), "--seconds", "60"]);
    let running = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    // This waits until `vb prove` has opened the pipe.
    let mut pipe = fs::File::options().write(true).open(&file).unwrap();
    fs::rename(&new, &file).unwrap();
    pipe.write_all(rule("add").as_bytes()).unwrap();
    drop(pipe);
    let output = running.unwrap().wait_with_output().unwrap();
    let printed = String::from_utf8(output.stdout).unwrap();
    // It has proved the new rule, and the contradiction in the new file is still there.
    assert!(printed.starts_with("sub ("), "{printed}");
    assert!(!output.status.success());
    assert_eq!(fs::read_to_string(proofs_of(&file)).unwrap(), marked);
}

/// Only a run that has stored everything prints the summary: scripts/prove-all.sh needs it.
/// And a file that nobody can read may have a `wrong` that must not get lost.
#[test]
fn files_with_proofs_that_cannot_be_used() {
    let rule = "select sum\n (add $a $b)\n ADD rd=$dst ra=$a rb=$b\n";
    let folder = write_rules("unusable-proofs", rule);
    let prove = |file: &Path| {
        let output = vb(&["prove", "toymin", file.to_str().unwrap(), "--seconds", "60"]);
        let [text, error] = [output.stdout, output.stderr].map(|o| String::from_utf8(o).unwrap());
        (output.status.success(), text, error)
    };
    let file = folder.join("toymin.rules");
    let (is_success, text, error) = prove(&file);
    assert!(is_success && text.contains("1 proved, "), "{text}{error}");

    let proofs = proofs_of(&file);
    for damaged in [&b"\xff\n"[..], b"no proofs\n"] {
        fs::write(&proofs, damaged).unwrap();
        let (is_success, text, error) = prove(&file);
        assert!(!is_success && text.is_empty(), "{text}");
        assert!(error.contains("toymin.proofs"), "{error}");
        assert_eq!(fs::read(&proofs).unwrap(), damaged);
    }

    // The new file needs a longer name than the old one, and no name has more than 255
    // bytes. Unlike a missing permission, this also stops root.
    let file = folder.join("a".repeat(248)).with_extension("rules");
    fs::write(&file, rule).unwrap();
    let (is_success, text, error) = prove(&file);
    assert!(!is_success, "{text}");
    assert!(text.contains(": proved with bits"), "{text}");
    assert!(error.contains("cannot write "), "{error}");
    for printed in [text, error] {
        assert!(!printed.contains("1 proved, "), "{printed}");
    }
}

/// From `vb prove` to the generated code. The tests of `crates/proofs` change
/// everything else that a proof depends on.
#[test]
fn needs_a_valid_proof_for_each_rule() {
    let text = fs::read_to_string(hand_written::rule_file("toymin")).unwrap();
    let directory = write_rules("proofs", &text);
    let [rules, proofs] = ["rules", "proofs"].map(|e| directory.join("toymin").with_extension(e));
    let from = ["--rules", directory.to_str().unwrap()];
    let use_with = |options: &[&str]| {
        let target = generate("proved", &[&from, options].concat())?;
        Ok::<_, String>(fs::read_to_string(target.join("Rules.inc")).unwrap())
    };
    let prove = |options: &[&str]| {
        let file = rules.to_str().unwrap();
        vb(&[&["prove", "toymin", file, "--seconds", "60"], options].concat())
    };
    let error = use_with(&[]).unwrap_err();
    assert!(error.contains("nothing has proved these rules"), "{error}");

    let first = prove(&[]);
    assert!(first.status.success(), "{first:?}");
    let error = use_with(&[]).unwrap_err();
    assert!(error.contains("needs --allow-hand-written"), "{error}");
    let code = use_with(&["--allow-hand-written"]).unwrap();
    assert!(code.starts_with("// HAND-WRITTEN: "), "{}", &code[..80]);
    assert!(!code.contains("UNPROVED"));

    // The rules of a run need no option.
    let known = fs::read_to_string(&proofs).unwrap();
    fs::write(&proofs, known.replace("hand-written", "search:run-1")).unwrap();
    let code = use_with(&[]).unwrap();
    assert!(
        code.starts_with("static ") || code.starts_with("const"),
        "{}",
        &code[..80]
    );
    // But not those of two runs, with any option. `vb prove` changes nothing then.
    let two = known.replacen("hand-written", "search:run-1", 1);
    let two = two.replacen("hand-written", "llm:run-2", 1);
    fs::write(&proofs, &two).unwrap();
    for error in [
        use_with(&["--allow-hand-written"]).unwrap_err(),
        use_with(&ALLOW).unwrap_err(),
        String::from_utf8(prove(&["--again"]).stderr).unwrap(),
    ] {
        assert!(error.contains("one run: `run-1`, `run-2`."), "{error}");
    }
    assert_eq!(fs::read_to_string(&proofs).unwrap(), two);
    fs::write(&proofs, &known).unwrap();

    // One other number in one rule.
    let add = "ADDI rd=$dst ra=$a imm=c";
    let changed = text.replacen(add, &add.replace("imm=c", "imm=c + 0"), 1);
    assert_ne!(changed, text);
    fs::write(&rules, &changed).unwrap();
    let error = use_with(&["--allow-hand-written"]).unwrap_err();
    assert!(
        error.contains(": the rule has changed since its proof"),
        "{error}"
    );
    // Each option allows one thing.
    let error = use_with(&["--allow-unproved"]).unwrap_err();
    assert!(error.contains("needs --allow-hand-written"), "{error}");
    let code = use_with(&ALLOW).unwrap();
    let first_line = code.lines().next().unwrap();
    assert!(first_line.starts_with("// UNPROVED: "), "{first_line}");
    assert!(!first_line.contains(','), "only one rule: {first_line}");
    let again = String::from_utf8(prove(&[]).stdout).unwrap();
    assert!(
        again.contains(" 50 of the proofs were stored before"),
        "{again}"
    );
    assert!(use_with(&["--allow-hand-written"]).is_ok());

    // A damaged file is an error for both commands, with every option.
    fs::write(&proofs, &known[..known.len() - 1]).unwrap();
    for error in [
        use_with(&ALLOW).unwrap_err(),
        String::from_utf8(prove(&[]).stderr).unwrap(),
    ] {
        assert!(error.contains("the file is cut off"), "{error}");
    }

    // Somebody writes "proved" beside a wrong rule. Only `--again` finds it.
    fs::write(
        &rules,
        "select wrong\n (sub $a $b)\n ADD rd=$dst ra=$a rb=$b\n",
    )
    .unwrap();
    fs::remove_file(&proofs).unwrap();
    assert!(!prove(&[]).status.success());
    let honest = fs::read_to_string(&proofs).unwrap();
    fs::write(&proofs, honest.replace(" wrong hand", " proved bits hand")).unwrap();
    assert!(prove(&[]).status.success());
    let repeated = prove(&["--again"]);
    let error = String::from_utf8(repeated.stderr).unwrap();
    assert!(
        error.contains("two answers contradict each other: wrong."),
        "{error}"
    );
    let contradicted = honest.replace(" wrong hand", " wrong contradicted hand");
    assert_eq!(fs::read_to_string(&proofs).unwrap(), contradicted);
}

/// The files of a run need no option, and only once its rules are complete. The search adds
/// some of them, and an agent adds the others, before and after a stop.
#[test]
fn takes_the_files_of_a_run() {
    let model = common::model("toymin");
    let versions = common::versions(model);
    let folder = common::folder("files-of-a-run");
    let settings = || Settings::new(common::LIMIT);
    saved::save(&folder, &saved::found(model, saved::RULES));
    let text = fs::read_to_string(hand_written::rule_file("toymin")).unwrap();
    let mut rules = RuleSet::split(model, &text).unwrap();
    let searched = RuleSet::parse(model, saved::RULES).unwrap().rules;
    rules.retain(|(_, rule)| searched.iter().all(|other| other.name != rule.name));
    let (first, second) = rules.split_at(rules.len() / 2);
    let submit = |run: &Run, rules: &[(String, Rule)]| {
        let rules: Vec<_> = rules.iter().map(|(text, _)| text.trim_end()).collect();
        let arguments = json!({ "rules": rules.join("\n\n") });
        let answer = run.call_json("a", "submit_rule", &arguments);
        assert!(
            matches!(&answer, Ok(Answer::Change(changed)) if changed.is_done),
            "{answer:?}"
        );
    };
    let output = folder.join("rules");
    let files = output.join("toymin").join(saved::RUN);
    let use_files = || generate("of-a-run", &["--rules", files.to_str().unwrap()]);

    let started = Run::start(model, &folder, saved::RUN, settings()).unwrap();
    started.search(common::LIMIT).unwrap();
    let list = started.work_list().unwrap();
    let entries: Vec<_> = list.entries.iter().map(|e| e.name.clone()).collect();
    started.assign("a", &entries).unwrap();
    submit(&started, first);
    let missing = started.write_unfinished(&output, &versions).unwrap();
    assert!(!missing.is_empty());
    drop(started);
    let error = use_files().unwrap_err();
    assert!(error.contains("no rule covers"), "{error}");
    let proofs = proofs_of(&files.join("toymin.rules"));
    let of_fewer_rules = fs::read_to_string(&proofs).unwrap();

    let continued = Run::resume(
        model,
        &folder,
        saved::RUN,
        &folder.join("rules"),
        settings(),
    )
    .unwrap();
    submit(&continued, second);
    assert_eq!(continued.finish(&output, &versions), Ok(vec![]));
    drop(continued);
    let code = fs::read_to_string(use_files().unwrap().join("Rules.inc")).unwrap();
    assert!(!code.contains("HAND-WRITTEN") && !code.contains("UNPROVED"));

    // `vb prove` has nothing to do, and keeps who added the rules.
    let known = fs::read_to_string(&proofs).unwrap();
    let rules = files.join("toymin.rules");
    let prove = [
        "prove",
        "toymin",
        rules.to_str().unwrap(),
        "--seconds",
        "60",
    ];
    run(&prove).unwrap();
    run(&[&prove[..], &["--again"]].concat()).unwrap();
    assert_eq!(fs::read_to_string(&proofs).unwrap(), known);

    // Wrong files.
    let text = fs::read_to_string(&rules).unwrap();
    let add = "ADDI rd=$dst ra=$a imm=c";
    let changed = text.replacen(add, &add.replace("imm=c", "imm=c + 0"), 1);
    assert_ne!(changed, text);
    fs::write(&rules, changed).unwrap();
    let error = use_files().unwrap_err();
    assert!(error.contains("has changed since its proof"), "{error}");
    fs::write(&rules, &text).unwrap();
    let [search, llm] = ["search", "llm"].map(|who| format!("{who}:{}", saved::RUN));
    assert!(known.contains(&search) && known.contains(&llm));
    for (wrong, why) in [
        (of_fewer_rules, "the file has no entry for the rule"),
        (
            known.replacen(&llm, "hand-written", 1),
            "--allow-hand-written",
        ),
        (
            known.replacen(&llm, "llm:other", 1),
            "one run: `other`, `run`",
        ),
    ] {
        fs::write(&proofs, wrong).unwrap();
        let error = use_files().unwrap_err();
        assert!(error.contains(why), "{error}");
    }
    // Only the log of the run shows these mistakes, and `vb generate` does not read it.
    let swapped = known.replacen(&llm, &search, 1);
    let of_another_run = known.replace(":run", ":other");
    for wrong in [swapped, of_another_run] {
        assert_ne!(wrong, known);
        fs::write(&proofs, wrong).unwrap();
        use_files().unwrap();
    }
}

#[test]
fn refuses_incomplete_rules() {
    let rules = fs::read_to_string(hand_written::rule_file("toymin")).unwrap();
    // One for programs, and one for stack frames.
    let removed = ["select sub", "select load32_offset"];
    let is_removed = |rule: &&str| removed.contains(&rule.lines().next().unwrap_or_default());
    assert_eq!(rules.split("\n\n").filter(is_removed).count(), 2);
    let rest: Vec<_> = rules.split("\n\n").filter(|r| !is_removed(r)).collect();
    let directory = write_rules("incomplete-rules", &rest.join("\n\n"));

    let directory = directory.to_str().unwrap();
    let options = [&["--rules", directory], &ALLOW[..]].concat();
    let error = generate("incomplete", &options).unwrap_err();
    for name in ["`sub`", "loading a register near `r14`"] {
        let line = format!("no rule covers {name}");
        assert!(error.contains(&line), "{error}");
    }
    assert!(!error.contains("no rule covers `add`"), "{error}");
}

#[test]
fn shows_what_is_only_optional() {
    let file = hand_written::rule_file("toymin");
    let rules = ["--rules", file.parent().unwrap().to_str().unwrap()];
    let options = [&rules, &ALLOW[..]].concat();
    let (directory, messages) = generate_all("optional", &options);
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
    let text = fs::read_to_string(hand_written::rule_file("toymin")).unwrap();
    // A copy without stored proofs, because those of the repository are only valid for one Z3.
    let directory = write_rules("rules-without-proofs", &text);
    let rules = ["--rules", directory.to_str().unwrap()];
    let with = generate("with-rules", &[&rules, &ALLOW[..]].concat()).unwrap();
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
    let rules = fs::read_to_string(hand_written::rule_file("arm7tdmi")).unwrap();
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
        let rules = ["generate", &target, "--rules", &directory];
        run(&[&rules, &ALLOW[..], &["arm7tdmi"]].concat())
    };
    let without_copy = rules.replace(copy, "");
    let without_clean = without_copy.replace(add, &add.replace("ADD_I", "ADDS_I"));
    let without_clean = without_clean.replace(sub, &sub.replace("SUB_I", "SUBS_I"));
    // An addition that is never used for 0 cannot copy.
    let never_zero = |rules: &str, step| rules.replace(step, &format!("if c != 0\n  {step}"));
    let without_zero = never_zero(&never_zero(&without_copy, add), sub);
    // LLVM never needs a copy there for the other rules, which is no reason to
    // refuse them.
    let others = without_clean
        .split("\n\n")
        .filter(|rule| !rule.contains(needs_copy));
    let others = others.collect::<Vec<_>>().join("\n\n");
    let check = |name: &str, rules: &str| {
        let file = write(name, rules) + "/arm7tdmi.rules";
        run(&["check-rules", "arm7tdmi", &file])
    };

    // Side by side, because each one takes long. So each needs a folder of its own.
    let (accepted, refused) = thread::scope(|scope| {
        let generate = |name, rules| scope.spawn(move || generate(name, rules));
        let accepted = [
            generate("clean-copy", &rules),
            generate("clean-addition", &without_copy),
            generate("no-need-for-a-copy", &others),
        ];
        let refused = [
            generate("no-clean-copy", &without_clean),
            scope.spawn(|| check("no-clean-copy-to-check", &without_clean)),
            generate("no-addition-of-zero", &without_zero),
        ];
        (
            accepted.map(|run| run.join().unwrap()),
            refused.map(|run| run.join().unwrap()),
        )
    });
    assert_eq!(accepted, [Ok(()), Ok(()), Ok(())]);
    for error in refused {
        let error = error.unwrap_err();
        for part in [
            "`select_product`",
            "MUL_COND",
            "without changing anything else",
        ] {
            assert!(error.contains(part), "{error}");
        }
    }
}

/// Rules that could be proved, but gave a wrong program. The first one loads its
/// constant from a word near the code, the second one has too many parts for the
/// compiler, and the third one relies on a register that other code can change.
#[test]
fn every_command_refuses_rules_that_give_wrong_programs() {
    let complete = fs::read_to_string(hand_written::rule_file("toyshort")).unwrap();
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

/// A compiler that was built with the hand-written rules knows all that they need.
#[test]
fn hand_written_rules_need_no_other_build() {
    let isas: Vec<_> = targets().into_iter().map(|(isa, _)| isa.name).collect();
    assert_eq!(isas.len(), 8);
    for isa in isas {
        with_model(&isa, |model, number| {
            let file = hand_written::rule_file(&isa);
            let source = RuleSource::for_tests(file.parent().unwrap(), false);
            let (rules, note) = source.read(&PUBLIC, model)?;
            let place = Path::new(env!("CARGO_TARGET_TMPDIR")).join("same-build");
            let place = place.join(&isa);
            let _ = fs::remove_dir_all(&place);
            let target = || trial::Target::new(model, number, &rules, &note, &place).unwrap();
            emit::write(&place, &target().files).unwrap();
            // The next thing that it needs is the build itself, which is not there.
            let library = place.join("rules.so");
            let error = trial::build(&target(), &place, &place, &library).unwrap_err();
            assert!(error.contains("compile_commands.json"), "{isa}: {error}");
            Ok(())
        })
        .unwrap();
    }
}

/// Also if the path goes up again from a folder that does not exist yet.
#[test]
fn no_path_leads_into_a_protected_folder() {
    let place = Path::new(env!("CARGO_TARGET_TMPDIR")).join("protected-paths");
    let _ = fs::remove_dir_all(&place);
    let protected = place.join("unseen-isa");
    fs::create_dir_all(&protected).unwrap();
    std::os::unix::fs::symlink(&protected, place.join("link")).unwrap();
    let prepare = |path: &str| PUBLIC.prepare_folder(&place.join(path));
    for path in [
        "unseen-isa/x",
        "link",
        "link/x",
        "new/../link/x",
        "new/more/../../link/x/y",
    ] {
        prepare(path).unwrap_err();
    }
    for path in ["new/x", "new/../other/x", "link/../other"] {
        prepare(path).unwrap();
    }
    assert_eq!(fs::read_dir(&protected).unwrap().count(), 0);
}

/// The folder for an unseen ISA: a trial for a public one changes nothing there.
#[test]
fn a_trial_stays_out_of_a_protected_folder() {
    let rules = hand_written::rule_file("toymin");
    let rules = rules.parent().unwrap().to_str().unwrap();
    let from = [&["--rules", rules], &ALLOW[..]].concat();
    let place = Path::new(env!("CARGO_TARGET_TMPDIR")).join("trial-protected");
    let _ = fs::remove_dir_all(&place);
    let protected = place.join("unseen-isa");
    fs::create_dir_all(&protected).unwrap();
    let library = protected.join("rules.so");
    fs::write(&library, "a library").unwrap();
    let names = [&place, &protected, &library].map(|path| path.to_str().unwrap());
    let [open, folder, inside] = names;
    let outside = place.join("rules.so");
    let outside = outside.to_str().unwrap();
    // A link with the name of the target, which no argument names.
    let links = place.join("links");
    fs::create_dir_all(&links).unwrap();
    std::os::unix::fs::symlink(&protected, links.join("VBToymin")).unwrap();
    let new = links.join("VBToymin/new/rules.so");
    // Links inside folders that are not protected themselves.
    let described = trial::described_file(&place.join("described/VBToymin"));
    let commands = trial::commands_file(&place.join("build"));
    for link in [&described, &commands] {
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&library, link).unwrap();
    }
    let [described, build] = ["described", "build"].map(|name| place.join(name));
    let paths = [&links, &new, &described, &build].map(|path| path.to_str().unwrap());
    let [links, new, described, build] = paths;
    let trials = [
        [links, open, outside],
        [open, open, new],
        [described, open, outside],
        [open, build, outside],
        [open, open, inside],
        [open, folder, outside],
        [folder, open, outside],
    ];
    let trials = trials.map(|places| [&["trial-rules"], &places[..], &from, &["toymin"]].concat());
    let targets = [folder, links, described]
        .map(|to| [&["generate", to], &from[..], &["--for-trials", "toymin"]].concat());
    for arguments in trials.into_iter().chain(targets) {
        let output = vb(&arguments);
        assert!(!output.status.success(), "{arguments:?}");
        // The fixed answer, and no reason that another check has found.
        let text = String::from_utf8([output.stdout, output.stderr].concat()).unwrap();
        assert_eq!(text.trim(), "not passed", "{arguments:?}");
        let files = fs::read_dir(&protected).unwrap();
        let files: Vec<_> = files.map(|file| file.unwrap().file_name()).collect();
        assert_eq!(files, ["rules.so"], "{arguments:?}");
        assert_eq!(fs::read_to_string(&library).unwrap(), "a library");
    }
}

/// Only `scripts/compare-trial.sh` has a real build of LLVM. Here, a script takes the
/// place of the C++ compiler.
#[test]
fn a_trial_needs_a_build_that_fits() {
    // Without the stored proofs of the repository, which are only valid for one Z3.
    let text = fs::read_to_string(hand_written::rule_file("toymin")).unwrap();
    let folder = write_rules("trial-rules", &text);
    let rules = folder.to_str().unwrap();
    let from = [&["--rules", rules], &ALLOW[..]].concat();
    let place = Path::new(env!("CARGO_TARGET_TMPDIR")).join("trial");
    let _ = fs::remove_dir_all(&place);
    let build = place.join("build");
    fs::create_dir_all(&build).unwrap();
    let library = place.join("rules.so");
    let last = generate("trial/final", &from).unwrap();
    let directory = place.join("target");
    let trial = |rules: &str, allow: &[&str]| {
        // Relative, although the compiler starts in another folder.
        let places = [&directory, &build, &library]
            .map(|path| path.strip_prefix(env!("CARGO_TARGET_TMPDIR")).unwrap());
        let places = places.map(|path| path.to_str().unwrap());
        let from = [&["--rules", rules], allow].concat();
        let output = vb(&[&["trial-rules"], &places[..], &from, &["toymin"]].concat());
        let messages = String::from_utf8(output.stderr).unwrap();
        (output.status.success(), messages)
    };
    // The library of an earlier trial must not stay, or it would pass for the new one.
    let refused_with = |rules: &str, allow: &[&str], reason: &str| {
        fs::write(&library, "an earlier library").unwrap();
        let (is_done, error) = trial(rules, allow);
        assert!(!is_done && error.contains(reason), "{error}");
        assert!(!library.exists());
    };
    let refused = |reason: &str| refused_with(rules, &ALLOW, reason);
    let wrong = write_rules("trial-wrong", "no rule");
    refused_with(wrong.to_str().unwrap(), &ALLOW, "toymin.rules");
    refused("is no target for trials");

    let target = generate("trial/target", &[&from[..], &["--for-trials"]].concat()).unwrap();
    assert!(last.join("Rules.inc").exists() && !last.join("Trial").exists());
    assert!(!target.join("Rules.inc").exists() && target.join("Trial").exists());
    refused("compile_commands.json");

    let [compiler, object] = ["compiler", "Rules.o"].map(|name| build.join(name));
    // It gets the options of the build, without the names of its files.
    let script = "#!/bin/sh\ncase \"$*\" in *old.*) exit 1;; esac\n\
                  [ \"$1 $2\" = '-DA=1 -O3' ] || exit 2\n\
                  case \"$*\" in *-fno-crash-diagnostics*) ;; *) exit 5;; esac\n\
                  while [ \"$1\" != -I ]; do shift; done\n\
                  [ \"$TMPDIR\" = \"$2\" ] || exit 6\n\
                  [ -f \"$5\" ] || exit 3\n\
                  grep -q '^#include \"Note.inc\"' \"$5\" || exit 4\n\
                  cat \"$2/Rules.inc\" \"$2/Note.inc\" >\"$4\"\n";
    let describe = |target: &Path| {
        let file = target.join("Rules.cpp").canonicalize().unwrap();
        let entry = serde_json::json!([{
            "directory": build,
            "file": file,
            "command": format!("ccache {} -DA=1 -o old.o -O3 -c old.cpp", compiler.display()),
            "output": "Rules.o",
        }]);
        fs::write(build.join("compile_commands.json"), entry.to_string()).unwrap();
    };
    describe(&last);
    refused("was not built from");
    describe(&target);
    refused("is older than");
    let header = fs::read_to_string(target.join("Trial/RuleTable.h")).unwrap();
    // The same header with the fingerprint of another target.
    let (before, hash) = header.split_once("\"vb-trial-\"").unwrap();
    let (space, hash) = hash.split_once('"').unwrap();
    let other = if hash.starts_with('0') { "1" } else { "0" };
    let other = format!("{before}\"vb-trial-\"{space}\"{other}{}", &hash[1..]);
    assert_eq!(other.len(), header.len());
    fs::write(&object, other).unwrap();
    refused("is older than");
    fs::write(&object, header).unwrap();
    refused("cannot start");
    // It fails halfway through its output.
    let script_of_failure = "#!/bin/sh\nwhile [ \"$1\" != -o ]; do shift; done\n\
                             echo half >\"$2\"\necho wrong >&2\nexit 1\n";
    fs::write(&compiler, script_of_failure).unwrap();
    let mut mode = fs::metadata(&compiler).unwrap().permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut mode, 0o700);
    fs::set_permissions(&compiler, mode).unwrap();
    refused("cannot compile the rules:\nwrong");

    fs::write(&compiler, script).unwrap();
    let (is_done, messages) = trial(rules, &ALLOW);
    assert!(is_done, "{messages}");
    // The same table as in the final compiler, and what is not proved, as text.
    let read = |path: &Path| fs::read_to_string(path).unwrap();
    let written = read(&library);
    let note = written
        .strip_prefix(&read(&last.join("Rules.inc")))
        .unwrap();
    let note = note.strip_prefix("R\"note(").unwrap();
    let note = note.strip_suffix(")note\"\n").unwrap();
    assert!(note.contains("HAND-WRITTEN: "), "{note}");
    assert!(messages.contains(note), "{messages}");

    // LLVM was built with a register class that no rule needs, as after a rule is removed.
    const WARNING: &str = "toymin: warning: the cycles may differ from the final compiler";
    assert!(!messages.contains(WARNING), "{messages}");
    let path = trial::described_file(&target);
    let mut described: serde_json::Value = serde_json::from_str(&read(&path)).unwrap();
    let register = described["classes"][0][0].clone();
    let classes = described["classes"].as_array_mut().unwrap();
    classes.push(serde_json::json!([register]));
    fs::write(&path, described.to_string()).unwrap();
    generate("trial/target", &[&from[..], &["--for-trials"]].concat()).unwrap();
    fs::write(&object, read(&target.join("Trial/RuleTable.h"))).unwrap();
    let (is_done, messages) = trial(rules, &ALLOW);
    assert!(is_done && messages.contains(WARNING), "{messages}");
    assert!(library.exists());

    let left = fs::read_dir(&place).unwrap().count();
    assert_eq!(left, 4, "the build, both targets and the library");

    // Everything else fits now, so only the missing option can stop these.
    refused_with(rules, &ALLOW[..1], "needs --allow-unproved");
    refused_with(rules, &ALLOW[1..], "needs --allow-hand-written");
    let file = folder.join("toymin.rules");
    run(&["prove", "toymin", file.to_str().unwrap(), "--seconds", "60"]).unwrap();
    refused_with(rules, &[], "needs --allow-hand-written");
}
