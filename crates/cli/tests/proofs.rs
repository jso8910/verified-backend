//! The proofs beside the rule files belong to these rules, these specifications and this
//! prover.
use std::{
    fs,
    io::{Write, stderr},
    path::Path,
    process::Command,
    time::Duration,
};

use cli::{
    rule_files::{self, proofs_of},
    targets,
    unseen::PUBLIC,
    versions, with_model,
};
use proofs::{Allowed, Answer, Entry, Origin, ProofFile, Steps, Task, prove, rule_hash};
use rules::{RuleSet, steps};

#[path = "../../../tests/hand_written.rs"]
mod hand_written;

/// The rules that nobody could prove so far. `docs/prover.md` says why ("Results").
const NOT_PROVED: [(&str, &str); 1] = [("or1k", "clmul")];

/// What is wrong with the answers about an ISA's rules. Each rule must be proved, and those
/// that are not must be exactly the known ones, with the answer `unknown`.
fn unexpected(isa: &str, result: Result<String, String>) -> Option<String> {
    let known = NOT_PROVED.iter().filter(|(of, _)| *of == isa);
    let known: Vec<_> = known.map(|(_, rule)| *rule).collect();
    let names = known.join(", ");
    match (result, &known[..]) {
        (Ok(_), []) => None,
        (Ok(_), _) => Some(format!(
            "these rules are proved now, so take them out of the list: {names}"
        )),
        (Err(error), [_, ..]) if error == format!("{names}: the stored answer is `unknown`") => {
            None
        }
        (Err(error), _) => Some(error),
    }
}

/// The rules and the proofs of an ISA.
fn read(isa: &str) -> (String, ProofFile) {
    let path = hand_written::rule_file(isa);
    let proofs = rule_files::read_proofs(&PUBLIC, &path).unwrap();
    let proofs = proofs.unwrap_or_else(|| panic!("{isa} has no file with proofs"));
    (PUBLIC.read(&path).unwrap(), proofs)
}

/// The rules about which the solver gave two opposite answers. Then the prover or the solver
/// has a mistake, although `vb generate` still accepts a rule whose proof stays.
fn contradicted(file: &ProofFile) -> Option<String> {
    let entries = file.entries.iter().filter(|entry| entry.contradicted);
    let names: Vec<_> = entries.map(|entry| &*entry.name).collect();
    (!names.is_empty()).then(|| names.join(", "))
}

/// What is wrong with the stored proofs of an ISA. First, whether the prover, the
/// specification, the ABI or Z3 has changed, and then everything about single rules.
fn problems(isa: &str) -> (Option<String>, Option<String>) {
    let (rules, file) = read(isa);
    with_model(isa, |model, _| {
        let outdated = file.versions.difference(&versions(model)?);
        let mut set = RuleSet::parse(model, &rules).unwrap();
        let allowed = Allowed {
            hand_written: true,
            unproved: false,
        };
        let result = file.allow(model, &file.versions, &mut set, allowed);
        Ok((outdated, unexpected(isa, result)))
    })
    .unwrap()
}

#[test]
fn only_the_known_rules_may_lack_a_proof() {
    let error = |text: &str| Err(text.to_owned());
    let known = "clmul: the stored answer is `unknown`";
    assert_eq!(unexpected("or1k", error(known)), None);
    assert_eq!(unexpected("toymin", Ok(String::new())), None);
    // It is proved, or has another answer. Another rule or another ISA has a problem.
    for (isa, result) in [
        ("or1k", Ok(String::new())),
        ("or1k", error("clmul: the stored answer is `wrong`")),
        ("or1k", error("clmul: the rule has changed since its proof")),
        ("or1k", error("clmul, rem: the stored answer is `unknown`")),
        ("or1k", error("rem: the stored answer is `unknown`")),
        (
            "or1k",
            error(&format!("add: the stored answer is `error`\n{known}")),
        ),
        ("toymin", error(known)),
    ] {
        assert!(
            unexpected(isa, result.clone()).is_some(),
            "{isa}: {result:?}"
        );
    }
}

#[test]
fn a_contradiction_in_a_file_is_found() {
    let entry = |name: &str, contradicted| Entry {
        name: name.into(),
        hash: String::new(),
        answer: Answer::Wrong,
        origin: Origin::HandWritten,
        steps: None,
        contradicted,
    };
    let file = |entries| ProofFile {
        versions: with_model("toymin", |model, _| versions(model)).unwrap(),
        entries,
    };
    assert_eq!(contradicted(&file(vec![entry("add", false)])), None);
    let entries = vec![entry("add", true), entry("or", false), entry("sub", true)];
    assert_eq!(contradicted(&file(entries)).unwrap(), "add, sub");
}

/// A changed rule needs a new proof at once. If only the prover or a specification has
/// changed, this test says so and passes, and the next one fails before a merge.
#[test]
fn every_rule_has_its_proof() {
    let mut errors = vec![];
    for (machine, _) in targets() {
        let isa = &machine.name;
        let (outdated, error) = problems(isa);
        if let Some(what) = outdated {
            // `eprintln!` shows nothing if a test passes.
            let _ = writeln!(
                stderr(),
                "The stored proofs of {isa} are out of date: {what}. `vb prove` must run again \
                 before the merge."
            );
        }
        errors.extend(error.map(|error| format!("{isa}: {error}")));
        let contradicted = contradicted(&read(isa).1);
        errors.extend(contradicted.map(|names| format!("{isa}: two opposite answers: {names}")));
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

/// For the check before a merge.
#[test]
#[ignore = "runs before each merge, on the state that is merged"]
fn no_proof_is_out_of_date() {
    let outdated = targets().into_iter().filter_map(|(machine, _)| {
        let (outdated, _) = problems(&machine.name);
        outdated.map(|what| format!("{}: {what}", machine.name))
    });
    let outdated: Vec<_> = outdated.collect();
    assert!(outdated.is_empty(), "{}", outdated.join("\n"));
}

/// Repeats a few proofs of each ISA, always the same ones. `vb prove --again` repeats all.
#[test]
fn some_proofs_are_repeated() {
    for (machine, _) in targets() {
        let isa = &machine.name;
        let (rules, file) = read(isa);
        with_model(isa, |model, _| {
            let mut set = RuleSet::parse(model, &rules).unwrap();
            // Fast ones that every ISA has.
            let chosen = ["add", "sub", "shl", "branch_eq"];
            set.rules.retain(|rule| chosen.contains(&&*rule.name));
            assert!(set.rules.len() >= 3, "{isa}: {}", set.rules.len());
            let task = Task {
                set: &set,
                old: Some(&file),
                again: true,
                origin: &Origin::HandWritten,
                limit: Duration::from_secs(60),
            };
            let repeated = prove(
                model,
                versions(model)?,
                task,
                |_| Ok(()),
                |proved| {
                    assert!(proved.decision.is_some());
                },
            );
            for entry in repeated.unwrap().entries {
                assert!(matches!(entry.answer, Answer::Proved { .. }));
                assert!(file.entries.contains(&entry), "{isa}: {}", entry.name);
            }
            Ok(())
        })
        .unwrap();
    }
}

/// `vb prove` with steps in the file: it leaves them alone, repeats them, tries them on a
/// changed rule, and says so if they are lost.
#[test]
fn proofs_with_steps_are_repeated() {
    const RULE: &str = "rewrite remu\n  (remu $a $b)\n  (sub $a (mul (divu $a $b) $b))\n";
    const STEPS: &str = "  fact division $x $y
    if (ne $y 0)
    (eq $x (add (mul (divu $x $y) $y) (remu $x $y)))
    with whole-numbers
  use division $a $b
";
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("proofs-with-steps");
    fs::create_dir_all(&folder).unwrap();
    let rules = folder.join("toymin.rules");
    let path = proofs_of(&rules);
    let file = with_model("toymin", |model, _| {
        let rule = &RuleSet::parse(model, RULE).unwrap().rules[0];
        let proof = &steps::proofs(model, &format!("proof remu\n{STEPS}")).unwrap()[0];
        let limit = Duration::from_secs(60);
        let decided =
            prover::decide_in_steps(model, rule, proof, prover::StepSettings::default(), limit);
        let (decision, facts) = decided.unwrap();
        let steps = Steps::new(model, rule, proof, &facts).unwrap();
        let entry = Entry {
            name: "remu".into(),
            hash: rule_hash(model, rule, Some(&steps)).unwrap(),
            answer: Answer::new(&Ok(decision), Some(&steps)).unwrap(),
            steps: Some(steps),
            contradicted: false,
            origin: Origin::HandWritten,
        };
        Ok(ProofFile {
            versions: versions(model)?,
            entries: vec![entry],
        })
    });
    file.unwrap().save(&path).unwrap();
    let text = fs::read_to_string(&path).unwrap();

    let vb_prove = |rule: &str, options: &[&str]| {
        fs::write(&rules, rule).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_vb"));
        command.args(["prove", "toymin"]).arg(&rules);
        command.args(["--seconds", "60"]).args(options);
        let output = command.output().unwrap();
        let [printed, messages] =
            [output.stdout, output.stderr].map(|text| String::from_utf8(text).unwrap());
        // Only the rule without `$b` is not proved.
        let is_proved = rule.contains("$b");
        assert_eq!(output.status.success(), is_proved, "{printed}{messages}");
        (printed, fs::read_to_string(&path).unwrap())
    };
    let (printed, same) = vb_prove(RULE, &[]);
    assert!(
        printed.contains(" 1 of the proofs were stored before") && same == text,
        "{printed}{same}"
    );
    let (printed, same) = vb_prove(RULE, &["--again"]);
    assert!(
        printed.contains("): proved") && same == text,
        "{printed}{same}"
    );

    let (printed, new) = vb_prove(
        &RULE.replace("(remu $a $b)", "(remu $b $a)").replace(
            "(sub $a (mul (divu $a $b) $b))",
            "(sub $b (mul (divu $b $a) $a))",
        ),
        &[],
    );
    assert!(printed.contains("): proved") && new != text, "{printed}");
    assert!(
        new.contains(&format!(" proved steps hand-written\n{STEPS}")),
        "{new}"
    );

    let without_b = "rewrite remu\n  (remu $a 1)\n  0\n";
    let (printed, new) = vb_prove(without_b, &[]);
    assert!(
        printed.contains("the stored steps cannot be used: "),
        "{printed}"
    );
    assert!(
        new.contains(&format!(" error hand-written\n{STEPS}")),
        "{new}"
    );

    let (printed, new) = vb_prove(&RULE.replace("rewrite remu", "rewrite other"), &[]);
    let lost = "remu: the rule file has no rule with this name any more";
    assert!(
        printed.contains(lost) && printed.contains(STEPS),
        "{printed}"
    );
    assert!(new.contains("\nother ") && !new.contains("steps"), "{new}");
}
