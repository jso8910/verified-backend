//! What a file with steps can do wrong. Each test says which check notices it.
use std::{fs, path::Path};

use prover::{Answer as Said, Method, StepSettings};
use rules::{
    RuleSet,
    stack_pointer::{StackPointer, is_open},
    test::About,
};
use toy_isas::{toymin, toymixed};

use super::*;
use crate::{
    Allowed, Answer, Entry, Origin, ProofFile, Task, Versions, Way, prove, prove_with, rule_hash,
    store_contradictions,
};

const RULES: &str = "\
rewrite remu
  (remu $a $b)
  (sub $a (mul (divu $a $b) $b))

rewrite zero
  (sub $a $a)
  0
";

/// An agent has chosen no method for the fact. Bits have no answer.
const REMU: &str = "proof remu
  fact division $x $y ; a comment
    if (ne $y 0)
    (eq $x (add (mul (divu $x $y) $y)
      (remu $x $y)))
  use division $a $b
";

/// The same in a file.
const STORED: &str = "  fact division $x $y
    if (ne $y 0)
    (eq $x (add (mul (divu $x $y) $y) (remu $x $y)))
    with whole-numbers
  use division $a $b
";

/// For a proof that has to fail, and for bits, which leave the fact open.
const SHORT: Duration = Duration::from_secs(2);
const LIMIT: Duration = Duration::from_secs(60);

const IN_STEPS: Answer = Answer::Proved {
    way: Way::InSteps,
    stack_pointer: None,
};

const HAND_WRITTEN: Allowed = Allowed {
    hand_written: true,
    unproved: false,
};

fn with<T>(work: impl FnOnce(&TargetModel) -> T) -> T {
    let (machine, abi) = (toymin::machine(), toymin::abi());
    work(&TargetModel::derive(&machine, &abi).unwrap())
}

/// Without the built-in fact about division.
const ALONE: StepSettings = StepSettings {
    has_built_in_fact: false,
    fact_limits: 3,
};

/// Proves a rule with these steps, [`ALONE`].
fn entry(model: &TargetModel, rule: &Rule, proof: &str, limit: Duration) -> Entry {
    let proof = &steps::proofs(model, proof).unwrap()[0];
    let decided = prover::decide_in_steps(model, rule, proof, ALONE, limit);
    let (decision, facts) = decided.unwrap();
    let steps = Steps::new(model, rule, proof, &facts).unwrap();
    Entry {
        name: rule.name.clone(),
        hash: rule_hash(model, rule, Some(&steps)).unwrap(),
        answer: Answer::new(&Ok(decision), Some(&steps)).unwrap(),
        steps: Some(steps),
        contradicted: false,
        origin: Origin::HandWritten,
    }
}

/// The rules of [`RULES`], the first one in steps. Proves only what can need no time.
fn stored(model: &TargetModel) -> (RuleSet, ProofFile) {
    let set = RuleSet::parse(model, RULES).unwrap();
    let proof = REMU.replace("  use", "    with whole-numbers\n  use");
    let zero = Entry {
        name: "zero".into(),
        hash: rule_hash(model, &set.rules[1], None).unwrap(),
        answer: Answer::Proved {
            way: Way::Alone(Method::Bits),
            stack_pointer: None,
        },
        steps: None,
        contradicted: false,
        origin: Origin::HandWritten,
    };
    let file = ProofFile {
        versions: Versions::new(model, "toy-isas").unwrap(),
        entries: vec![entry(model, &set.rules[0], &proof, LIMIT), zero],
    };
    (set, file)
}

/// The file with other steps for the first rule. With a new hash, somebody has done
/// everything to make them count.
fn changed(model: &TargetModel, set: &RuleSet, file: &ProofFile, steps: &str) -> [ProofFile; 2] {
    let mut old_hash = file.clone();
    old_hash.entries[0].steps = Some(Steps(steps.into()));
    let mut new_hash = old_hash.clone();
    let steps = new_hash.entries[0].steps.as_ref();
    new_hash.entries[0].hash = rule_hash(model, &set.rules[0], steps).unwrap();
    [old_hash, new_hash]
}

fn allow(model: &TargetModel, set: &RuleSet, file: &ProofFile) -> Result<String, String> {
    let versions = Versions::new(model, "toy-isas").unwrap();
    file.allow(model, &versions, &mut set.clone(), HAND_WRITTEN)
}

/// What `vb prove` does, without the built-in fact. Also gives the files that were saved
/// before the end, and the rules that were asked.
fn repeat(
    model: &TargetModel,
    set: &RuleSet,
    old: &ProofFile,
    again: bool,
    ask: impl Fn(&Rule, Option<&Steps>) -> Result<Decision, String>,
) -> (Result<ProofFile, String>, Vec<ProofFile>, Vec<String>) {
    let task = Task {
        set,
        old: Some(old),
        again,
        origin: &Origin::HandWritten,
        limit: LIMIT,
    };
    let (mut saved, mut asked) = (vec![], vec![]);
    let save_now = |file: &ProofFile| {
        saved.push(file.clone());
        Ok(())
    };
    let versions = Versions::new(model, "toy-isas").unwrap();
    let result = prove_with(model, versions, task, ask, save_now, |proved| {
        if proved.decision.is_some() {
            asked.push(proved.rule.name.clone());
        }
    });
    (result, saved, asked)
}

/// Asks the prover, without the built-in fact.
fn really<'m>(
    model: &'m TargetModel,
    limit: Duration,
) -> impl Fn(&Rule, Option<&Steps>) -> Result<Decision, String> + 'm {
    move |rule, steps| match steps {
        Some(steps) => steps.repeat(model, rule, ALONE, limit),
        None => prover::decide_each(model, rule, None, limit),
    }
}

#[test]
fn a_proof_in_steps_is_saved_and_repeated() {
    with(|model| {
        let (set, file) = stored(model);
        // Nobody chose a method, and the file has the one that worked.
        let first = entry(model, &set.rules[0], REMU, SHORT);
        assert_eq!(first, file.entries[0]);
        assert_eq!(first.answer, IN_STEPS);
        assert_eq!(first.steps, Some(Steps(STORED.into())));

        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/tests/proofs");
        fs::create_dir_all(folder).unwrap();
        let path = Path::new(folder).join("steps.proofs");
        file.save(&path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        let hash = &first.hash;
        let lines = format!("\nremu {hash} proved steps hand-written\n{STORED}zero ");
        assert!(text.contains(&lines), "{text}");
        let read = ProofFile::read(&text).unwrap();
        assert_eq!(read, file);
        assert!(allow(model, &set, &read).is_ok());

        // Nothing has changed, so nobody is asked.
        let nobody = |_: &Rule, _: Option<&Steps>| panic!("nobody asks");
        let (same, _, asked) = repeat(model, &set, &read, false, nobody);
        assert_eq!((same.unwrap(), asked.len()), (read.clone(), 0));
        let (same, _, asked) = repeat(model, &set, &read, true, really(model, LIMIT));
        assert_eq!(same.unwrap().to_string(), text);
        assert_eq!(asked, ["remu", "zero"]);
        // Another version of the prover repeats it with the same steps.
        let mut older = read.clone();
        older.versions.prover = "0".repeat(64);
        assert!(allow(model, &set, &older).is_err());
        let (new, _, asked) = repeat(model, &set, &older, false, really(model, LIMIT));
        assert_eq!(new.unwrap().to_string(), text);
        assert_eq!(asked.len(), 2);
    });
}

/// The hash covers the steps.
#[test]
fn changed_steps_do_not_count() {
    with(|model| {
        let (set, file) = stored(model);
        for steps in [
            STORED.replace("(ne $y 0)", "(ne $y 1)"),
            STORED.replace("    if (ne $y 0)\n", ""),
            STORED.replace("division", "other"),
            STORED.replace("use division $a $b", "use division $b $a"),
            STORED.replace("  use division $a $b\n", ""),
            STORED.replace("whole-numbers", "bits"),
            format!("{STORED}  unknown $q $a\n"),
        ] {
            assert_ne!(steps, STORED);
            // Everything else about them is right.
            let [old_hash, new_hash] = changed(model, &set, &file, &steps);
            assert!(allow(model, &set, &new_hash).is_ok(), "{steps}");
            let read = ProofFile::read(&old_hash.to_string()).unwrap();
            let error = allow(model, &set, &read).unwrap_err();
            assert_eq!(
                error,
                "remu: the rule or its steps have changed since its proof"
            );
        }
        // A changed rule, with the same steps.
        let other = RULES.replace("(mul (divu $a $b) $b)", "(mul $b (divu $a $b))");
        let other = RuleSet::parse(model, &other).unwrap();
        assert!(allow(model, &other, &file).is_err());
        // The hash of a rule alone is another one than with steps.
        let alone = rule_hash(model, &set.rules[0], None).unwrap();
        assert_ne!(alone, file.entries[0].hash);
    });
}

/// The old steps are tried, and no old answer counts.
#[test]
fn a_changed_rule_tries_its_old_steps() {
    with(|model| {
        let (_, file) = stored(model);
        let with_rule = |old: &str, new: &str| {
            assert!(RULES.contains(old), "{old}");
            RuleSet::parse(model, &RULES.replacen(old, new, 1)).unwrap()
        };
        let line = |new: &ProofFile| {
            let remu = &new.entries[0];
            assert_eq!(remu.steps, file.entries[0].steps);
            (remu.answer, remu.contradicted)
        };
        let right = with_rule("(mul (divu $a $b) $b)", "(mul $b (divu $a $b))");
        let expected = rule_hash(model, &right.rules[0], file.entries[0].steps.as_ref()).unwrap();
        assert_ne!(expected, file.entries[0].hash);
        let steps_used = |rule: &Rule, steps: Option<&Steps>| {
            assert_eq!(steps.is_some(), rule.name == "remu");
            really(model, LIMIT)(rule, steps)
        };
        let (new, saved, asked) = repeat(model, &right, &file, false, steps_used);
        let new = new.unwrap();
        assert_eq!((line(&new), saved.len()), ((IN_STEPS, false), 0));
        assert_eq!(new.entries[0].hash, expected);
        // The other one has not changed.
        assert_eq!(asked, ["remu"]);
        assert!(allow(model, &right, &new).is_ok());

        // Without an answer, the old one is gone.
        let late = |rule: &Rule, steps: Option<&Steps>| {
            let mut decision = really(model, LIMIT)(rule, steps)?;
            decision.answer = Said::Unknown("time".into());
            Ok(decision)
        };
        let new = repeat(model, &right, &file, false, late).0.unwrap();
        assert_eq!(line(&new), (Answer::Unknown, false));
        assert!(allow(model, &right, &new).is_err());

        // A wrong rule is wrong with the best steps, and that contradicts nothing.
        let wrong = with_rule("(sub $a (mul", "(add $a (mul");
        let (new, saved, _) = repeat(model, &wrong, &file, false, really(model, LIMIT));
        assert_eq!(
            (line(&new.unwrap()), saved.len()),
            ((Answer::Wrong, false), 0)
        );

        // The steps name `$b`, which is gone. The other rules are asked all the same.
        let other = with_rule(
            "(remu $a $b)\n  (sub $a (mul (divu $a $b) $b))",
            "(remu $a 1)\n  0",
        );
        let (new, _, asked) = repeat(model, &other, &file, true, |rule, steps| {
            let answer = really(model, LIMIT)(rule, steps);
            if steps.is_some() {
                let error = answer.as_ref().unwrap_err();
                assert!(error.contains("no value `$b`"), "{error}");
            }
            answer
        });
        let new = new.unwrap();
        assert_eq!((line(&new), asked.len()), ((Answer::Error, false), 2));
        assert_eq!(ProofFile::read(&new.to_string()), Ok(new.clone()));
        assert!(allow(model, &other, &new).is_err());
        // They wait there until the rule has it again.
        let set = RuleSet::parse(model, RULES).unwrap();
        let (again, ..) = repeat(model, &set, &new, false, really(model, LIMIT));
        assert_eq!(again, Ok(file.clone()));
    });
}

/// These have the right hash, so that only the check of the steps themselves notices them.
#[test]
fn steps_that_mean_nothing_do_not_count() {
    with(|model| {
        let (set, file) = stored(model);
        let mut in_files = 0;
        for (steps, expected) in [
            // Of another rule.
            (
                STORED.replace("$a $b\n", "$a $other\n"),
                "no value `$other`",
            ),
            (
                format!("{STORED}  proof zero\n    1\n"),
                "zero: expected a word",
            ),
            (
                format!("{STORED}proof zero\n  use division $a $a\n"),
                "no fact `division`",
            ),
            (
                format!("{STORED}proof zero\n  fact one\n    1\n    with bits\n"),
                "not for one rule",
            ),
            ("  use division $a $b\n".into(), "no fact `division`"),
            (STORED.replace("  use", "  help"), "`help` is no step"),
            (
                STORED.replace("    with whole-numbers\n", ""),
                "how it is proved",
            ),
            (STORED.replace("whole-numbers", "magic"), "`whole-numbers`"),
            // The same steps in another notation.
            (STORED.replace("  use", "  use "), "not as `vb prove`"),
            (
                STORED.replace("$a $b\n", "$a $b ; why\n"),
                "not as `vb prove`",
            ),
            (
                STORED.replace("(ne $y 0)", "(ne $y 0x0)"),
                "not as `vb prove`",
            ),
            (format!("{STORED}\n"), "not as `vb prove`"),
            (String::new(), "no steps"),
        ] {
            let [_, new_hash] = changed(model, &set, &file, &steps);
            let error = allow(model, &set, &new_hash).unwrap_err();
            assert!(error.contains(expected), "{steps}{error}");
            // The other steps cannot be in a file.
            if ProofFile::read(&new_hash.to_string()).as_ref() != Ok(&new_hash) {
                continue;
            }
            in_files += 1;
            // The prover says it too, and all rules are asked.
            let (new, _, asked) = repeat(model, &set, &new_hash, true, really(model, LIMIT));
            let mut without_proof = new_hash.clone();
            without_proof.entries[0].answer = Answer::Error;
            assert_eq!(new, Ok(without_proof));
            assert_eq!(asked.len(), 2);
        }
        assert!(in_files >= 8, "{in_files}");
    });
}

/// The reader notices what the lines alone show, and the hash the rest.
#[test]
fn a_damaged_file_with_steps_does_not_count() {
    with(|model| {
        let (set, file) = stored(model);
        let text = file.to_string();
        for (old, new, expected) in [
            ("proved steps", "proved bits", "does not say so"),
            ("proved bits", "proved steps", "are missing"),
            (STORED, "", "are missing"),
            ("proved steps", "proved step", "no way to prove a rule"),
            ("  use", "use", "no answer of the prover"),
            ("  use", "\tuse", "no answer of the prover"),
            ("  use", "\n  use", "is not the entry"),
            ("\nremu", "\n  use f\nremu", "steps without a rule"),
            (
                "  use division $a $b\n",
                "  use division $a $b\r\n",
                "not as",
            ),
        ] {
            assert!(text.contains(old), "{old}");
            let error = ProofFile::read(&text.replacen(old, new, 1)).unwrap_err();
            assert!(error.contains(expected), "{new}: {error}");
        }
        // Cut off after each character.
        let alone = RuleSet {
            rules: vec![set.rules[0].clone()],
        };
        let whole = text.find("zero ").unwrap();
        for end in (0..text.len()).filter(|end| *end != whole) {
            let read = ProofFile::read(&text[..end]);
            let counts = read.is_ok_and(|file| allow(model, &alone, &file).is_ok());
            assert!(!counts, "{}", &text[..end]);
        }
        let read = ProofFile::read(&text[..whole]).unwrap();
        assert!(allow(model, &alone, &read).is_ok());
        // A version that knows no steps has only these words, and refuses any other.
        let words = Method::WORDS.map(|(_, word)| word);
        assert_eq!(words, ["bits", "whole-numbers"]);
    });
}

/// If somebody writes steps and their hash by hand, only a repetition can notice it.
#[test]
fn a_repetition_proves_the_steps_again() {
    with(|model| {
        let (set, file) = stored(model);
        // The fact is wrong.
        let steps = STORED.replace("(remu $x $y))", "$y)");
        assert_ne!(steps, STORED);
        let [_, new_hash] = changed(model, &set, &file, &steps);
        assert!(allow(model, &set, &new_hash).is_ok());
        // What `vb prove` calls, with the built-in fact. That does not help a wrong one.
        let versions = Versions::new(model, "toy-isas").unwrap();
        let task = Task {
            set: &set,
            old: Some(&new_hash),
            again: true,
            origin: &Origin::HandWritten,
            limit: LIMIT,
        };
        let new = prove(model, versions.clone(), task, |_| Ok(()), |_| {}).unwrap();
        let mut without_proof = new_hash.clone();
        without_proof.entries[0].answer = Answer::Unknown;
        assert_eq!(new, without_proof);
        // The right steps work there too.
        let task = Task {
            old: Some(&file),
            ..task
        };
        let new = prove(model, versions, task, |_| Ok(()), |_| {});
        assert_eq!(new.unwrap(), file);
    });
}

/// The proofs are forgotten, also of the rules before and after it. The steps are not.
#[test]
fn a_missing_answer_forgets_every_proof_and_no_steps() {
    with(|model| {
        let (_, mut file) = stored(model);
        let plain = "rewrite plain\n  (add $a $b)\n  (add $b $a)\n\n";
        let set = RuleSet::parse(model, &format!("{plain}{RULES}")).unwrap();
        let first = Entry {
            name: "plain".into(),
            hash: rule_hash(model, &set.rules[0], None).unwrap(),
            ..file.entries[1].clone()
        };
        file.entries.insert(0, first);
        assert_eq!(allow(model, &set, &file).map(|_| ()), Ok(()));
        for (answer, word) in [
            (Said::Unknown("time".into()), "unknown"),
            (Said::Unsupported("text".into()), "unsupported"),
            // Not a contradiction for another version.
            (Said::Wrong("example".into()), "wrong"),
        ] {
            let late = |rule: &Rule, _: Option<&Steps>| {
                let mut decision = prover::decide_each(model, rule, None, LIMIT)?;
                decision.answer = answer.clone();
                Ok(decision)
            };
            let mut old = file.clone();
            if word == "wrong" {
                old.versions.prover = "0".repeat(64);
            }
            let (new, saved, asked) = repeat(model, &set, &old, true, late);
            let new = new.unwrap();
            assert_eq!(
                (saved.len(), &asked[..]),
                (0, &["plain", "remu", "zero"].map(String::from)[..])
            );
            for (old, new) in file.entries.iter().zip(&new.entries) {
                assert_eq!(new.answer.word(), word);
                assert_eq!((&new.steps, &new.hash), (&old.steps, &old.hash));
            }
            let text = new.to_string();
            let line = format!(
                "remu {} {word} hand-written\n{STORED}zero ",
                file.entries[1].hash
            );
            assert!(text.contains(&line), "{text}");
            let new = ProofFile::read(&text).unwrap();
            let error = allow(model, &set, &new).unwrap_err();
            assert_eq!(
                error,
                format!("plain, remu, zero: the stored answer is `{word}`")
            );
            // The next run tries them again.
            if word != "wrong" {
                let (again, ..) = repeat(model, &set, &new, false, really(model, LIMIT));
                assert_eq!(again, Ok(file.clone()));
            }
        }
    });
}

#[test]
fn a_contradiction_keeps_the_steps() {
    with(|model| {
        let (set, file) = stored(model);
        let mut expected = file.clone();
        expected.entries[0].answer = Answer::Wrong;
        expected.entries[0].contradicted = true;
        let text = expected.to_string();
        assert!(text.contains(&format!(" wrong contradicted hand-written\n{STORED}")));
        assert_eq!(ProofFile::read(&text), Ok(expected.clone()));

        let wrong = |rule: &Rule, steps: Option<&Steps>| {
            let mut decision = really(model, LIMIT)(rule, steps)?;
            if steps.is_some() {
                decision.answer = Said::Wrong("example".into());
            }
            Ok(decision)
        };
        let (result, saved, _) = repeat(model, &set, &file, true, wrong);
        assert_eq!(saved, std::slice::from_ref(&expected));
        assert_eq!(result, Ok(expected.clone()));
        assert!(allow(model, &set, &expected).is_err());
        // It stays, also if the proof works again.
        let (again, ..) = repeat(model, &set, &expected, false, really(model, LIMIT));
        assert_eq!(again, Ok(expected.clone()));

        // A run that finds it does not know the steps.
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/tests/proofs");
        fs::create_dir_all(folder).unwrap();
        let path = Path::new(folder).join("wrong_steps.proofs");
        fs::write(path.with_extension("rules"), RULES).unwrap();
        file.save(&path).unwrap();
        let all = [(set.rules[0].clone(), About::Rule)];
        let missing = store_contradictions(&path, model, &all).unwrap();
        assert!(missing.is_empty(), "{missing:?}");
        assert_eq!(fs::read_to_string(&path).unwrap(), text);

        // The same rule under another name and without steps is marked too, from either.
        let mut again = set.rules[0].clone();
        again.name = "again".into();
        let mut both = file.clone();
        both.entries.push(Entry {
            name: "again".into(),
            hash: rule_hash(model, &again, None).unwrap(),
            answer: Answer::Proved {
                way: Way::Alone(Method::WholeNumbers),
                stack_pointer: None,
            },
            steps: None,
            ..file.entries[0].clone()
        });
        for rule in [&set.rules[0], &again] {
            both.save(&path).unwrap();
            store_contradictions(&path, model, &[(rule.clone(), About::Rule)]).unwrap();
            let read = ProofFile::read(&fs::read_to_string(&path).unwrap()).unwrap();
            let entries = read.entries.iter();
            let answers: Vec<_> = entries.map(|e| (e.answer, e.contradicted)).collect();
            let wrong = (Answer::Wrong, true);
            assert_eq!(answers, [wrong, (file.entries[1].answer, false), wrong]);
            assert_eq!(read.entries[0].steps, file.entries[0].steps);
        }
    });
}

/// The question about the stack pointer gets the steps too, and the line has one word.
#[test]
fn the_stack_pointer_with_steps() {
    let rule = "\
select may
  (add sp #c) -> sp
  if c == 32
  ADDI rd=sp rs1=sp imm=16
  ADDI rd=sp rs1=sp imm=16
";
    let proof = "proof may
  fact same $x
    (eq $x $x)
    with bits
  use same sp
";
    let (machine, abi) = (toymixed::machine(), toymixed::abi());
    let model = &TargetModel::derive(&machine, &abi).unwrap();
    let set = RuleSet::parse(model, rule).unwrap();
    let entry = entry(model, &set.rules[0], proof, LIMIT);
    let expected = Answer::Proved {
        way: Way::InSteps,
        stack_pointer: Some(StackPointer::May),
    };
    assert_eq!(entry.answer, expected);
    let file = ProofFile {
        versions: Versions::new(model, "toy-isas").unwrap(),
        entries: vec![entry],
    };
    let text = file.to_string();
    assert!(text.contains(" proved steps sp hand-written\n  fact same"));
    let read = ProofFile::read(&text).unwrap();
    assert_eq!(read, file);
    let versions = Versions::new(model, "toy-isas").unwrap();
    let mut marked = set.clone();
    read.allow(model, &versions, &mut marked, HAND_WRITTEN)
        .unwrap();
    assert_eq!(marked.rules[0].moves_sp, Some(StackPointer::May));
}

/// Steps never keep the random inputs away from a rule.
#[test]
fn a_wrong_rule_with_steps_is_wrong() {
    with(|model| {
        let rules = RULES.replace("(sub $a (mul", "(add $a (mul");
        let set = RuleSet::parse(model, &rules).unwrap();
        let proof = &steps::proofs(model, REMU).unwrap()[0];
        let decided =
            prover::decide_in_steps(model, &set.rules[0], proof, StepSettings::default(), LIMIT);
        let (decision, facts) = decided.unwrap();
        assert!(matches!(decision.answer, Said::Wrong(_)), "{decision:?}");
        assert!(decision.tested.is_err() && facts.is_empty());
    });
}

/// With steps that say nothing, a rule gets both answers that it gets alone. That includes one
/// whose result must not be in the stack pointer.
#[test]
fn steps_that_say_nothing_change_no_answer() {
    let (machine, abi) = (toymixed::machine(), toymixed::abi());
    let model = &TargetModel::derive(&machine, &abi).unwrap();
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/unproved-rules/toymixed.rules"
    );
    let mut set = RuleSet::parse(model, &fs::read_to_string(path).unwrap()).unwrap();
    // The others have only one question.
    set.rules.retain(|rule| is_open(model, rule).unwrap());
    let mut not_sp = vec![];
    for rule in &set.rules {
        let name = &rule.name;
        let same = "  fact same $x\n    (eq $x $x)\n    with bits\n  use same 1\n";
        let ours = entry(model, rule, &format!("proof {name}\n{same}"), LIMIT);
        assert_eq!(ours.steps, Some(Steps(same.into())));
        let alone = prover::decide_each(model, rule, None, LIMIT);
        let expected = match Answer::new(&alone, None).unwrap() {
            Answer::Proved { stack_pointer, .. } => Answer::Proved {
                way: Way::InSteps,
                stack_pointer,
            },
            answer => answer,
        };
        assert_eq!(ours.answer, expected, "{name}");
        if let Answer::Proved {
            stack_pointer: Some(StackPointer::MustNot),
            ..
        } = ours.answer
        {
            let file = ProofFile {
                versions: Versions::new(model, "toy-isas").unwrap(),
                entries: vec![ours],
            };
            let text = file.to_string();
            assert!(text.contains(" proved steps not-sp hand-written\n  fact same"));
            assert_eq!(ProofFile::read(&text), Ok(file));
            not_sp.push(&**name);
        }
    }
    assert!(not_sp.contains(&"select_eq_zero"), "{not_sp:?}");
}

/// Nothing makes such a file, but nothing may believe it either.
#[test]
fn a_line_and_its_steps_must_fit_together() {
    with(|model| {
        let (set, file) = stored(model);
        let mut missing = file.clone();
        missing.entries[0].steps = None;
        missing.entries[0].hash = rule_hash(model, &set.rules[0], None).unwrap();
        let mut hidden = file.clone();
        hidden.entries[0].answer = file.entries[1].answer;
        for (file, expected) in [(missing, "are missing"), (hidden, "does not say so")] {
            let error = allow(model, &set, &file).unwrap_err();
            assert!(error.contains(expected), "{error}");
            let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/tests/no.proofs");
            // An earlier run with a mistake can have saved it.
            let _ = fs::remove_file(path);
            let error = file.save(Path::new(path)).unwrap_err().to_string();
            assert!(error.contains(expected), "{error}");
            assert!(!Path::new(path).exists());
        }
    });
}

#[test]
fn the_steps_of_a_rule_that_is_gone_are_named() {
    with(|model| {
        let (set, file) = stored(model);
        assert_eq!(file.lost_steps(&set).count(), 0);
        let renamed = RULES.replace("rewrite remu", "rewrite other");
        let renamed = RuleSet::parse(model, &renamed).unwrap();
        let lost: Vec<_> = file.lost_steps(&renamed).collect();
        let [(entry, steps)] = &lost[..] else {
            panic!("only one rule has steps: {lost:?}");
        };
        assert_eq!((&*entry.name, &*steps.to_string()), ("remu", STORED));
        let (new, ..) = repeat(model, &renamed, &file, false, really(model, LIMIT));
        assert!(
            new.unwrap()
                .entries
                .iter()
                .all(|entry| entry.steps.is_none())
        );
    });
}
