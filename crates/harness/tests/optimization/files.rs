//! An optimization writes its rules into files, each with its true origin (Q452, Q573 to Q577).
use std::{borrow::Cow, collections::BTreeMap};

use harness::{INCOMPLETE, files_of, lines_in, origin_mismatches};
use proofs::ProofFile;

use super::{
    accepting::{FASTER, accept, measured, measured_in_steps, together},
    from::{add_contradictions, log_of, try_after},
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

/// Opens it only to write its files.
fn at_end(test: &Test, name: &str) -> Result<Optimization<'static>, String> {
    let _only = only_start();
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
            let events = names(&now);
            // After the end, a start only says that it was there.
            let last = match count == lines.len() {
                true => &["finished", "continued"][..],
                false => &["ending", "finished"],
            };
            assert!(
                events.ends_with(
                    &last
                        .iter()
                        .map(|&name| name.into())
                        .collect::<Vec<String>>()
                ),
                "{count}: {events:?}"
            );
            assert_eq!(now.matches("\"finished\"}\n").count(), 1);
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
        let _only = only_start();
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

    let marked = |name: &str| {
        let text = fs::read_to_string(
            files_of(&finished(&test), "toymin", &full(name)).join("toymin.proofs"),
        );
        text.unwrap().matches("wrong contradicted").count()
    };
    let tell = || {
        let (model, rules) = (model("toymin"), finished(&test));
        Optimization::tell_run(model, &test.folder, (RUN, "x"), &rules, false)
    };
    assert_eq!(tell(), Ok(vec![]));
    assert_eq!((marked(NAME), marked(SECOND)), (0, 0));
    add_contradictions(&log_of(&test.folder, "third"), &[DOUBLE]);
    let _ = tell();
    assert_eq!((marked(NAME), marked(SECOND)), (0, 1));
    assert!(!files_of(&finished(&test), "toymin", &full("third")).exists());

    // The name of the rule does not count.
    let add = base::ADD.replace("select add\n", "select another\n");
    add_contradictions(&log_of(&test.folder, "third"), &[&add]);
    let _ = tell();
    assert_eq!((marked(NAME), marked(SECOND)), (1, 2));
    // Nobody can write its files as right again.
    let error = at_end(&test, SECOND).map(drop).unwrap_err();
    assert!(error.contains("two answers"), "{error}");
    assert_eq!(marked(SECOND), 2);
}
