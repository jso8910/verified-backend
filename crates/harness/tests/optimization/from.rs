//! An optimization that starts with the rules that a stopped one has accepted.
use harness::log::{Contradiction, Optimizes};

use super::{
    accepting::{FASTER, accept, measured, together},
    measuring::Test,
    *,
};

/// Starts `name` from the optimization `from`, and gives its first line.
fn try_after(test: &Test, from: &str, name: &str) -> Result<Optimization<'static>, String> {
    let _only = only_start();
    Optimization::start_after(
        model("toymin"),
        &test.folder,
        (RUN, from, name),
        &test.folder.join("rules"),
        settings(),
        test.options.clone(),
    )
}

fn error_after(test: &Test, from: &str, name: &str) -> String {
    try_after(test, from, name).map(|_| ()).unwrap_err()
}

fn log_of(folder: &Path, name: &str) -> PathBuf {
    folder.join(RUN).join(name).join("log.jsonl")
}

fn first_line(folder: &Path, name: &str) -> Optimizes {
    let text = fs::read_to_string(log_of(folder, name)).unwrap();
    let line: Line = serde_json::from_str(text.lines().next().unwrap()).unwrap();
    match line.event {
        Event::Optimizes(first) => *first,
        other => panic!("{other:?}"),
    }
}

/// The optimization and the line that a rule is from.
fn source(first: &Optimizes, name: &str) -> (Option<String>, u64) {
    let start = format!("select {name}\n");
    let mut rules = first.rules.iter();
    let rule = rules.find(|rule| rule.text.starts_with(&start));
    let rule = rule.unwrap_or_else(|| panic!("no {name}"));
    (rule.optimization.clone(), rule.line)
}

/// The line of the only submission.
fn submitted(folder: &Path, name: &str) -> u64 {
    let text = fs::read_to_string(log_of(folder, name)).unwrap();
    let lines = text.lines().map(|line| serde_json::from_str(line).unwrap());
    let calls = lines.filter_map(|line: Line| match line.event {
        Event::Changed(change) => Some(change.call()),
        _ => None,
    });
    let calls: Vec<_> = calls.collect();
    assert_eq!(calls.len(), 1);
    calls[0]
}

#[test]
fn starts_with_what_a_stopped_one_accepted() {
    let test = Test::new("from");
    let run = test.start();
    measured(&run, "a", DOUBLE, json!([]));
    accept(&run, "a", 1).unwrap();
    // Measured, and never accepted.
    measured(&run, "b", SUB_ADD, json!([]));
    let error = error_after(&test, NAME, "next");
    assert!(error.contains("another program"), "{error}");
    let accepted = run.rules().unwrap();
    drop(run);

    let next = try_after(&test, NAME, "next").unwrap();
    assert_eq!(next.rules().unwrap(), accepted);
    let [old, new] = [NAME, "next"].map(|name| first_line(&test.folder, name));
    assert_eq!(
        (old.from.as_deref(), new.from.as_deref()),
        (None, Some(NAME))
    );
    assert_eq!(new.rules.len(), old.rules.len() + 1);
    let double = (Some(NAME.to_owned()), submitted(&test.folder, NAME));
    assert_eq!(source(&new, "double"), double);
    // This one is still a rule of the run.
    assert_eq!(source(&new, "add"), source(&old, "add"));
    assert_eq!(source(&new, "add").0, None);

    // It is a start of its own: the agents of the first one are not there.
    next.begin("a", Some("all")).unwrap();
    note(&next, "a", "idea", "text");
    together(&test, "double+add_sub", FASTER.0, FASTER.1);
    measured(&next, "a", ADD_SUB, json!([]));
    let answer = accept(&next, "a", 1).unwrap();
    assert_eq!(answer["is_accepted"], true, "{answer}");
    drop(next);
    drop(try_after(&test, "next", "third").unwrap());
    let third = first_line(&test.folder, "third");
    assert_eq!(source(&third, "double"), double);
    let add_sub = (Some("next".to_owned()), submitted(&test.folder, "next"));
    assert_eq!(source(&third, "add_sub"), add_sub);

    // Another one that starts from the run sees nothing of all this.
    let names = (RUN, "fresh");
    let fresh = try_start(model("toymin"), &test.folder, names, test.options.clone());
    drop(fresh.unwrap());
    let fresh = first_line(&test.folder, "fresh");
    assert_eq!((fresh.from, fresh.rules), (None, old.rules));
}

#[test]
fn starts_only_from_a_right_and_stopped_one() {
    let test = Test::new("from-wrong");
    let error = error_after(&test, NAME, NAME);
    assert!(error.contains("from itself"), "{error}");
    let error = error_after(&test, NAME, "next");
    assert!(error.contains("has no optimization"), "{error}");
    assert!(!test.folder.join(RUN).join(NAME).exists());
    drop(test.start());

    let log = log_of(&test.folder, NAME);
    let right = fs::read_to_string(&log).unwrap();
    let with = |event: Event| {
        let number = right.lines().count() as u64;
        let line = Line {
            number,
            milliseconds: 0,
            event,
        };
        format!("{right}{}\n", serde_json::to_string(&line).unwrap())
    };
    let contradicted = Contradiction {
        reason: "two answers".into(),
        ..serde_json::from_value(json!({ "rule": ADD_SUB, "reason": "" })).unwrap()
    };
    for (text, expected) in [
        (with(Event::Finished), "has ended normally"),
        (with(Event::Contradicted(vec![contradicted])), "two answers"),
        (String::new(), "has not started"),
        (
            right.replacen(r#""run":"run""#, r#""run":"other""#, 1),
            "belongs to the run other",
        ),
    ] {
        fs::write(&log, &text).unwrap();
        let error = error_after(&test, NAME, "next");
        assert!(error.contains(expected), "{error}");
        assert_eq!(fs::read_to_string(&log).unwrap(), text);
    }
    fs::write(&log, right).unwrap();
    // The same name works once nothing is wrong.
    drop(try_after(&test, NAME, "next").unwrap());
}

/// Copies the files of the finished run, and gives the one with the proofs.
fn copy_files(test: &Test) -> PathBuf {
    let files = Path::new("rules/toymin").join(RUN);
    let to = test.folder.join(&files);
    fs::create_dir_all(&to).unwrap();
    for file in fs::read_dir(finished_run().join(&files)).unwrap() {
        let file = file.unwrap();
        fs::copy(file.path(), to.join(file.file_name())).unwrap();
    }
    to.join("toymin.proofs")
}

/// Changes the first answer of the prover in this log.
fn say_the_opposite(log: &Path) {
    let old = fs::read_to_string(log).unwrap();
    let new = old.replacen(r#""answer":"proved""#, r#""answer":"wrong""#, 1);
    assert_ne!(old, new);
    fs::write(log, new).unwrap();
}

/// The rules in the contradictions of a log.
fn contradicted(log: &Path) -> Vec<String> {
    let text = fs::read_to_string(log).unwrap();
    let lines = text.lines().map(|line| serde_json::from_str(line).unwrap());
    let all = lines.filter_map(|line: Line| match line.event {
        Event::Contradicted(all) => Some(all),
        _ => None,
    });
    all.flatten().map(|why| why.rule).collect()
}

/// Q317: whoever finds it, the run must know it.
#[test]
fn the_run_hears_of_a_contradiction() {
    for from in [None, Some(NAME)] {
        let test = Test::new(&format!("from-contradicted-{}", from.is_some()));
        let proofs = copy_files(&test);
        let of_run = test.folder.join(RUN).join("log.jsonl");
        let start = |name| match from {
            Some(from) => try_after(&test, from, name),
            None => {
                let names = (RUN, name);
                try_start(model("toymin"), &test.folder, names, test.options.clone())
            }
        };
        if from.is_some() {
            drop(test.start());
        }
        let changed = from.map_or(of_run.clone(), |name| log_of(&test.folder, name));
        say_the_opposite(&changed);
        let error = start("next").map(|_| ()).unwrap_err();
        assert!(!error.contains("Also"), "{error}");
        let rules = contradicted(&changed);
        assert_eq!(rules.len(), 1);
        assert_eq!(contradicted(&of_run), rules);
        let text = fs::read_to_string(&proofs).unwrap();
        assert_eq!(text.matches("wrong contradicted").count(), 1, "{text}");
        // So nobody starts from it any more.
        let names = (RUN, "fresh");
        let fresh = try_start(model("toymin"), &test.folder, names, test.options.clone());
        assert!(fresh.is_err());
    }
}

/// The rule is from an optimization before the one that is the start.
#[test]
fn an_earlier_optimization_hears_of_a_contradiction() {
    let test = Test::new("from-contradicted-earlier");
    let run = test.start();
    measured(&run, "a", DOUBLE, json!([]));
    accept(&run, "a", 1).unwrap();
    drop(run);
    drop(try_after(&test, NAME, "next").unwrap());
    let next = log_of(&test.folder, "next");
    let lines = fs::read_to_string(&next).unwrap();
    let mut lines: Vec<Value> = lines
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let proofs = lines[0]["event"]["optimizes"]["proofs"].as_array_mut();
    let mut proofs = proofs.unwrap().iter_mut();
    let double = proofs.find(|proof| proof["text"].as_str().unwrap().contains("select double\n"));
    double.unwrap()["answer"] = "wrong".into();
    let lines: Vec<_> = lines.iter().map(Value::to_string).collect();
    fs::write(&next, lines.join("\n") + "\n").unwrap();

    error_after(&test, "next", "third");
    let rules = contradicted(&next);
    assert!(
        rules.len() == 1 && rules[0].starts_with("select double\n"),
        "{rules:?}"
    );
    assert_eq!(contradicted(&log_of(&test.folder, NAME)), rules);
    // The run never had this rule.
    assert_eq!(
        contradicted(&test.folder.join(RUN).join("log.jsonl")),
        [""; 0]
    );
}

/// The run is made again under the same name with another rule, or a rule is from nowhere.
#[test]
fn every_rule_must_be_where_it_is_from() {
    let test = Test::new("from-origins");
    let run = test.start();
    measured(&run, "a", DOUBLE, json!([]));
    accept(&run, "a", 1).unwrap();
    drop(run);
    drop(try_after(&test, NAME, "next").unwrap());
    let of_run = test.folder.join(RUN).join("log.jsonl");
    let [first, next] = [NAME, "next"].map(|name| log_of(&test.folder, name));
    let resume = |name: &str| {
        let names = (RUN, name);
        try_resume(model("toymin"), &test.folder, names, test.options.clone()).map(|_| ())
    };
    let source = |rule: &str| format!(r"select {rule}\n");
    for (log, rule) in [(&of_run, "add"), (&first, "double"), (&next, "add")] {
        let right = fs::read_to_string(log).unwrap();
        let wrong = right.replace(&source(rule), &source("plus"));
        assert_ne!(right, wrong);
        fs::write(log, &wrong).unwrap();
        for error in [
            error_after(&test, "next", "third"),
            resume("next").unwrap_err(),
        ] {
            assert!(error.contains("where it should be from"), "{error}");
        }
        assert_eq!(fs::read_to_string(log).unwrap(), wrong);
        fs::write(log, right).unwrap();
    }
    drop(try_after(&test, "next", "third").unwrap());
    resume("next").unwrap();
}

/// Q317, at `--continue`: the run hears of it, also if this was not possible at first.
#[test]
fn the_run_hears_of_a_contradiction_at_continue() {
    let test = Test::new("continue-contradicted");
    let proofs = copy_files(&test);
    drop(test.start());
    let own = log_of(&test.folder, NAME);
    say_the_opposite(&own);
    let folder = test.folder.join(RUN);
    let of_run = folder.join("log.jsonl");
    let resume = || {
        let names = (RUN, NAME);
        let run = try_resume(model("toymin"), &test.folder, names, test.options.clone());
        run.map(|_| ()).unwrap_err()
    };
    let locked = harness::log::Log::open(&folder).unwrap();
    let error = resume();
    let rules = contradicted(&own);
    assert_eq!(rules.len(), 1);
    for part in [
        "another program uses this run",
        "run does not know this yet",
        &rules[0],
    ] {
        assert!(error.contains(part), "{error}");
    }
    assert_eq!(contradicted(&of_run), [""; 0]);
    drop(locked);
    // The second time, everything is there already.
    for _ in 0..2 {
        let error = resume();
        assert!(!error.contains("Also"), "{error}");
        assert_eq!(contradicted(&of_run), rules);
        let text = fs::read_to_string(&proofs).unwrap();
        assert_eq!(text.matches("wrong contradicted").count(), 1, "{text}");
    }
    assert_eq!(contradicted(&own), rules);
}
