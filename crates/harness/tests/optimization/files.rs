//! An optimization writes its rules into files, each with its true origin (Q452, Q573 to Q577).
use std::{borrow::Cow, collections::BTreeMap};

use harness::{INCOMPLETE, files_of, lines_in, origin_mismatches};
use proofs::{Lock, ProofFile, rule_hash};
use rules::RuleSet;

use super::{
    accepting::{FASTER, accept, measured, measured_in_steps, together},
    from::{add_contradictions, copy_files, log_of, say_the_opposite, try_after},
    in_steps::{TRUE, steps},
    measuring::Test,
    *,
};

const SECOND: &str = "next";
/// Another right rule for a pattern of the run, as if its search had found it.
const TURNED: &str = "select add_turned\n  (add $a $b)\n  ADD rd=$dst ra=$b rb=$a";

fn finished(test: &Test) -> PathBuf {
    test.folder.join("rules")
}

fn full(name: &str) -> String {
    format!("{RUN}/{name}")
}

/// The rule file and the file with the proofs.
fn read(test: &Test, name: &str) -> [String; 2] {
    let files = files_of(&finished(test), "toymin", name);
    ["toymin.rules", "toymin.proofs"]
        .map(|file| fs::read_to_string(files.join(file)).unwrap_or_else(|e| panic!("{file}: {e}")))
}

/// The origin of each rule, in the words of the file.
fn origins(proofs: &str) -> BTreeMap<String, String> {
    let file = ProofFile::read(proofs).unwrap();
    let all = file.entries.iter();
    all.map(|entry| (entry.name.clone(), entry.origin.to_string()))
        .collect()
}

/// The differences between the log and these files.
fn mismatches(test: &Test, name: &str, [rules, proofs]: &[String; 2]) -> Vec<String> {
    let folder = test.folder.join(RUN);
    let lines = lines_in(&folder.join(name)).unwrap();
    let read = |wanted: Option<&str>| {
        let folder = wanted.map_or(folder.clone(), |name| folder.join(name));
        lines_in(&folder).map(Cow::Owned)
    };
    origin_mismatches(model("toymin"), &full(name), &lines, rules, proofs, &read).unwrap()
}

/// Adds lines to a log that is not open.
fn append(log: &Path, events: &[Value]) {
    let mut text = fs::read_to_string(log).unwrap();
    for event in events {
        let number = text.lines().count();
        let line = json!({ "number": number, "milliseconds": 0, "event": event });
        text += &format!("{line}\n");
    }
    fs::write(log, text).unwrap();
}

/// How many of its rules are contradicted, according to its files.
fn marked(test: &Test, name: &str) -> usize {
    let [_, proofs] = read(test, &full(name));
    proofs.matches("wrong contradicted").count()
}

/// Opens it only to write its files.
fn at_end(test: &Test, name: &str) -> Result<Optimization<'static>, String> {
    let _starting = one_start();
    let (model, rules) = (model("toymin"), finished(test));
    let names = (RUN, name);
    Optimization::reopen_at_end(model, &test.folder, names, &rules, settings(), |_| Ok(()))
}

/// As if the run had replaced `add` with a rule of its search.
fn with_search(test: &Test) {
    let log = test.folder.join(RUN).join("log.jsonl");
    let number = fs::read_to_string(&log).unwrap().lines().count();
    append(
        &log,
        &[
            json!({ "searched": {
                "versions": search::Versions::current(), "limit_seconds": 1,
                "pattern_limit_seconds": 1, "patterns": 1, "proved": 1, "undecided": 0,
                "milliseconds": 1,
            } }),
            json!({ "changed": { "call": number, "removed": ["add"], "added": [TURNED] } }),
            json!("finished"),
        ],
    );
}

#[test]
fn each_rule_has_its_true_origin() {
    let test = Test::with_all_rules("files-origins");
    with_search(&test);
    let run = test.start();
    let proofs = steps("double", TRUE);
    measured_in_steps(&run, "a", DOUBLE, json!([]), Some(&proofs));
    accept(&run, "a", 1).unwrap();
    let versions = versions(model("toymin"));
    let missing = run.write_unfinished(&finished(&test), &versions).unwrap();
    assert_eq!(missing, Vec::<String>::new());
    // Nothing is new, so the log stays as it is.
    let log = log_of(&test.folder, NAME);
    let before = fs::read_to_string(&log).unwrap();
    run.write_unfinished(&finished(&test), &versions).unwrap();
    assert_eq!(fs::read_to_string(&log).unwrap(), before);
    drop(run);

    let first = read(&test, &full(NAME));
    let all = origins(&first[1]);
    // What the logs say: this one has changed the rules once, and the search of the run too.
    let expected = |name: &str| match name {
        "double" => format!("llm:{RUN}/{NAME}"),
        "add_sub" => format!("llm:{RUN}/{SECOND}"),
        "add_turned" => format!("search:{RUN}"),
        _ => format!("llm:{RUN}"),
    };
    assert!(all.contains_key("double") && all.contains_key("add_turned"));
    assert!(!all.contains_key("add"));
    for (name, origin) in &all {
        assert_eq!(*origin, expected(name), "{name}");
    }
    assert_eq!(mismatches(&test, NAME, &first), Vec::<String>::new());

    // The next one starts with these rules, and replaces one of the run under its old name.
    let next = try_after(&test, NAME, SECOND).unwrap();
    next.begin("a", Some("all")).unwrap();
    note(&next, "a", "idea", "text");
    together(&test, "double+add_sub", FASTER.0, FASTER.1);
    measured(&next, "a", ADD_SUB, json!([]));
    accept(&next, "a", 1).unwrap();
    next.write_unfinished(&finished(&test), &versions).unwrap();
    drop(next);
    // Over two starts.
    let third = try_after(&test, SECOND, "third").unwrap();
    third.finish(&finished(&test), &versions).unwrap();
    drop(third);
    for name in [SECOND, "third"] {
        let files = read(&test, &full(name));
        let all = origins(&files[1]);
        assert!(all.contains_key("double") && all.contains_key("add_sub"));
        for (name, origin) in &all {
            assert_eq!(*origin, expected(name), "{name}");
        }
        assert_eq!(mismatches(&test, name, &files), Vec::<String>::new());
    }
    assert_eq!(read(&test, &full(NAME)), first, "each has its own files");

    // `vb breakdown` notices every other origin.
    let [rules, proofs] = read(&test, &full("third"));
    let (own, search) = (format!("llm:{RUN}/{NAME}\n"), format!("search:{RUN}\n"));
    for (old, new) in [
        (&own, format!("search:{RUN}/{NAME}\n")),
        (&own, format!("llm:{RUN}/{SECOND}\n")),
        (&own, format!("llm:{RUN}/third\n")),
        (&own, format!("llm:{RUN}\n")),
        (&own, "llm:other\n".into()),
        (&own, "hand-written\n".into()),
        (&search, format!("llm:{RUN}\n")),
        (&search, format!("search:{RUN}/{NAME}\n")),
    ] {
        assert!(proofs.contains(&**old), "{old}");
        let changed = [rules.clone(), proofs.replacen(&**old, &new, 1)];
        let found = mismatches(&test, "third", &changed);
        assert_eq!(found.len(), 1, "{new}: {found:?}");
    }
    let changed = rules.replacen("ADD rd=$dst ra=$a rb=$a", "ADD rd=$dst ra=$a rb=$a\n", 1);
    assert_eq!(
        mismatches(&test, "third", &[changed, proofs.clone()]),
        Vec::<String>::new(),
        "only the space is another one"
    );
    let changed = rules.replacen("select double", "select doubled", 1);
    assert!(!mismatches(&test, "third", &[changed, proofs.clone()]).is_empty());

    // A log of the chain is another one now, or is missing.
    let earlier = log_of(&test.folder, NAME);
    let right = fs::read_to_string(&earlier).unwrap();
    fs::write(&earlier, right.replace("select double", "select doubled")).unwrap();
    let files = [rules, proofs];
    let found = mismatches(&test, "third", &files);
    assert!(
        found[0].contains("where the rules at the start"),
        "{found:?}"
    );
    assert!(at_end(&test, "third").is_err());
    fs::remove_file(&earlier).unwrap();
    assert_eq!(mismatches(&test, "third", &files).len(), 1);
}

#[test]
fn the_end_is_completed_wherever_it_was_killed() {
    let test = Test::new("files-killed");
    let run = test.start();
    measured(&run, "a", DOUBLE, json!([]));
    accept(&run, "a", 1).unwrap();
    let log = log_of(&test.folder, NAME);
    let before = fs::read_to_string(&log).unwrap().lines().count();
    let versions = versions(model("toymin"));
    run.finish(&finished(&test), &versions).unwrap();
    drop(run);
    let whole = fs::read_to_string(&log).unwrap();
    let names = |text: &str| {
        let lines = text.lines().skip(before);
        let events = lines.map(|line| {
            let line: Value = serde_json::from_str(line).unwrap();
            let event = &line["event"];
            let key = event.as_object().and_then(|event| event.keys().next());
            key.map_or_else(|| event.as_str().unwrap().into(), Clone::clone)
        });
        events.collect::<Vec<String>>()
    };
    let all = ["proved_again", "writing", "ending", "finished"];
    assert_eq!(names(&whole), all);
    let files = read(&test, &full(NAME));
    let folder = files_of(&finished(&test), "toymin", &full(NAME));
    assert!(!folder.join(INCOMPLETE).exists());

    let lines: Vec<_> = whole.split_inclusive('\n').collect();
    for count in before..=lines.len() {
        for has_files in [false, true] {
            // Before the line about them, there are no files.
            if has_files && count < before + 2 {
                continue;
            }
            fs::write(&log, lines[..count].concat()).unwrap();
            if !has_files {
                fs::remove_dir_all(&folder).unwrap();
            }
            let run = at_end(&test, NAME).unwrap();
            run.finish(&finished(&test), &versions).unwrap();
            drop(run);
            assert_eq!(read(&test, &full(NAME)), files, "{count} {has_files}");
            let now = fs::read_to_string(&log).unwrap();
            let mut events = names(&now);
            // After the end, a start only says that it was there.
            if count == lines.len() {
                assert_eq!(events.pop().unwrap(), "continued");
            }
            assert_eq!(events.last().unwrap(), "finished", "{count}: {events:?}");
            for once in ["ending", "finished"] {
                let all = events.iter().filter(|event| *event == once);
                assert_eq!(all.count(), 1, "{count}: {events:?}");
            }
            assert_eq!(mismatches(&test, NAME, &files), Vec::<String>::new());
        }
    }
    // Q453: nobody starts from it any more.
    let error = try_after(&test, NAME, SECOND).map(drop).unwrap_err();
    assert!(error.contains("has ended normally"), "{error}");
}

#[test]
fn what_cannot_be_written_leaves_everything_as_it_is() {
    let test = Test::new("files-foreign");
    let run = test.start();
    let folder = files_of(&finished(&test), "toymin", &full(NAME));
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("toymin.rules"), "mine").unwrap();
    let versions = versions(model("toymin"));
    let error = run.finish(&finished(&test), &versions).unwrap_err();
    assert!(error.contains("other files"), "{error}");
    drop(run);
    let has = |event: &str| {
        let text = fs::read_to_string(log_of(&test.folder, NAME)).unwrap();
        text.contains(event)
    };
    assert!(!has("\"finished\"}"));
    let mine = fs::read_to_string(folder.join("toymin.rules")).unwrap();
    assert_eq!(mine, "mine");
    fs::remove_dir_all(&folder).unwrap();

    // `may_end` decides before anything is in the log.
    let log = log_of(&test.folder, NAME);
    let before = fs::read_to_string(&log).unwrap();
    let refused = {
        let _starting = one_start();
        let names = (RUN, NAME);
        let no = |_: &[Line]| Err("it goes on".into());
        let (folder, rules) = (&test.folder, finished(&test));
        Optimization::reopen_at_end(model("toymin"), folder, names, &rules, settings(), no)
    };
    assert_eq!(refused.map(drop), Err("it goes on".into()));
    assert_eq!(fs::read_to_string(&log).unwrap(), before);

    let run = at_end(&test, NAME).unwrap();
    // Another program has it open.
    assert!(at_end(&test, NAME).is_err());
    run.finish(&finished(&test), &versions).unwrap();
    assert!(has("\"finished\"}"));
}

/// Q577: a contradiction changes the files of all optimizations of the run that have the rule.
#[test]
fn a_contradiction_is_in_the_files_of_every_optimization_with_the_rule() {
    let test = Test::new("files-contradicted");
    let versions = versions(model("toymin"));
    let run = test.start();
    // This one has only the rules of the run.
    run.write_unfinished(&finished(&test), &versions).unwrap();
    drop(run);
    let next = try_after(&test, NAME, SECOND).unwrap();
    next.begin("a", Some("all")).unwrap();
    note(&next, "a", "idea", "text");
    measured(&next, "a", DOUBLE, json!([]));
    accept(&next, "a", 1).unwrap();
    next.write_unfinished(&finished(&test), &versions).unwrap();
    drop(next);
    // It has the rule, and has never written files.
    drop(try_after(&test, SECOND, "third").unwrap());

    let marked = |name: &str| marked(&test, name);
    let tell = || {
        let (model, rules) = (model("toymin"), finished(&test));
        Optimization::tell_run(
            model,
            &test.folder,
            (RUN, "x"),
            &rules,
            Beginning::Start { from: None },
        )
    };
    assert_eq!(tell(), Ok(vec![]));
    assert_eq!((marked(NAME), marked(SECOND)), (0, 0));
    add_contradictions(&log_of(&test.folder, "third"), &[DOUBLE]);
    let _ = tell();
    assert_eq!((marked(NAME), marked(SECOND)), (0, 1));
    let of_third = files_of(&finished(&test), "toymin", &full("third"));
    assert!(!of_third.exists());
    // Its log does not know these files, so they are not its own.
    fs::create_dir(&of_third).unwrap();
    for (file, text) in ["toymin.rules", "toymin.proofs"]
        .iter()
        .zip(read(&test, &full(SECOND)))
    {
        fs::write(of_third.join(file), text).unwrap();
    }

    // The name of the rule does not count.
    let add = base::ADD.replace("select add\n", "select another\n");
    add_contradictions(&log_of(&test.folder, "third"), &[&add]);
    let _ = tell();
    assert_eq!((marked(NAME), marked(SECOND)), (1, 2));
    assert_eq!(marked("third"), 1, "as it was copied");
    // Whoever started this hears it if the files cannot be marked.
    let rules = files_of(&finished(&test), "toymin", &full(SECOND)).join("toymin.rules");
    let lock = Lock::of(&rules).unwrap();
    let error = tell().unwrap_err();
    assert!(
        error.contains("the files of the optimization next may not say this"),
        "{error}"
    );
    drop(lock);
    // Nobody can write its files as right again.
    let error = at_end(&test, SECOND).map(drop).unwrap_err();
    assert!(error.contains("two answers"), "{error}");
    assert_eq!(marked(SECOND), 2);
}

/// Q577: the proofs of the run at a start, or at its `--continue`, find the contradiction.
#[test]
fn a_contradiction_that_the_run_finds_is_in_the_files_too() {
    let written = |name: &str| {
        let test = Test::new(name);
        let run = test.start();
        let versions = versions(model("toymin"));
        run.write_unfinished(&finished(&test), &versions).unwrap();
        assert_eq!(marked(&test, NAME), 0);
        test
    };
    // Another prover has proved a wrong rule, which these files have too.
    for is_locked in [false, true] {
        let test = written(&format!("files-start-contradicted-{is_locked}"));
        let wrong = RuleSet::parse(model("toymin"), base::WRONG_ADD).unwrap();
        let file = files_of(&finished(&test), "toymin", &full(NAME)).join("toymin.proofs");
        let mut proofs = ProofFile::read(&fs::read_to_string(&file).unwrap()).unwrap();
        let mut entries = proofs.entries.iter_mut();
        let add = entries.find(|entry| entry.name == "add").unwrap();
        add.hash = rule_hash(model("toymin"), &wrong.rules[0], None).unwrap();
        fs::write(&file, proofs.to_string()).unwrap();
        base::proved_by_another_prover(&test.folder, &[(base::ADD, base::WRONG_ADD)]);
        // Then they cannot be marked, and whoever started this must hear it.
        let lock = is_locked.then(|| Lock::of(&file.with_extension("rules")).unwrap());
        let names = (RUN, SECOND);
        let new = try_start(model("toymin"), &test.folder, names, test.options.clone());
        let error = new.map(drop).unwrap_err();
        assert!(error.contains("SERIOUS MISTAKE"), "{error}");
        let not_marked = "the files of the optimization faster may not say this";
        assert_eq!(error.contains(not_marked), is_locked, "{error}");
        assert_eq!(marked(&test, NAME), usize::from(!is_locked));
        drop(lock);
    }

    let test = written("files-run-contradicted");
    say_the_opposite(&test.folder.join(RUN).join("log.jsonl"));
    let (model, rules) = (model("toymin"), finished(&test));
    let _ = Run::resume(model, &test.folder, RUN, &rules, settings());
    assert_eq!(marked(&test, NAME), 1);
}

/// Tries both ways to the files, which must leave everything as it is. Returns the errors.
fn refused(test: &Test, run: Optimization) -> [String; 2] {
    let versions = versions(model("toymin"));
    let log = log_of(&test.folder, NAME);
    let before = fs::read_to_string(&log).unwrap();
    let error = run.write_unfinished(&finished(test), &versions);
    let error = error.unwrap_err();
    assert_eq!(run.finish(&finished(test), &versions), Err(error.clone()));
    assert_eq!(fs::read_to_string(&log).unwrap(), before);
    drop(run);
    let again = at_end(test, NAME).and_then(|run| run.finish(&finished(test), &versions));
    for event in ["\"proved_again\"", "\"writing\"", "\"ending\""] {
        assert!(!fs::read_to_string(&log).unwrap().contains(event));
    }
    assert!(!files_of(&finished(test), "toymin", &full(NAME)).exists());
    [error, again.unwrap_err()]
}

/// Q594: whoever else has found it, the rule is not written as proved.
#[test]
fn nothing_is_written_if_another_optimization_has_a_contradiction() {
    let test = Test::new("files-others");
    let run = test.start();
    measured(&run, "a", DOUBLE, json!([]));
    accept(&run, "a", 1).unwrap();
    let names = (RUN, SECOND);
    drop(try_start(model("toymin"), &test.folder, names, test.options.clone()).unwrap());
    let other = log_of(&test.folder, SECOND);
    let right = fs::read_to_string(&other).unwrap();

    // RUN does not have this rule, and the name does not count.
    let double = DOUBLE.replace("select double\n", "select twice\n");
    add_contradictions(&other, &[&double]);
    for error in refused(&test, run) {
        for part in ["two answers", "the optimization next", "are not written"] {
            assert!(error.contains(part), "{error}");
        }
    }
    // It continues before the log is damaged, because it does not do so afterwards (Q605).
    fs::write(&other, &right).unwrap();
    let run = at_end(&test, NAME).unwrap();
    fs::write(&other, format!("damaged\n{right}")).unwrap();
    for error in refused(&test, run) {
        let place = format!("{}: line 1: ", other.display());
        let next = "What to do next: repair or move this log, and then use `vb final-rules \
                    run/faster` or `--continue`";
        for part in ["nobody knows whether", &*place, next] {
            assert!(error.contains(part), "{error}");
        }
        assert!(!error.contains("start an optimization"), "{error}");
    }

    // What a killed program leaves, and a rule that nobody would write.
    fs::write(&other, &right).unwrap();
    let run = at_end(&test, NAME).unwrap();
    let versions = versions(model("toymin"));
    let write = || run.write_unfinished(&finished(&test), &versions);
    let cut = format!("{right}{}", &right[..20]);
    for left in ["", &right[..20], &cut] {
        fs::write(&other, left).unwrap();
        write().unwrap();
        assert_eq!(fs::read_to_string(&other).unwrap(), left);
    }
    fs::write(&other, &right).unwrap();
    add_contradictions(&other, &[base::WRONG_ADD]);
    write().unwrap();
    assert_eq!(run.not_told(), Vec::<String>::new());
    assert_eq!(marked(&test, NAME), 0);

    // One that arrives right after the logs were read: the next one who reads them marks it.
    add_contradictions(&other, &[&double]);
    let (model, rules) = (model("toymin"), finished(&test));
    let _ = Optimization::tell_run(
        model,
        &test.folder,
        (RUN, "x"),
        &rules,
        Beginning::Start { from: None },
    );
    assert_eq!(marked(&test, NAME), 1);
    let old = "are not written, and nobody may use the files that are there";
    let error = write().unwrap_err();
    assert!(
        error.contains("two answers") && error.contains(old),
        "{error}"
    );
    assert_eq!(marked(&test, NAME), 1);
    // `--continue` says it too, also if nobody could mark them.
    drop(run);
    fs::write(&other, format!("damaged\n{right}")).unwrap();
    let error = at_end(&test, NAME).map(drop).unwrap_err();
    assert!(
        error.contains("does not go on") && error.contains(old),
        "{error}"
    );
}

/// The log of an older run does not say that it wrote files.
#[test]
fn a_contradiction_of_a_run_without_files_counts() {
    let test = Test::new("files-old-run");
    let of_run = test.folder.join(RUN).join("log.jsonl");
    let text = fs::read_to_string(&of_run).unwrap();
    let lines = text.lines().map(|line| {
        let mut line: Value = serde_json::from_str(line).unwrap();
        if line["event"].get("writing").is_some() {
            line["event"] = json!({ "runner": "unpaused" });
        }
        format!("{line}\n")
    });
    let old: String = lines.collect();
    assert!(text.contains("\"writing\"") && !old.contains("\"writing\""));
    fs::write(&of_run, old).unwrap();
    let proofs = copy_files(&test);
    let before = fs::read_to_string(&proofs).unwrap();
    let run = test.start();
    add_contradictions(&of_run, &[base::ADD]);
    for error in refused(&test, run) {
        assert!(error.contains("two answers"), "{error}");
    }
    assert_eq!(fs::read_to_string(&proofs).unwrap(), before);
}

/// Q596 is about how `vb breakdown` shows such a rule. Its origin is compared in any case.
#[test]
fn a_combine_rule_has_its_origin_too() {
    let test = Test::new("files-combine");
    let run = test.start();
    together(&test, "cancel", FASTER.0, FASTER.1);
    let cancel = "combine cancel\n  (add (sub $a $b) $b)\n  $a";
    measured(&run, "a", cancel, json!([]));
    accept(&run, "a", 1).unwrap();
    let versions = versions(model("toymin"));
    run.write_unfinished(&finished(&test), &versions).unwrap();
    drop(run);
    let [rules, proofs] = read(&test, &full(NAME));
    let own = format!("llm:{RUN}/{NAME}");
    assert_eq!(origins(&proofs)["cancel"], own);
    let files = [rules.clone(), proofs.clone()];
    assert_eq!(mismatches(&test, NAME, &files), Vec::<String>::new());
    assert_eq!(proofs.matches(&own).count(), 1);
    for other in [format!("llm:{RUN}"), format!("search:{RUN}/{NAME}")] {
        let files = [rules.clone(), proofs.replace(&own, &other)];
        let found = mismatches(&test, NAME, &files);
        assert_eq!(found.len(), 1, "{other}: {found:?}");
    }
}
