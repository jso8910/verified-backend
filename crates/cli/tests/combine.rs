//! A rule file with one proved `combine` rule beside the complete hand-written ones: which
//! commands read it, and which refuse it. Nothing applies such a rule yet, so nothing may use
//! or skip it without saying its name.
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    time::Duration,
};

use cli::{
    rule_files::{RuleSource, proofs_of},
    unseen::PUBLIC,
    with_model,
};
use harness::{Run, Settings};
use proofs::{Allowed, Answer, ProofFile};
use rules::RuleSet;

#[path = "../../../tests/hand_written.rs"]
mod hand_written;

const FIVE: &str = "combine five\n  (mul $a 5)\n  (add (shl $a 2) $a)\n";
const REFUSED: &str = "the compiler cannot apply `combine` rules yet: five";
const NAMED: &str = "These `combine` rules cover nothing, and no compiler applies them yet: five\n";

fn vb(arguments: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_vb"));
    command.args(arguments).output().unwrap()
}

/// What it prints, its messages, and whether it succeeded.
fn run(arguments: &[&str]) -> (String, String, bool) {
    let output = vb(arguments);
    let [printed, messages] =
        [output.stdout, output.stderr].map(|text| String::from_utf8(text).unwrap());
    (printed, messages, output.status.success())
}

/// A new and empty folder.
fn folder(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("combine-{name}"));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    folder
}

fn complete() -> String {
    fs::read_to_string(hand_written::rule_file("toymin")).unwrap()
}

/// A file for toymin in a new folder.
fn write_rules(name: &str, text: &str) -> PathBuf {
    let file = folder(name).join("toymin.rules");
    fs::write(&file, text).unwrap();
    file
}

fn prove(file: &Path) -> (String, String, bool) {
    let file = file.to_str().unwrap();
    run(&["prove", "toymin", file, "--seconds", "60"])
}

fn stored(file: &Path) -> ProofFile {
    ProofFile::read(&fs::read_to_string(proofs_of(file)).unwrap()).unwrap()
}

/// With each option, also if everything in the file is proved.
#[test]
fn no_generated_compiler_has_one() {
    let file = write_rules("generate", &format!("{}\n{FIVE}", complete()));
    let rules = file.parent().unwrap();
    let target = folder("generated");
    let refuse_all = || {
        for options in [
            &[][..],
            &["--allow-hand-written"],
            &["--allow-unproved"],
            &["--allow-hand-written", "--allow-unproved"],
            &[
                "--allow-hand-written",
                "--allow-unproved",
                "--only-required",
            ],
        ] {
            let from = [
                "generate",
                target.to_str().unwrap(),
                "--rules",
                rules.to_str().unwrap(),
            ];
            let (_, messages, is_done) = run(&[&from, options, &["toymin"]].concat());
            assert!(!is_done && messages.contains(REFUSED), "{messages}");
            assert_eq!(fs::read_dir(&target).unwrap().count(), 0);
        }
        // The tests of generated compilers read their rules this way.
        with_model("toymin", |model, _| {
            for only_required in [false, true] {
                let source = RuleSource::for_tests(rules, only_required);
                let error = source.read(&PUBLIC, model).unwrap_err().to_string();
                assert!(error.contains(REFUSED), "{error}");
            }
            Ok(())
        })
        .unwrap();
    };
    refuse_all();
    let (printed, messages, is_done) = prove(&file);
    assert!(is_done, "{printed}{messages}");
    assert_eq!(stored(&file).entries.last().unwrap().name, "five");
    refuse_all();
}

/// Only its table depends on them.
#[test]
fn the_generator_writes_them() {
    with_model("toymin", |model, _| {
        let read = |text: &str| {
            let mut set = RuleSet::parse(model, text).unwrap();
            prover::mark(model, &mut set, Duration::from_secs(60)).unwrap();
            set
        };
        let set = read(&format!("{FIVE}\n{}", complete()));
        let without = read(&complete());
        let mut files = emit::emit(model, 0, Some(&set), "").unwrap();
        let mut others = emit::emit(model, 0, Some(&without), "").unwrap();
        let [table, other] = [&mut files, &mut others].map(|f| f.remove("Rules.inc").unwrap());
        assert!(table.contains("\"five\"") && !other.contains("\"five\""));
        assert!(files == others);

        let error = emit::pseudos(model, &set).err().unwrap();
        assert_eq!(String::from(error), REFUSED);
        Ok(())
    })
    .unwrap();
}

/// The list is the one of the other rules, in both forms.
#[test]
fn the_work_list_leaves_them_out_and_says_so() {
    let with = write_rules("work-list", &format!("{FIVE}\n{}", complete()));
    let without = write_rules("work-list-without", &complete());
    for options in [&[][..], &["--json"]] {
        let [with, without] = [&with, &without].map(|file| {
            let list = ["work-list", "toymin", file.to_str().unwrap()];
            run(&[&list, options].concat())
        });
        assert!(with.2 && without.2, "{}{}", with.1, without.1);
        assert!(!without.0.is_empty());
        assert_eq!(with.0, without.0);
        assert_eq!(with.1, format!("{NAMED}{}", without.1));
    }

    // It has the operation of an entry, and covers nothing.
    let mul = write_rules(
        "work-list-mul",
        "combine five\n (mul $a $b)\n (mul $b $a)\n",
    );
    let empty = write_rules("work-list-empty", "");
    let [mul, empty] =
        [&mul, &empty].map(|file| run(&["work-list", "toymin", file.to_str().unwrap()]));
    assert_eq!(mul.0, empty.0);
    assert_eq!(mul.1, format!("{NAMED}{}", empty.1));
}

#[test]
fn random_inputs_test_them() {
    let check = |file: &Path| run(&["check-rules", "toymin", file.to_str().unwrap()]);
    let count = with_model("toymin", |model, _| {
        Ok(RuleSet::parse(model, &complete()).unwrap().rules.len())
    });
    let count = count.unwrap() + 1;
    let file = write_rules("check", &format!("{}\n{FIVE}", complete()));
    let (printed, messages, is_done) = check(&file);
    assert!(is_done, "{messages}");
    assert!(messages.contains(NAMED), "{messages}");
    let passed = format!("{count} rules passed random tests. None is proved.");
    assert!(printed.contains(&passed), "{printed}");

    let wrong = FIVE.replace("$a 2", "$a 3");
    fs::write(&file, format!("{}\n{wrong}", complete())).unwrap();
    let (_, messages, is_done) = check(&file);
    assert!(!is_done && messages.contains("five: "), "{messages}");

    // It does not count as a rule for `or`, which toymin needs.
    let without_or = with_model("toymin", |model, _| {
        let text = complete();
        let mut rules = RuleSet::split(model, &text).unwrap();
        rules.retain(|(_, rule)| rule.name != "or");
        assert_eq!(rules.len(), count - 2);
        let texts: Vec<_> = rules.iter().map(|(text, _)| text.to_string()).collect();
        Ok(texts.join("\n\n"))
    });
    let without_or = without_or.unwrap();
    let swapped = "combine five\n (or $a $b)\n (or $b $a)\n";
    fs::write(&file, format!("{without_or}\n{swapped}")).unwrap();
    let (_, messages, is_done) = check(&file);
    assert!(!is_done && messages.contains("`or`"), "{messages}");
}

/// The proof of a `rewrite` with the same text never counts for a `combine`, or the other
/// way round.
#[test]
fn a_stored_proof_belongs_to_one_kind() {
    let rewrite = FIVE.replace("combine", "rewrite");
    let file = write_rules("proofs", FIVE);
    let mut hashes = vec![];
    for text in [FIVE, &rewrite, FIVE] {
        fs::write(&file, text).unwrap();
        let (printed, messages, is_done) = prove(&file);
        assert!(is_done, "{printed}{messages}");
        assert!(printed.contains("): proved with bits"), "{printed}");
        assert!(
            printed.contains(" 0 of the proofs were stored before"),
            "{printed}"
        );
        let [entry] = &stored(&file).entries[..] else {
            panic!("one rule has one proof");
        };
        let is_proved = matches!(
            entry.answer,
            Answer::Proved {
                stack_pointer: None,
                ..
            }
        );
        assert!(is_proved && entry.name == "five", "{entry:?}");
        hashes.push(entry.hash.clone());

        // Now it is stored, and valid only for this kind.
        let (printed, _, is_done) = prove(&file);
        assert!(
            is_done && printed.contains(" 1 of the proofs were stored before"),
            "{printed}"
        );
        let proofs = stored(&file);
        let other = if text == FIVE { &*rewrite } else { FIVE };
        with_model("toymin", |model, _| {
            let versions = cli::versions(model)?;
            let allowed = Allowed {
                hand_written: true,
                unproved: false,
            };
            let allow = |text: &str| {
                let mut set = RuleSet::parse(model, text).unwrap();
                proofs.allow(model, &versions, &mut set, allowed)
            };
            assert!(allow(text).is_ok());
            let error = allow(other).unwrap_err();
            assert_eq!(error, "five: the rule has changed since its proof");
            Ok(())
        })
        .unwrap();
    }
    assert!(hashes[0] == hashes[2] && hashes[0] != hashes[1]);

    let wrong = FIVE.replace("$a 2", "$a 3");
    fs::write(&file, wrong).unwrap();
    let (printed, _, is_done) = prove(&file);
    assert!(!is_done, "{printed}");
    assert!(matches!(stored(&file).entries[0].answer, Answer::Wrong));
}

/// They would look like hand-written rules that a run did not find.
#[test]
fn a_breakdown_compares_with_none() {
    let runs = folder("breakdown");
    with_model("toymin", |model, _| {
        let settings = Settings::new(Duration::from_secs(60));
        drop(Run::start(model, &runs, "run", settings).unwrap());
        Ok(())
    })
    .unwrap();
    let file = write_rules("breakdown-rules", &format!("{}\n{FIVE}", complete()));
    let breakdown = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_vb"));
        let file = file.to_str().unwrap();
        command.args(["breakdown", "run", "--hand-written", file]);
        command.env("VB_RUNS", &runs).output().unwrap()
    };
    let output = breakdown();
    let messages = String::from_utf8(output.stderr).unwrap();
    assert!(!output.status.success() && output.stdout.is_empty());
    let expected = format!("the hand-written rules: {REFUSED}");
    assert!(messages.contains(&expected), "{messages}");
    fs::write(&file, complete()).unwrap();
    assert!(breakdown().status.success());
}
