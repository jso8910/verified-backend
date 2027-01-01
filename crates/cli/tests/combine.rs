//! A rule file with one proved `combine` rule beside the complete hand-written ones: what each
//! command does with it. Nothing may skip it without saying its name.
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    time::Duration,
};

use cli::{rule_files::proofs_of, with_model};
use harness::{Run, Settings};
use proofs::{Allowed, Answer, ProofFile};
use rules::RuleSet;

#[path = "../../../tests/hand_written.rs"]
mod hand_written;

const FIVE: &str = "combine five\n  (mul $a 5)\n  (add (shl $a 2) $a)\n";
const REFUSED: &str = "`combine` rules are not allowed here: five";
const NAMED: &str = "These `combine` rules cover nothing in the work list: five\n";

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

/// What `vb generate` does with these rules for toymin: its messages, and the table with the
/// rules, if there is one.
fn generate(name: &str, file: &Path, options: &[&str]) -> (String, Option<String>) {
    let target = folder(name);
    let [to, from] = [&target, file.parent().unwrap()].map(|path| path.to_str().unwrap());
    let arguments = [&["generate", to, "--rules", from], options, &["toymin"]].concat();
    let (_, messages, is_done) = run(&arguments);
    let table = fs::read_to_string(target.join("VBToymin/Rules.inc")).ok();
    assert_eq!(is_done, table.is_some(), "{messages}");
    assert_eq!(is_done, fs::read_dir(&target).unwrap().count() > 0);
    (messages, table)
}

/// The compiler gets it, but only with a proof like for each other rule.
#[test]
fn a_generated_compiler_has_one() {
    // toymin has no multiplication, so a rule for one has no effect.
    let double = "combine five\n  (shl $a 1)\n  (add $a $a)\n";
    let file = write_rules("generate", &format!("{}\n{double}", complete()));
    let hand_written = ["--allow-hand-written", "--allow-unproved"];
    for options in [&[][..], &hand_written[..1]] {
        let (messages, table) = generate("without-proofs", &file, options);
        assert!(
            table.is_none() && messages.contains("nothing has proved"),
            "{messages}"
        );
    }
    let (messages, table) = generate("unproved", &file, &hand_written);
    assert!(table.unwrap().contains("\"five\""));
    assert!(!messages.contains("five"), "{messages}");

    let (printed, messages, is_done) = prove(&file);
    assert!(is_done, "{printed}{messages}");
    assert_eq!(stored(&file).entries.last().unwrap().name, "five");
    let (_, table) = generate("proved", &file, &hand_written[..1]);
    assert!(table.unwrap().contains("\"five\""));
    // No entry of the work list requires it.
    let required = [&hand_written[..], &["--only-required"]].concat();
    let (_, table) = generate("required", &file, &required);
    assert!(!table.unwrap().contains("\"five\""));

    let wrong = double.replace("(add $a $a)", "(add $a 1)");
    fs::write(&file, format!("{}\n{wrong}", complete())).unwrap();
    let (messages, table) = generate("changed", &file, &hand_written[..1]);
    assert!(
        table.is_none() && messages.contains("five: the rule has changed"),
        "{messages}"
    );
}

/// The legalizer has replaced an operation without a selection rule before `combine` rules
/// apply. So the compiler cannot select one that such a rule makes. `vb check-rules`
/// says so too.
#[test]
fn only_with_operations_that_the_compiler_has() {
    let hand_written = ["--allow-hand-written", "--allow-unproved"];
    let product = "combine product\n  (add (shl $a 2) $a)\n  (mul $a 5)\n";
    let file = write_rules("replaced", &format!("{}\n{product}", complete()));
    let (messages, table) = generate("replaced-result", &file, &hand_written);
    let error = "the rule `product`: its replacement has `mul`, which no selection rule covers";
    assert!(table.is_none() && messages.contains(error), "{messages}");
    let check = || run(&["check-rules", "toymin", file.to_str().unwrap()]);
    let (_, messages, is_done) = check();
    assert!(!is_done && messages.contains(error), "{messages}");

    // A rule that looks for one does no harm.
    fs::write(&file, format!("{}\n{FIVE}", complete())).unwrap();
    let (messages, table) = generate("replaced-pattern", &file, &hand_written);
    let warning = "toymin: the rule `five`: it is never used: LLVM replaces `mul` with";
    assert!(table.is_some() && messages.contains(warning), "{messages}");
    let (_, messages, is_done) = check();
    assert!(is_done, "{messages}");
    let warning = warning.trim_start_matches("toymin: ");
    assert!(messages.contains(warning), "{messages}");
    let (list, ..) = run(&["work-list", "toymin", file.to_str().unwrap()]);
    assert_eq!(list.matches(warning).count(), 1, "{list}");

    // A `rewrite` is enough for both.
    let sign = "combine sign\n  (shrs (shl $a 24) 24)\n  (sext8 $a)\n";
    fs::write(&file, format!("{}\n{sign}", complete())).unwrap();
    let (messages, table) = generate("rewritten", &file, &hand_written);
    assert!(table.is_some() && !messages.contains("sign"), "{messages}");
}

/// Without the `combine` rule, no program could use this selection rule.
#[test]
fn a_rule_for_its_result_is_used() {
    let select = "rewrite carryless\n  (clmul $a 2)\n  (shl $a 1)\n";
    let combine = "combine makes\n  (add $a (add $b $b))\n  (add $a (clmul $b 2))\n";
    let is_unused = [select.to_owned(), format!("{select}\n{combine}")].map(|rules| {
        let file = write_rules("used", &format!("{}\n{rules}", complete()));
        let (list, messages, is_done) = run(&["work-list", "toymin", file.to_str().unwrap()]);
        assert!(is_done, "{messages}");
        list.contains("the rule `carryless`: it is never used: LLVM never makes `clmul`")
    });
    assert_eq!(is_unused, [true, false]);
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

/// A work list without its only warning about the rule `five`, which is the last one.
fn without_five(list: &str) -> String {
    const WHY: &str = "it is never used: LLVM replaces `mul` with";
    if let Ok(mut list) = serde_json::from_str::<serde_json::Value>(list) {
        let warnings = list["warnings"].as_array_mut().unwrap();
        let is_five = |w: &serde_json::Value| w["rule"] == "five";
        if let Some(last) = warnings.pop_if(|last| is_five(last)) {
            assert!(last["text"].as_str().unwrap().starts_with(WHY), "{last}");
        }
        assert!(!warnings.iter().any(is_five));
        return list.to_string();
    }
    let start = format!("  the rule `five`: {WHY}");
    let others = list
        .split_inclusive('\n')
        .filter(|line| !line.starts_with(&start));
    // Without another warning, the heading goes too.
    others.collect::<String>().replace("Warnings:\n\n", "")
}

/// The list is the one of the other rules, in both forms. Only the warning about `five` comes
/// on top, because no rule covers `mul`.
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
        assert_ne!(with.0, without.0);
        assert_eq!(without_five(&with.0), without_five(&without.0));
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
    assert_ne!(mul.0, empty.0);
    assert_eq!(without_five(&mul.0), empty.0);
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
