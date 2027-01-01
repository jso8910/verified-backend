//! A stored proof counts only for exactly what was proved.
use std::{
    env, fs,
    path::Path,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use isa_abi::Abi;
use isa_spec::machine::{Endianness, Machine};
use model::TargetModel;
use proofs::{
    Allowed, Answer, Method, Origin, ProofFile, Task, Versions, Way, contradiction_in, prove,
    rule_hash,
};
use prover::Times;
use rules::{RuleSet, stack_pointer::StackPointer};

#[path = "../../../tests/hand_written.rs"]
mod hand_written;

const LIMIT: Duration = Duration::from_secs(60);
const HAND_WRITTEN: Allowed = Allowed {
    hand_written: true,
    unproved: false,
};
const UNPROVED: Allowed = Allowed {
    hand_written: true,
    unproved: true,
};
const PROVED: Answer = Answer::Proved {
    way: Way::Alone(Method::Bits),
    stack_pointer: None,
};

/// Every part of a rule, and more than one rule.
const RULES: &str = "\
select add
  (add $a $b)
  ADD rd=$dst ra=$a rb=$b

select add_constant
  (add $a #c)
  if c >= -100 && c < 100
  ADDI rd=$dst ra=$a imm=c

rewrite double
  (add $a $a)
  (shl $a 1)
";

fn toymin() -> (Machine, Abi) {
    (toy_isas::toymin::machine(), toy_isas::toymin::abi())
}

fn toymixed() -> (Machine, Abi) {
    (toy_isas::toymixed::machine(), toy_isas::toymixed::abi())
}

/// Calls `action` with the model of a target and what its proofs depend on.
fn with<T>((machine, abi): &(Machine, Abi), action: impl FnOnce(&TargetModel, Versions) -> T) -> T {
    let model = TargetModel::derive(machine, abi).unwrap();
    let versions = Versions::new(&model, "toy-isas").unwrap();
    action(&model, versions)
}

fn parse(model: &TargetModel, text: &str) -> RuleSet {
    RuleSet::parse(model, text).unwrap()
}

/// For [`prove`], where nothing has to be saved before the end.
fn no_contradiction(file: &ProofFile) -> Result<(), String> {
    panic!("a contradiction: {file}")
}

/// Proves all rules, whatever the answers are.
fn prove_all(model: &TargetModel, versions: &Versions, text: &str, limit: Duration) -> ProofFile {
    let task = Task {
        set: &parse(model, text),
        old: None,
        again: false,
        origin: &Origin::HandWritten,
        limit,
    };
    prove(model, versions.clone(), task, no_contradiction, |_| {}).unwrap()
}

fn allow(
    file: &ProofFile,
    model: &TargetModel,
    versions: &Versions,
    text: &str,
    allowed: Allowed,
) -> Result<String, String> {
    file.allow(model, versions, &mut parse(model, text), allowed)
}

#[test]
fn only_the_same_rule_is_proved() {
    with(&toymin(), |model, versions| {
        let file = prove_all(model, &versions, RULES, LIMIT);
        assert!(file.entries.iter().all(|entry| entry.answer == PROVED));
        let check = |text: &str| allow(&file, model, &versions, text, HAND_WRITTEN);
        let note = check(RULES).unwrap();
        assert!(note.starts_with("HAND-WRITTEN") && note.contains("add, add_constant, double"));

        // Comments, spaces, and another way to write the same number.
        let same = RULES.replace("  ADD ", "\n; A comment.\n\tADD   ");
        let same = same.replace("c < 100", "(c <  0x64) ; 100");
        assert_ne!(same, RULES);
        assert!(check(&same).is_ok());
        // The order of the rules says nothing about a proof.
        let parts: Vec<_> = RULES.split("\n\n").collect();
        assert!(check(&[parts[1], parts[0], parts[2]].join("\n\n")).is_ok());

        for (rule, old, new) in [
            ("add", "(add $a $b)", "(add $b $a)"),
            ("add", "(add $a $b)", "(sub $a $b)"),
            ("add", "ADD rd=$dst ra=$a rb=$b", "ADD rd=$dst ra=$b rb=$a"),
            ("add", "ADD rd", "SUB rd"),
            ("add", "ADD rd=$dst ra=$a rb=$b", "ADD rd=$dst ra=$a rb=$a"),
            ("add_constant", "c < 100", "c < 101"),
            ("add_constant", "c < 100", "c <= 100"),
            ("add_constant", "  if c >= -100 && c < 100\n", ""),
            ("add_constant", "imm=c", "imm=c + 1"),
            (
                "add_constant",
                "#c)\n  if c >= -100 && c",
                "#d)\n  if d >= -100 && d",
            ),
            ("double", "(shl $a 1)", "(shl $a 2)"),
            ("double", "(shl $a 1)", "(add $a $a)"),
        ] {
            assert_eq!(RULES.matches(old).count(), 1, "{old}");
            let mut text = RULES.replace(old, new);
            if new.contains("#d") {
                text = text.replace("imm=c", "imm=d");
            }
            let error = check(&text).unwrap_err();
            assert_eq!(
                error,
                format!("{rule}: the rule has changed since its proof")
            );
        }
        let renamed = RULES.replace("select add\n", "select sum\n");
        let error = check(&renamed).unwrap_err();
        assert!(
            error.contains("sum: the file has no entry for the rule"),
            "{error}"
        );
        assert!(
            error.contains("add: the rule file has no such rule"),
            "{error}"
        );

        // A rule of a run that somebody changes by hand is no longer from this run. So it
        // needs the option for that too, and the code names it.
        let mut from_run = file.clone();
        for entry in &mut from_run.entries {
            entry.origin = Origin::Llm("run-1".into());
        }
        let changed = RULES.replace("c < 100", "c < 101");
        let only_unproved = Allowed {
            hand_written: false,
            ..UNPROVED
        };
        let check = |text: &str| allow(&from_run, model, &versions, text, only_unproved);
        assert_eq!(check(RULES), Ok(String::new()));
        assert_eq!(
            check(&changed).unwrap_err(),
            "add_constant: not from a run, so using it needs --allow-hand-written"
        );
        let note = allow(&from_run, model, &versions, &changed, UNPROVED).unwrap();
        let hand_written = note.lines().find(|line| line.starts_with("HAND-WRITTEN"));
        let hand_written = hand_written.unwrap();
        assert!(hand_written.ends_with(": add_constant"), "{note}");

        // All reasons at once.
        let mut other = file.clone();
        other.entries.remove(0);
        other.entries[1].answer = Answer::Unknown;
        let error = allow(&other, model, &versions, RULES, Allowed::default()).unwrap_err();
        for part in [
            "add: the file has no entry for the rule",
            "double: the stored answer is `unknown`",
            "add_constant: not from a run, so using it needs --allow-hand-written",
        ] {
            assert!(error.lines().any(|line| line == part), "{error}");
        }
    });
}

#[test]
fn everything_that_all_rules_share_counts() {
    let known = toymin();
    let file = with(&known, |model, versions| {
        prove_all(model, &versions, RULES, LIMIT)
    });
    let check = |target: &(Machine, Abi)| {
        with(target, |model, versions| {
            allow(&file, model, &versions, RULES, HAND_WRITTEN)
        })
    };
    assert!(check(&known).is_ok());

    type Change = (&'static str, fn(&mut Machine, &mut Abi));
    let changes: [Change; 11] = [
        ("ISA specification", |machine, _| {
            // Another effect of one instruction.
            let instructions = &mut machine.isa.instructions;
            let position = |name| instructions.iter().position(|i| i.name == name).unwrap();
            let [add, sub] = [position("add"), position("sub")];
            instructions[add].effects = instructions[sub].effects.clone();
        }),
        ("ISA specification", |machine, _| {
            machine.strict_alignment = !machine.strict_alignment;
        }),
        ("ISA specification", |machine, _| {
            machine.data_endianness = match machine.data_endianness {
                Endianness::Little => Endianness::Big,
                Endianness::Big => Endianness::Little,
            };
        }),
        ("ISA specification", |machine, _| machine.name.push('2')),
        ("ISA specification", |machine, _| {
            machine.syntax.comment.push('!')
        }),
        ("ABI", |_, abi| abi.stack_alignment *= 2),
        ("ABI", |_, abi| abi.name.push('2')),
        ("ABI", |_, abi| {
            abi.registers.roles[0].aliases.push("other".into());
        }),
        ("ABI", |_, abi| {
            abi.call.arguments.pop();
        }),
        ("ABI", |_, abi| {
            abi.elf.relocations.pop();
        }),
        ("ABI", |_, abi| abi.elf.machine += 1),
    ];
    for (index, (part, change)) in changes.into_iter().enumerate() {
        let (mut machine, mut abi) = known.clone();
        change(&mut machine, &mut abi);
        let error = check(&(machine, abi)).unwrap_err();
        let reason = format!("add, add_constant, double: the {part} has changed since the proof");
        assert_eq!(error, reason, "{index}");
    }

    // The two parts that cannot change while a test runs.
    with(&known, |model, versions| {
        let check = |versions| allow(&file, model, &versions, RULES, HAND_WRITTEN).unwrap_err();
        let mut prover = versions.clone();
        prover.prover = "0".repeat(64);
        assert!(
            check(prover)
                .ends_with("double: the source code of the prover has changed since the proof")
        );
        let mut z3 = versions.clone();
        z3.z3.push('1');
        assert!(check(z3).ends_with("double: the version of Z3 has changed since the proof"));
        assert!(Versions::new(model, "isa").is_err());
        // The source code of another crate, although the machine is the same.
        let other = Versions::new(model, "isa-arm").unwrap();
        assert!(check(other).contains("the ISA specification has changed"));
    });

    // The proofs of another ISA, although the text of the rules is the same.
    with(&toymixed(), |model, versions| {
        let rule = "rewrite double\n (add $a $a)\n (shl $a 1)\n";
        let set = parse(model, rule);
        let hash = rule_hash(model, &set.rules[0], None).unwrap();
        assert_eq!(hash, file.entries[2].hash);
        let error = allow(&file, model, &versions, rule, HAND_WRITTEN).unwrap_err();
        assert!(
            error.contains("double: the ISA specification and the ABI have changed"),
            "{error}"
        );
    });
}

/// Whatever is missing or different in the file, nothing is used that was not proved.
#[test]
fn damaged_files_are_refused() {
    with(&toymin(), |model, versions| {
        let file = prove_all(model, &versions, RULES, LIMIT);
        let text = file.to_string();
        let check = |text: &str| {
            let file = ProofFile::read(text)?;
            allow(&file, model, &versions, RULES, HAND_WRITTEN)
        };
        assert_eq!(ProofFile::read(&text), Ok(file.clone()));
        assert!(check(&text).is_ok());

        for end in 0..text.len() {
            assert!(
                check(&text[..end]).is_err(),
                "cut off after {end} characters"
            );
        }
        for index in 0..text.len() {
            let (before, after) = (&text[..index], &text[index + 1..]);
            for new in ["", "0", "x", " ", "\n", "p"] {
                let other = [before, new, after].concat();
                assert!(other == text || check(&other).is_err(), "{other}");
            }
        }
        let lines: Vec<_> = text.lines().collect();
        for index in 0..lines.len() {
            let mut twice = lines.clone();
            twice.insert(index, lines[index]);
            assert!(check(&(twice.join("\n") + "\n")).is_err());
        }
        // The last word is whole here, but nobody could know that.
        let error = ProofFile::read(text.trim_end()).unwrap_err();
        assert!(error.contains("cut off"), "{error}");
        let error = ProofFile::read(&(text.clone() + lines[1] + "\n")).unwrap_err();
        assert_eq!(error, "line 5: add is there twice");
        assert!(check(&text.replace('\n', "\r\n")).is_err());
        assert!(check(&format!("{text}\n")).is_err());
        assert!(check(&text.replace(" proved", "  proved")).is_err());

        // What the hash cannot show, but is no answer that the tool writes.
        for (old, new, reason) in [
            ("proved bits", "proved", "does not say how"),
            ("proved bits", "proved numbers", "no way to prove"),
            (
                "proved bits",
                "proved bits yes",
                "no answer about the stack pointer",
            ),
            ("proved bits", "proved bits sp sp", "too many words"),
            ("proved bits", "proved bits sp", "which nobody asks here"),
            ("proved bits", "unknown bits", "too many words"),
            ("proved bits", "right", "no answer of the prover"),
            ("hand-written", "search:", "no origin"),
            ("hand-written", "search", "no origin"),
            ("hand-written", "search:a:b", "no origin"),
            ("hand-written", "agent:a", "no origin"),
            // An optimization has a run and its own name, and neither is a path.
            ("hand-written", "llm:/a", "no origin"),
            ("hand-written", "llm:a/", "no origin"),
            ("hand-written", "llm:a/b/c", "no origin"),
            ("hand-written", "search:a//b", "no origin"),
        ] {
            let error = check(&text.replacen(old, new, 1)).unwrap_err();
            assert!(error.contains(reason), "{error}");
        }
    });
}

#[test]
fn only_a_proof_is_stored_as_one() {
    let one = Some(Duration::from_secs(1));
    let [bits, whole, both] =
        [(one, None), (None, one), (one, one)].map(|(bits, whole_numbers)| Times {
            bits,
            whole_numbers,
        });
    let decision = |answer, times| prover::Decision {
        tested: Ok(rules::test::Inputs::default()),
        answer,
        times,
        stack_pointer: None,
    };
    let proved = |method, stack_pointer| Answer::Proved {
        way: Way::Alone(method),
        stack_pointer,
    };
    let text = String::new;
    let contradiction = "a rule that can never apply did, so the random tester or the prover has \
                         a mistake. Random inputs: 5 passed. Solver: it can never apply";
    let contradiction = contradiction.to_owned();
    // Only the question about the stack pointer has it.
    let about_sp = Ok(prover::Decision {
        stack_pointer: Some(Err(contradiction.clone())),
        ..decision(prover::Answer::Proved, whole)
    });
    let expected = proved(Method::WholeNumbers, Some(StackPointer::MustNot));
    assert_eq!(Answer::new(&about_sp, None), Ok(expected));
    assert_eq!(contradiction_in(&about_sp), Some(&*contradiction));
    assert_eq!(contradiction_in(&Err(prover::NEVER.into())), None);
    assert!(prover::is_contradiction(&contradiction));
    for (answer, stored) in [
        (Ok(decision(prover::Answer::Proved, bits)), PROVED),
        (
            Ok(decision(prover::Answer::Proved, whole)),
            proved(Method::WholeNumbers, None),
        ),
        // Whole numbers proved what bits had left open.
        (
            Ok(decision(prover::Answer::Proved, both)),
            proved(Method::WholeNumbers, None),
        ),
        (
            Ok(decision(prover::Answer::Wrong(text()), both)),
            Answer::Wrong,
        ),
        (
            Ok(decision(prover::Answer::Unknown("".into()), both)),
            Answer::Unknown,
        ),
        (
            Ok(decision(prover::Answer::Unsupported(text()), bits)),
            Answer::Unsupported,
        ),
        (Err(text()), Answer::Error),
        (Err(prover::NEVER.into()), Answer::Error),
        (Err(contradiction), Answer::Wrong),
    ] {
        assert_eq!(Answer::new(&answer, None), Ok(stored));
    }
    // The solver never ran, so nobody can say how.
    let nothing = decision(prover::Answer::Proved, Times::default());
    assert!(Answer::new(&Ok(nothing), None).is_err());

    let about_sp = |times, answer, sp_times| {
        let decision = prover::Decision {
            stack_pointer: Some(Ok((answer, sp_times))),
            ..decision(prover::Answer::Proved, times)
        };
        Answer::new(&Ok(decision), None)
    };
    for (answer, stored) in [
        (prover::Answer::Proved, StackPointer::May),
        (prover::Answer::Wrong(text()), StackPointer::MustNot),
        (prover::Answer::Unsupported(text()), StackPointer::MustNot),
        (prover::Answer::Unknown("".into()), StackPointer::Unknown),
    ] {
        let expected = Ok(proved(Method::Bits, Some(stored)));
        assert_eq!(about_sp(bits, answer.clone(), bits), expected);
        // The word is about proofs, and an example or no answer is none.
        if answer != prover::Answer::Proved {
            assert_eq!(about_sp(bits, answer.clone(), both), expected);
            assert_eq!(about_sp(bits, answer, Times::default()), expected);
        }
    }
    // One word cannot say both, so nothing is stored. The word `steps` can.
    let steps = with(&toymin(), |model, _| {
        let rule = &RuleSet::parse(model, "rewrite r\n (sub $a $a)\n 0")
            .unwrap()
            .rules[0];
        let proof = "proof r\n  fact same $x\n    (eq $x $x)\n    with bits\n  use same $a";
        let proof = &rules::steps::proofs(model, proof).unwrap()[0];
        proofs::Steps::new(model, rule, proof, &[]).unwrap()
    });
    for (rule, sp) in [(bits, both), (both, bits), (bits, whole)] {
        let decision = prover::Decision {
            stack_pointer: Some(Ok((prover::Answer::Proved, sp))),
            ..decision(prover::Answer::Proved, rule)
        };
        let expected = Answer::Proved {
            way: Way::InSteps,
            stack_pointer: Some(StackPointer::May),
        };
        assert_eq!(Answer::new(&Ok(decision), Some(&steps)), Ok(expected));
        let error = about_sp(rule, prover::Answer::Proved, sp).unwrap_err();
        assert!(error.contains("cannot say"), "{error}");
    }

    with(&toymin(), |model, versions| {
        let add = "select add\n (add $a $b)\n ADD rd=$dst ra=$a rb=$b\n";
        let wrong = "select wrong\n (sub $a $b)\n ADD rd=$dst ra=$a rb=$b\n";
        let never = "select never\n (add $a #c)\n if c < 0 && c > 0\n ADDI rd=$dst ra=$a imm=c\n";
        for (text, limit, answer) in [
            (add, Duration::ZERO, Answer::Unknown),
            (wrong, LIMIT, Answer::Wrong),
            (never, LIMIT, Answer::Error),
        ] {
            let file = prove_all(model, &versions, text, limit);
            assert_eq!(file.entries[0].answer, answer);
            let read = ProofFile::read(&file.to_string()).unwrap();
            assert_eq!(read, file);
            let error = allow(&read, model, &versions, text, HAND_WRITTEN).unwrap_err();
            let reason = format!("the stored answer is `{}`", answer.word());
            assert!(error.ends_with(&reason), "{error}");
            // Tests may use it, and the generated code says so.
            let note = allow(&read, model, &versions, text, UNPROVED).unwrap();
            assert!(note.starts_with("UNPROVED: ") && note.contains("\nHAND-WRITTEN: "));
            // Each option allows one thing.
            let only_unproved = Allowed {
                hand_written: false,
                ..UNPROVED
            };
            let error = allow(&read, model, &versions, text, only_unproved).unwrap_err();
            assert!(error.contains("needs --allow-hand-written"), "{error}");
        }
    });
}

#[test]
fn the_stack_pointer_needs_an_answer() {
    // The first rule reaches its result in two steps that are safe. Nobody asks about
    // the second one. Between them comes one with two steps that are not safe.
    let rules = "\
select may
  (add sp #c) -> sp
  if c == 32
  ADDI rd=sp rs1=sp imm=16
  ADDI rd=sp rs1=sp imm=16

select one_step
  (add $a $b)
  ADD rd=$dst rs1=$a rs2=$b
";
    let text = fs::read_to_string(hand_written::rule_file("toymixed")).unwrap();
    let select = text
        .split("\n\n")
        .find(|rule| rule.starts_with("select select_eq_zero\n"));
    let (may, one_step) = rules.split_once("\n\n").unwrap();
    let rules = [may, select.unwrap(), one_step].join("\n\n");

    with(&toymixed(), |model, versions| {
        let file = prove_all(model, &versions, &rules, LIMIT);
        let answers = |file: &ProofFile| -> Vec<_> {
            let answers = file.entries.iter().map(|entry| match entry.answer {
                Answer::Proved { stack_pointer, .. } => stack_pointer,
                answer => panic!("{}: {answer:?}", entry.name),
            });
            answers.collect()
        };
        use StackPointer::{May, MustNot, Unknown};
        assert_eq!(answers(&file), [Some(May), Some(MustNot), None], "{file}");
        assert_eq!(ProofFile::read(&file.to_string()), Ok(file.clone()));

        let marks = |file: &ProofFile, allowed| {
            let mut set = parse(model, &rules);
            file.allow(model, &versions, &mut set, allowed).unwrap();
            let marks = set.rules.iter().map(|rule| rule.moves_sp.unwrap());
            marks.collect::<Vec<_>>()
        };
        assert_eq!(marks(&file, HAND_WRITTEN), [May, MustNot, May]);
        // The generated code would be the same if the prover answered now.
        let mut marked = parse(model, &rules);
        prover::mark(model, &mut marked, LIMIT).unwrap();
        let marked: Vec<_> = marked
            .rules
            .iter()
            .map(|rule| rule.moves_sp.unwrap())
            .collect();
        assert_eq!(marks(&file, HAND_WRITTEN), marked);

        for answer in [None, Some(Unknown)] {
            let mut other = file.clone();
            other.entries[0].answer = Answer::Proved {
                way: Way::Alone(Method::Bits),
                stack_pointer: answer,
            };
            assert_eq!(ProofFile::read(&other.to_string()), Ok(other.clone()));
            assert_eq!(marks(&other, HAND_WRITTEN), [Unknown, MustNot, May]);
            // It is asked again, unlike the others.
            let mut asked = vec![];
            let set = parse(model, &rules);
            let task = Task {
                set: &set,
                old: Some(&other),
                again: false,
                origin: &Origin::HandWritten,
                limit: LIMIT,
            };
            let now = prove(model, versions.clone(), task, no_contradiction, |proved| {
                asked.push(proved.decision.is_some());
            });
            assert_eq!(asked, [true, false, false]);
            assert_eq!(now.unwrap(), file);
        }
        // "No" was stored, and now "yes" is proved. "No" stays, each time.
        let mut no = file.clone();
        no.entries[0].answer = Answer::Proved {
            way: Way::Alone(Method::Bits),
            stack_pointer: Some(MustNot),
        };
        let mut now = no.clone();
        for _ in 0..2 {
            let set = parse(model, &rules);
            let task = Task {
                set: &set,
                old: Some(&now),
                again: true,
                origin: &Origin::HandWritten,
                limit: LIMIT,
            };
            let mut contradicts = vec![];
            let mut saved = vec![];
            let save = |file: &ProofFile| {
                saved.push(file.clone());
                Ok(())
            };
            let next = prove(model, versions.clone(), task, save, |proved| {
                contradicts.push(proved.contradicts);
            });
            assert_eq!(contradicts, [Some(no.entries[0].answer), None, None]);
            now = next.unwrap();
            no.entries[0].contradicted = true;
            assert_eq!(now, no);
            assert_eq!(saved, [no.clone()]);
        }
        // The proof stays, so the rule can be used.
        assert_eq!(marks(&now, HAND_WRITTEN), [MustNot, MustNot, May]);
        let text = now.to_string();
        let line = " proved bits not-sp contradicted hand-written\n";
        assert!(text.contains(line), "{text}");
        assert_eq!(ProofFile::read(&text), Ok(now.clone()));
        for refused in [
            " proved bits sp contradicted hand-written\n",
            " proved bits sp-unknown contradicted hand-written\n",
            " proved bits contradicted hand-written\n",
            " proved bits contradicted not-sp hand-written\n",
            " proved bits not-sp contradicted contradicted hand-written\n",
            " proved contradicted hand-written\n",
            " unknown contradicted hand-written\n",
            " error contradicted hand-written\n",
            " contradicted hand-written\n",
        ] {
            assert!(
                ProofFile::read(&text.replace(line, refused)).is_err(),
                "{refused}"
            );
        }

        // Without a proof, the rule is refused, but its "no" is still there.
        for (answer, words) in [
            (Answer::UnknownNotSp, "unknown not-sp"),
            (Answer::UnsupportedNotSp, "unsupported not-sp"),
            (Answer::ErrorNotSp, "error not-sp"),
        ] {
            no.entries[0].answer = answer;
            for contradicted in [false, true] {
                no.entries[0].contradicted = contradicted;
                let text = no.to_string();
                assert!(text.contains(&format!(" {words} ")), "{text}");
                assert_eq!(ProofFile::read(&text), Ok(no.clone()));
                let error = allow(&no, model, &versions, &rules, HAND_WRITTEN).unwrap_err();
                assert_eq!(error, format!("may: the stored answer is `{words}`"));
                assert_eq!(marks(&no, UNPROVED), [Unknown, MustNot, May]);
                for other in ["unknown sp", "unknown bits not-sp", "wrong not-sp"] {
                    let text = text.replace(words, other);
                    assert!(ProofFile::read(&text).is_err(), "{other}");
                }
            }
        }

        // Rules without a proof.
        let mut none = file.clone();
        none.entries.clear();
        assert_eq!(marks(&none, UNPROVED), [Unknown, Unknown, May]);

        // An answer that is known before anybody asks would change the question.
        let mut rule = parse(model, &rules).rules.remove(0);
        for known in [May, MustNot, Unknown] {
            rule.moves_sp = Some(known);
            assert!(rule_hash(model, &rule, None).is_err());
        }
    });
}

/// A run uses only its own rules, so a file never has those of two.
#[test]
fn a_file_has_rules_of_one_run_at_most() {
    with(&toymin(), |model, versions| {
        let mut file = prove_all(model, &versions, RULES, LIMIT);
        let set = parse(model, RULES);
        let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join("one-run.proofs");
        let _ = fs::remove_file(&path);
        fn task<'t>(set: &'t RuleSet, old: &'t ProofFile, origin: &'t Origin) -> Task<'t> {
            Task {
                set,
                old: Some(old),
                again: false,
                origin,
                limit: LIMIT,
            }
        }
        let names_both = |error: &str| {
            assert!(error.contains("one run: `run-1`, `run-2`."), "{error}");
        };

        // The search and an LLM of the same run, and a rule by hand.
        file.entries[0].origin = Origin::Search("run-1".into());
        file.entries[1].origin = Origin::Llm("run-1".into());
        assert!(allow(&file, model, &versions, RULES, HAND_WRITTEN).is_ok());
        // Q574: its optimizations belong to the run.
        let mut optimized = file.clone();
        optimized.entries[0].origin = Origin::Search("run-1/first".into());
        optimized.entries[1].origin = Origin::Llm("run-1/second".into());
        optimized.entries[2].origin = Origin::Llm("run-1".into());
        assert!(allow(&optimized, model, &versions, RULES, Allowed::default()).is_ok());
        optimized.save(&path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("search:run-1/first"), "{text}");
        assert!(text.contains("llm:run-1/second"), "{text}");
        // The names of two runs can begin with the same text, and the one of an optimization
        // can be that of a run.
        for other in ["run-2/first", "run-12", "run-2/run-1"] {
            optimized.entries[2].origin = Origin::Llm(other.into());
            let error = allow(&optimized, model, &versions, RULES, UNPROVED).unwrap_err();
            assert!(error.contains("one run: `run-1`, `run-"), "{error}");
        }
        file.save(&path).unwrap();
        let saved = fs::read_to_string(&path).unwrap();
        let same = prove(
            model,
            versions.clone(),
            task(&set, &file, &Origin::HandWritten),
            no_contradiction,
            |_| {},
        );
        assert_eq!(same, Ok(file.clone()));

        // A new rule of another run beside them. Nothing is proved first.
        let mut one_missing = file.clone();
        one_missing.entries.pop();
        let other = Origin::Llm("run-2".into());
        let mixed = prove(
            model,
            versions.clone(),
            task(&set, &one_missing, &other),
            no_contradiction,
            |_| panic!("a proof ran"),
        );
        names_both(&mixed.unwrap_err());

        for other in [Origin::Search("run-2".into()), other] {
            file.entries[2].origin = other;
            for allowed in [Allowed::default(), HAND_WRITTEN, UNPROVED] {
                names_both(&allow(&file, model, &versions, RULES, allowed).unwrap_err());
            }
            let error = prove(
                model,
                versions.clone(),
                task(&set, &file, &Origin::HandWritten),
                no_contradiction,
                |_| panic!("a proof ran"),
            );
            names_both(&error.unwrap_err());
            names_both(&file.save(&path).unwrap_err().to_string());
            assert_eq!(fs::read_to_string(&path).unwrap(), saved);
        }
    });
}

/// The answer is still reported, because then nothing else says it.
#[test]
fn a_contradiction_that_cannot_be_saved_ends_the_run() {
    with(&toymin(), |model, versions| {
        let mut old = prove_all(model, &versions, RULES, LIMIT);
        old.entries[0].answer = Answer::Wrong;
        let task = Task {
            set: &parse(model, RULES),
            old: Some(&old),
            again: true,
            origin: &Origin::HandWritten,
            limit: LIMIT,
        };
        let mut reported = vec![];
        let result = prove(
            model,
            versions,
            task,
            |_| Err("the disk is full".into()),
            |proved| reported.push((proved.rule.name.clone(), proved.contradicts)),
        );
        assert_eq!(reported, [("add".into(), Some(Answer::Wrong))]);
        assert_eq!(result, Err("the disk is full".into()));
    });
}

/// Without this, a changed ISA would keep its old hash, and its old proofs would count.
/// Cargo keeps what the build script printed beside its `OUT_DIR`.
#[test]
fn cargo_watches_every_crate_that_counts() {
    let printed = Path::new(env!("OUT_DIR")).with_file_name("output");
    let printed = fs::read_to_string(printed).unwrap();
    let watched = printed.lines().filter_map(|line| {
        let folder = Path::new(line.strip_prefix("cargo::rerun-if-changed=")?);
        fs::read_to_string(folder.join("Cargo.toml")).ok()
    });
    let watched: Vec<_> = watched.collect();
    let isas = env!("VB_ISAS").split(' ').step_by(2);
    // A published crate never changes, so its version in `Cargo.lock` is enough.
    let lock = fs::read_to_string("../../Cargo.lock").unwrap();
    let published = |name: &&str| {
        let name = format!("\nname = \"{name}\"\n");
        let mut same = lock.split("[[package]]").filter(|p| p.contains(&name));
        same.any(|package| package.contains("\nsource = \"registry+"))
    };
    let prover = env!("VB_PROVER_CRATES").split(' ');
    let prover: Vec<_> = prover.filter(|name| !published(name)).collect();
    assert!(prover.contains(&"rules") && prover.contains(&"isa-abi"));
    for name in isas.chain(prover) {
        let line = format!("name = \"{name}\"");
        let is_it = |manifest: &String| manifest.lines().any(|other| other == line);
        assert!(watched.iter().any(is_it), "{name}: {printed}");
    }
}

/// The word comes from what the prover did, and the proof counts like any other.
#[test]
fn the_file_says_that_whole_numbers_worked() {
    let rules = "\
rewrite again
  (divu $a $b)
  (divu (sub $a (remu $a $b)) $b)

rewrite swapped
  (add $a $b)
  (add $b $a)
";
    with(&toymin(), |model, versions| {
        // Bits use up this time for the first rule.
        let file = prove_all(model, &versions, rules, Duration::from_secs(5));
        let text = file.to_string();
        let [_, again, swapped] = text.lines().collect::<Vec<_>>()[..] else {
            panic!("{text}");
        };
        assert!(
            again.ends_with(" proved whole-numbers hand-written"),
            "{again}"
        );
        assert!(swapped.ends_with(" proved bits hand-written"), "{swapped}");
        let read = ProofFile::read(&text).unwrap();
        assert_eq!(read, file);
        assert!(allow(&read, model, &versions, rules, HAND_WRITTEN).is_ok());
    });
}

#[test]
fn only_what_changed_is_proved_again() {
    with(&toymin(), |model, versions| {
        let run = Origin::Search("run-1".into());
        // Gives the new file, the rules that the prover saw, and contradictions.
        let prove = |text: &str, old: Option<&ProofFile>, again, versions: &Versions, origin| {
            let set = parse(model, text);
            let task = Task {
                set: &set,
                old,
                again,
                origin,
                limit: LIMIT,
            };
            let (mut seen, mut contradictions) = (vec![], vec![]);
            let file = prove(
                model,
                versions.clone(),
                task,
                |_| Ok(()),
                |proved| {
                    if proved.decision.is_some() {
                        seen.push(proved.rule.name.clone());
                    }
                    if proved.contradicts.is_some() {
                        contradictions.push(proved.rule.name.clone());
                    }
                },
            );
            (file.unwrap(), seen.join(" "), contradictions.join(" "))
        };
        let hand = Origin::HandWritten;
        let all = "add add_constant double";
        let (file, seen, _) = prove(RULES, None, false, &versions, &run);
        assert_eq!(seen, all);
        assert!(file.entries.iter().all(|entry| entry.origin == run));
        // Rules of a run need no option, and nothing has to be said about them.
        let note = allow(&file, model, &versions, RULES, Allowed::default());
        assert_eq!(note, Ok(String::new()));

        let (same, seen, _) = prove(RULES, Some(&file), false, &versions, &hand);
        assert_eq!((&same, &*seen), (&file, ""));
        let (same, seen, _) = prove(RULES, Some(&file), true, &versions, &hand);
        assert_eq!((&same, &*seen), (&file, all));

        // Another rule changes only its own line, and is no longer from the run.
        let changed = RULES.replace("c < 100", "c < 90");
        let (other, seen, _) = prove(&changed, Some(&file), false, &versions, &hand);
        assert_eq!(seen, "add_constant");
        let (old, new) = (file.to_string(), other.to_string());
        let different = old.lines().zip(new.lines()).filter(|(old, new)| old != new);
        assert_eq!(different.count(), 1);
        assert_eq!(other.entries[1].origin, hand);
        assert_eq!(other.entries[0].origin, run);

        // That holds before it is proved again, too.
        let only_unproved = Allowed {
            hand_written: false,
            unproved: true,
        };
        assert!(allow(&file, model, &versions, RULES, only_unproved).is_ok());
        let error = allow(&file, model, &versions, &changed, only_unproved).unwrap_err();
        let reason = "not from a run, so using it needs --allow-hand-written";
        assert_eq!(error, format!("add_constant: {reason}"));

        // Another prover repeats everything, and the rules are still from the run.
        let mut newer = versions.clone();
        newer.prover = "0".repeat(64);
        let (other, seen, contradictions) = prove(RULES, Some(&file), false, &newer, &hand);
        assert_eq!((&*seen, &*contradictions), (all, ""));
        assert_eq!(other.entries, file.entries);

        // Somebody writes "proved" beside a wrong rule.
        let wrong = RULES.replace("ADD rd", "SUB rd");
        let (stored, _, _) = prove(&wrong, None, false, &versions, &run);
        assert_eq!(stored.entries[0].answer, Answer::Wrong);
        // The answer is asked for again, because nobody relies on it.
        let (_, seen, contradictions) = prove(&wrong, Some(&stored), false, &versions, &hand);
        assert_eq!((&*seen, &*contradictions), ("add", ""));
        let mut forged = stored.clone();
        forged.entries[0].answer = PROVED;
        assert!(allow(&forged, model, &versions, &wrong, Allowed::default()).is_ok());
        let (repeated, _, contradictions) = prove(&wrong, Some(&forged), true, &versions, &hand);
        assert_eq!(contradictions, "add");
        let mut expected = stored.clone();
        expected.entries[0].contradicted = true;
        assert_eq!(repeated, expected);
    });
}

const WRITER: &str = "VB_TEST_WRITES_TO";

/// Two files that are long enough to be written in several steps.
fn two_files() -> [ProofFile; 2] {
    with(&toymin(), |model, versions| {
        let entry = prove_all(model, &versions, RULES, Duration::ZERO)
            .entries
            .remove(0);
        [20_000, 30_000].map(|count| ProofFile {
            versions: versions.clone(),
            entries: (0..count)
                .map(|index| proofs::Entry {
                    name: format!("rule_{index}"),
                    ..entry.clone()
                })
                .collect(),
        })
    })
}

/// Ends the program also if the test fails. Otherwise it would write forever, and
/// `cargo test` would wait for it.
struct Writer(Child);

impl Drop for Writer {
    fn drop(&mut self) {
        // It may have ended already.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Not a test of its own: the next one starts it as a program that it can kill.
#[test]
fn writer() {
    let Some(path) = env::var_os(WRITER) else {
        return;
    };
    let files = two_files();
    // Much longer than the next test needs, but not forever if nobody kills it.
    let start = Instant::now();
    for file in files.iter().cycle() {
        if start.elapsed() > Duration::from_secs(60) {
            return;
        }
        file.save(Path::new(&path)).unwrap();
    }
}

#[test]
fn a_killed_program_leaves_a_whole_file() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("killed");
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join("toymin.proofs");
    let files = two_files();
    files[0].save(&path).unwrap();
    let texts = files.map(|file| file.to_string());
    let mut seen = [false; 2];
    for round in 0..20 {
        let mut writer = Command::new(env::current_exe().unwrap());
        writer.args(["--exact", "writer"]).env(WRITER, &path);
        let writer = Writer(writer.stdout(Stdio::null()).spawn().unwrap());
        // It needs some time to start. Meanwhile, others can read the file.
        for _ in 0..100 {
            let text = fs::read_to_string(&path).unwrap();
            let found = texts.iter().position(|known| *known == text);
            seen[found.expect("a whole file")] = true;
            thread::sleep(Duration::from_millis(1 + round % 7));
        }
        drop(writer);
        let text = fs::read_to_string(&path).unwrap();
        assert!(texts.contains(&text), "round {round}");
    }
    assert_eq!(seen, [true; 2], "the program has never written");
    // A file that cannot be replaced is an error, and leaves nothing behind.
    let taken = folder.join("taken");
    fs::create_dir_all(taken.join("inside")).unwrap();
    let before = fs::read_dir(&folder).unwrap().count();
    let file = ProofFile::read(&texts[0]).unwrap();
    assert!(file.save(&taken).is_err());
    assert_eq!(fs::read_dir(&folder).unwrap().count(), before);
}
