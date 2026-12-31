//! The file with the proofs that a run writes beside its rules.
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::Path,
    process::Command,
};

use harness::{Run, Settings, tools::Answer};
use model::TargetModel;
use proofs::{Allowed, Origin, ProofFile};
use rules::RuleSet;
use serde_json::{Value, json};

mod common;
#[path = "common/saved.rs"]
mod saved;
use common::{LIMIT, folder, model, versions};
use saved::{RULES, RUN, found, save};

type Target = &'static TargetModel<'static>;

fn resume(model: Target, folder: &Path) -> Run<'static> {
    Run::resume(model, folder, RUN, Settings::new(LIMIT)).unwrap()
}

/// A run that has these rules from the search. The agent `a` has all entries.
fn start(model: Target, folder: &Path) -> Run<'static> {
    save(folder, &found(model, RULES));
    let run = Run::start(model, folder, RUN, Settings::new(LIMIT)).unwrap();
    run.search(LIMIT).unwrap();
    let list = run.work_list().unwrap();
    let entries: Vec<_> = list.entries.iter().map(|e| e.name.clone()).collect();
    run.assign("a", &entries).unwrap();
    run
}

/// Adds a rule, in the place of the one with this name if there is one.
fn submit(run: &Run, log: &Path, replaced: Option<&str>, rule: &str) {
    let (_, numbers) = in_log(&fs::read_to_string(log).unwrap());
    let replaces = replaced.map(|name| json!({ "name": name, "number": numbers[name] }));
    let replaces: Vec<_> = replaces.into_iter().collect();
    let answer = run.call_json(
        "a",
        "submit_rule",
        &json!({ "rules": rule, "replaces": replaces }),
    );
    assert!(
        matches!(&answer, Ok(Answer::Change(changed)) if changed.is_done),
        "{answer:?}"
    );
}

/// Where each rule comes from, and its number, read from the log alone. The evaluation of a
/// run can compare the file in the same way.
fn in_log(log: &str) -> (BTreeMap<String, Origin>, BTreeMap<String, u64>) {
    let lines: Vec<Value> = log
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let (mut origins, mut numbers) = (BTreeMap::new(), BTreeMap::new());
    for change in lines.iter().filter_map(|line| line["event"].get("changed")) {
        for removed in change["removed"].as_array().unwrap() {
            origins.remove(removed.as_str().unwrap());
            numbers.remove(removed.as_str().unwrap());
        }
        let number = change["call"].as_u64().unwrap();
        let event = &lines[usize::try_from(number).unwrap()]["event"];
        let origin = match (event.get("searched"), event.get("called")) {
            (Some(_), None) => Origin::Search(RUN.into()),
            (None, Some(_)) => Origin::Llm(RUN.into()),
            _ => panic!("{event}"),
        };
        for added in change["added"].as_array().unwrap() {
            // `select NAME` is the first line.
            let name = added.as_str().unwrap().split_whitespace().nth(1).unwrap();
            origins.insert(name.into(), origin.clone());
            numbers.insert(name.into(), number);
        }
    }
    (origins, numbers)
}

/// Reads the folder of the run as `vb generate` does without any option, which must accept
/// every rule. `None` if there is no folder.
fn written(model: Target, rules: &Path) -> Option<BTreeMap<String, Origin>> {
    let folder = rules.join("toymin").join(RUN);
    if !folder.exists() {
        return None;
    }
    let read = |name: &str| fs::read_to_string(folder.join(name)).unwrap();
    let mut set = RuleSet::parse(model, &read("toymin.rules")).unwrap();
    let file = ProofFile::read(&read("toymin.proofs")).unwrap();
    let note = file.allow(model, &versions(model), &mut set, Allowed::default());
    assert_eq!(note, Ok(String::new()));
    // In the same order, and nothing else.
    let names = set.rules.iter().map(|rule| &rule.name);
    assert!(names.eq(file.entries.iter().map(|entry| &entry.name)));
    let entries = file.entries.into_iter();
    Some(entries.map(|entry| (entry.name, entry.origin)).collect())
}

/// The search adds four rules. An agent then submits one of them again, replaces another one,
/// and adds two, before and after a stop. Wherever the log ends, the run can be finished, and
/// its files say what the log says.
#[test]
fn every_rule_says_who_added_it() {
    let model = model("toymin");
    let folder = folder("origins");
    let (log, rules) = (folder.join(RUN).join("log.jsonl"), folder.join("rules"));
    let run = start(model, &folder);
    let sub = "select sub\n  (sub $a $b)\n  SUB rd=$dst ra=$a rb=$b";
    assert!(RULES.contains(sub));
    submit(&run, &log, Some("sub"), sub);
    submit(
        &run,
        &log,
        None,
        "select copy\n  (copy $a)\n  MOV rd=$dst ra=$a",
    );
    run.write_unfinished(&rules, &versions(model)).unwrap();
    let search = || Origin::Search(RUN.into());
    let llm = || Origin::Llm(RUN.into());
    let mut expected = BTreeMap::from([
        ("add".into(), search()),
        ("sub".into(), llm()),
        ("and".into(), search()),
        ("xor".into(), search()),
        ("copy".into(), llm()),
    ]);
    assert_eq!(written(model, &rules).as_ref(), Some(&expected));
    drop(run);

    let run = resume(model, &folder);
    let other = "select other\n  (xor $a $b)\n  XOR rd=$dst ra=$a rb=$b";
    submit(&run, &log, Some("xor"), other);
    let or = "select or\n  (or $a $b)\n  OR rd=$dst ra=$a rb=$b";
    submit(&run, &log, None, or);
    run.finish(&rules, &versions(model)).unwrap();
    expected.remove("xor");
    expected.extend([("other".into(), llm()), ("or".into(), llm())]);
    assert_eq!(written(model, &rules).as_ref(), Some(&expected));
    drop(run);

    let all = fs::read_to_string(&log).unwrap();
    let files = rules.join("toymin").join(RUN);
    let mut tried = 0;
    for (end, _) in all.match_indices('\n') {
        let cut = &all[..=end];
        // The folder is as after one of the earlier lines, or was never written.
        let lines = cut.lines().map(|line| serde_json::from_str(line).unwrap());
        let mut states: Vec<Option<Value>> = vec![None];
        states.extend(lines.filter_map(|line: Value| {
            let files = line["event"].get("writing")?.get("files")?;
            Some(Some(files.clone()))
        }));
        for state in states {
            fs::write(&log, cut).unwrap();
            let _ = fs::remove_dir_all(&files);
            for (name, text) in state.iter().flat_map(|files| files.as_object().unwrap()) {
                fs::create_dir_all(&files).unwrap();
                fs::write(files.join(name), text.as_str().unwrap()).unwrap();
            }
            let run = resume(model, &folder);
            run.search(LIMIT).unwrap();
            run.finish(&rules, &versions(model)).unwrap();
            let (origins, _) = in_log(&fs::read_to_string(&log).unwrap());
            assert_eq!(written(model, &rules), Some(origins), "after {end}");
            tried += 1;
        }
    }
    assert!(tried > 20, "{tried}");
}

const KILLED: &str = "VB_TEST_KILLED_WRITING";

/// Not a test of its own: the process that the next test kills.
#[test]
fn writing_that_is_killed() {
    let Some(folder) = env::var_os(KILLED) else {
        return;
    };
    let folder = Path::new(&folder);
    let model = model("toymin");
    let run = resume(model, folder);
    // Each time with another rule, so that the files are always new.
    for round in 0.. {
        let (a, b) = [("a", "b"), ("b", "a")][round % 2];
        let or = format!("select or\n  (or $a $b)\n  OR rd=$dst ra=${a} rb=${b}");
        submit(&run, &folder.join(RUN).join("log.jsonl"), Some("or"), &or);
        let written = run.write_unfinished(&folder.join("rules"), &versions(model));
        written.unwrap();
    }
}

/// The rules never have the proofs of others, and none of the two files is there alone.
#[test]
fn a_killed_run_leaves_rules_with_their_proofs() {
    let model = model("toymin");
    let folder = folder("killed-writing");
    let rules = folder.join("rules");
    let run = start(model, &folder);
    let or = "select or\n  (or $a $b)\n  OR rd=$dst ra=$a rb=$b";
    submit(&run, &folder.join(RUN).join("log.jsonl"), None, or);
    drop(run);
    let mut seen = BTreeSet::new();
    for round in 0..10 {
        let mut command = Command::new(env::current_exe().unwrap());
        command.args(["writing_that_is_killed", "--exact"]);
        let mut child = command.env(KILLED, &folder).spawn().unwrap();
        // Just when it writes new files, or removes the old ones.
        let what = ["new", "old"][round % 2];
        let place = rules.join("toymin").join(format!(".{RUN}.{what}"));
        while !place.exists() && child.try_wait().unwrap().is_none() {}
        child.kill().unwrap();
        assert!(!child.wait().unwrap().success());
        let is_there = written(model, &rules).is_some();
        seen.insert((is_there, place.exists()));
        let run = resume(model, &folder);
        run.write_unfinished(&rules, &versions(model)).unwrap();
        assert!(written(model, &rules).is_some());
    }
    println!("whether the folder was there, and the one beside it: {seen:?}");
    assert!(seen.len() > 1, "{seen:?}");
}
