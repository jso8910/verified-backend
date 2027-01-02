//! An optimization that starts with the rules that a stopped one has accepted.
use std::{
    env,
    fs::Permissions,
    io::{Read, Write},
    os::unix::fs::PermissionsExt,
    process::{Command, Stdio},
};

use harness::log::{Contradiction, Log, Optimizes};

use super::{
    accepting::{FASTER, accept, measured, measured_in_steps, together},
    base::small_finished_run,
    in_steps::{TRUE, facts, steps},
    measuring::Test,
    *,
};

/// Starts `name` from the optimization `from`, and gives its first line.
pub fn try_after(test: &Test, from: &str, name: &str) -> Result<Optimization<'static>, String> {
    let _starting = one_start();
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

pub fn log_of(folder: &Path, name: &str) -> PathBuf {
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
    let test = Test::with_all_rules("from");
    let run = test.start();
    let proofs = steps("double", TRUE);
    measured_in_steps(&run, "a", DOUBLE, json!([]), Some(&proofs));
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
    assert_eq!(facts(&next, "a"), [], "facts of another optimization");
    together(&test, "double+add_sub", FASTER.0, FASTER.1);
    measured(&next, "a", ADD_SUB, json!([]));
    let answer = accept(&next, "a", 1).unwrap();
    assert_eq!(answer["is_accepted"], true, "{answer}");
    drop(next);
    drop(try_after(&test, "next", "third").unwrap());
    let third = first_line(&test.folder, "third");
    assert_eq!(source(&third, "double"), double);
    assert_eq!(old.steps.len(), 1);
    // Together with those of the rule that the first one accepted.
    assert_eq!(new.steps.len(), 2);
    assert!(new.steps["double"].contains("fact secret"));
    assert!(
        old.steps
            .iter()
            .all(|(rule, steps)| new.steps[rule] == *steps)
    );
    assert_eq!(third.steps, new.steps);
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
pub fn copy_files(test: &Test) -> PathBuf {
    let files = Path::new("rules/toymin").join(RUN);
    let to = test.folder.join(&files);
    fs::create_dir_all(&to).unwrap();
    for file in fs::read_dir(small_finished_run().join(&files)).unwrap() {
        let file = file.unwrap();
        fs::copy(file.path(), to.join(file.file_name())).unwrap();
    }
    to.join("toymin.proofs")
}

/// Changes the first answer of the prover in this log.
pub fn say_the_opposite(log: &Path) {
    let old = fs::read_to_string(log).unwrap();
    let new = old.replacen(r#""answer":"proved""#, r#""answer":"wrong""#, 1);
    assert_ne!(old, new);
    fs::write(log, new).unwrap();
}

/// Changes each "proved" about the rule with this text in this log.
pub fn say_wrong(log: &Path, rule: &str) {
    fn change(value: &mut Value, rule: &str, count: &mut usize) {
        if value["text"] == rule && value["answer"] == "proved" {
            value["answer"] = "wrong".into();
            *count += 1;
        }
        match value {
            Value::Array(all) => all.iter_mut().for_each(|one| change(one, rule, count)),
            Value::Object(all) => all.values_mut().for_each(|one| change(one, rule, count)),
            _ => {}
        }
    }
    let lines = fs::read_to_string(log).unwrap();
    let lines = lines
        .lines()
        .map(|line| serde_json::from_str(line).unwrap());
    let mut lines: Vec<Value> = lines.collect();
    let mut count = 0;
    lines
        .iter_mut()
        .for_each(|line| change(line, rule, &mut count));
    assert!(count > 0, "{}", log.display());
    let lines: Vec<_> = lines.iter().map(Value::to_string).collect();
    fs::write(log, lines.join("\n") + "\n").unwrap();
}

/// The text of a rule that an optimization starts with.
fn text_of(first: &Optimizes, name: &str) -> String {
    let start = format!("select {name}\n");
    let mut rules = first.rules.iter();
    let rule = rules.find(|rule| rule.text.starts_with(&start));
    rule.unwrap_or_else(|| panic!("no {name}")).text.clone()
}

/// As if somebody had found two answers about each of these rules.
pub fn add_contradictions(log: &Path, rules: &[&str]) {
    let old = fs::read_to_string(log).unwrap();
    let all = rules.iter().map(|rule| -> Contradiction {
        serde_json::from_value(json!({ "rule": rule, "reason": "two answers" })).unwrap()
    });
    let line = Line {
        number: old.lines().count() as u64,
        milliseconds: 0,
        event: Event::Contradicted(all.collect()),
    };
    let line = serde_json::to_string(&line).unwrap();
    fs::write(log, format!("{old}{line}\n")).unwrap();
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
    say_wrong(&next, &text_of(&first_line(&test.folder, "next"), "double"));

    // The log that must hear of it is locked. This is no reason against a start from RUN, but
    // whoever starts it hears of it.
    let tell = || {
        let finished = test.folder.join("rules");
        Optimization::tell_run(
            model("toymin"),
            &test.folder,
            (RUN, "x"),
            &finished,
            Beginning::Start { from: None },
        )
    };
    let before = fs::read_to_string(&next).unwrap();
    add_contradictions(
        &next,
        &[&text_of(&first_line(&test.folder, "next"), "double")],
    );
    let lock = Log::open(&test.folder.join(RUN).join(NAME)).unwrap();
    let problems = tell().unwrap();
    let [problem] = &problems[..] else {
        panic!("{problems:?}");
    };
    for part in [
        &*format!("the optimization {NAME} does not know this yet"),
        "What to do next",
        "This also writes what is missing",
    ] {
        assert!(problem.contains(part), "{problem}");
    }
    drop(lock);
    fs::write(&next, before).unwrap();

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

/// NAME has replaced the rule `add` of RUN, so an optimization that starts from there does not
/// have it. An agent submits it again, and gets another answer than RUN.
#[test]
fn the_run_hears_of_another_answer_about_a_rule_that_was_replaced() {
    for case in ["at a start", "at --continue", "only in the log"] {
        let test = Test::new(&format!("contradicted-{}", case.replace(' ', "-")));
        let proofs = copy_files(&test);
        let run = test.start();
        let add = text_of(&first_line(&test.folder, NAME), "add");
        let swapped = "select swapped\n  (add $a $b)\n  ADD rd=$dst ra=$b rb=$a";
        together(&test, "swapped", FASTER.0, FASTER.1);
        measured(&run, "a", swapped, json!([id(&run, "a", "add")]));
        accept(&run, "a", 1).unwrap();
        drop(run);
        let of_run = test.folder.join(RUN).join("log.jsonl");
        // The answer now is right, so the one before must be wrong. NAME has the same one, or
        // the start would find it already.
        let change_run = || {
            say_wrong(&of_run, &add);
            say_wrong(&log_of(&test.folder, NAME), &add);
        };
        if case == "at a start" {
            change_run();
        }
        let mut next = try_after(&test, NAME, "next").unwrap();
        assert!(!next.rules().unwrap().contains("select add\n"));
        next.begin("a", Some("all")).unwrap();
        note(&next, "a", "idea", "text");
        if case == "at --continue" {
            drop(next);
            change_run();
            let names = (RUN, "next");
            next = try_resume(model("toymin"), &test.folder, names, test.options.clone()).unwrap();
        }
        // The name does not count.
        let again = add.replacen("select add\n", "select again\n", 1);
        let old = json!([id(&next, "a", "swapped")]);
        let own = log_of(&test.folder, "next");
        if case == "only in the log" {
            measured(&next, "a", &again, old);
            drop(next);
            // The program was killed before it wrote the contradiction.
            say_wrong(&own, &again);
        } else {
            submit(&next, "a", &again, old).unwrap();
            let error = loop {
                match next.work() {
                    Ok(is_done) => assert!(is_done, "{case}"),
                    Err(error) => break error,
                }
            };
            for part in ["`again` contradict", " of the log of the run run. The same"] {
                assert!(error.contains(part), "{case}: {error}");
            }
            assert_eq!(contradicted(&own), [&*again], "{case}");
            assert_eq!(contradicted(&of_run), [&*add], "{case}");
        }
        let new = || {
            let names = (RUN, "new");
            try_start(model("toymin"), &test.folder, names, test.options.clone())
        };
        // Everything is written once.
        for _ in 0..2 {
            let error = new().map(|_| ()).unwrap_err();
            assert!(error.contains("SERIOUS MISTAKE"), "{case}: {error}");
            assert!(!error.contains("Also"), "{case}: {error}");
            assert_eq!(contradicted(&own), [&*again], "{case}");
            assert_eq!(contradicted(&of_run), [&*add], "{case}");
            let text = fs::read_to_string(&proofs).unwrap();
            assert_eq!(text.matches("wrong contradicted").count(), 1, "{text}");
        }
    }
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

const LOCKED: &str = "VB_TEST_LOCKED_RUN";
const HAS_LOCK: &str = "the log is locked";

/// Not a test of its own: the process that has the lock in the next test, until its input ends.
#[test]
fn process_that_locks_a_log() {
    let Some(folder) = env::var_os(LOCKED) else {
        return;
    };
    let _log = Log::open(Path::new(&folder)).unwrap();
    println!("{HAS_LOCK}");
    std::io::stdout().flush().unwrap();
    std::io::stdin().read_to_end(&mut vec![]).unwrap();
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
    // Another process has the lock.
    let mut other = Command::new(env::current_exe().unwrap())
        .args(["process_that_locks_a_log", "--nocapture"])
        .env(LOCKED, &folder)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut output = other.stdout.take().unwrap();
    let mut heard = String::new();
    while !heard.contains(HAS_LOCK) {
        let mut byte = [0];
        assert_eq!(output.read(&mut byte).unwrap(), 1, "{heard}");
        heard.push(byte[0].into());
    }
    let error = resume();
    let rules = contradicted(&own);
    assert_eq!(rules.len(), 1);
    for part in [
        "another program uses this run",
        "run does not know this yet",
        &rules[0],
        "What to do next",
    ] {
        assert!(error.contains(part), "{error}");
    }
    assert_eq!(contradicted(&of_run), [""; 0]);
    // The proofs do not wait for the log.
    let text = fs::read_to_string(&proofs).unwrap();
    assert_eq!(text.matches("wrong contradicted").count(), 1, "{text}");
    drop(other.stdin.take());
    // It ends its test first.
    output.read_to_string(&mut heard).unwrap();
    assert!(other.wait().unwrap().success(), "{heard}");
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

/// Q605 and Q619: nobody works on rules that the final files cannot have, neither in the same
/// optimization nor in one that starts with them. Nothing is in the log then, so nothing is spent.
#[test]
fn nobody_works_with_a_rule_that_another_optimization_contradicts() {
    let test = Test::new("continue-others");
    let run = test.start();
    measured(&run, "a", DOUBLE, json!([]));
    accept(&run, "a", 1).unwrap();
    // It also replaces a rule of RUN.
    let swapped = "select swapped\n  (add $a $b)\n  ADD rd=$dst ra=$b rb=$a";
    let old = ["double", "add"].map(|name| id(&run, "a", name));
    measured(&run, "a", &format!("{ADD_SUB}\n\n{swapped}"), json!(old));
    accept(&run, "a", 2).unwrap();
    drop(run);
    let names = (RUN, "next");
    drop(try_start(model("toymin"), &test.folder, names, test.options.clone()).unwrap());
    let other = log_of(&test.folder, "next");
    let own = log_of(&test.folder, NAME);
    let right = fs::read_to_string(&other).unwrap();
    let resume = || {
        let names = (RUN, NAME);
        try_resume(model("toymin"), &test.folder, names, test.options.clone()).map(|_| ())
    };
    let refused = || {
        let before = fs::read_to_string(&own).unwrap();
        let error = resume().unwrap_err();
        for part in [
            "run/faster does not go on",
            "its final rules are not written",
        ] {
            assert!(error.contains(part), "{error}");
        }
        let from = error_after(&test, NAME, "new");
        // The command asks this first, before it looks for a compiler or for programs.
        let finished = test.folder.join("rules");
        let beginning = Beginning::Start { from: Some(NAME) };
        let told = Optimization::tell_run(
            model("toymin"),
            &test.folder,
            (RUN, "new"),
            &finished,
            beginning,
        );
        assert_eq!(told.unwrap_err(), from);
        assert!(!log_of(&test.folder, "new").exists());
        assert_eq!(fs::read_to_string(&own).unwrap(), before);
        [error, from]
    };

    // Neither the name of the rule nor those of its values count.
    let renamed = ADD_SUB
        .replace("select add_sub", "select x")
        .replace("$a", "$x");
    assert_ne!(renamed, ADD_SUB);
    for rule in [ADD_SUB, &renamed] {
        fs::write(&other, &right).unwrap();
        add_contradictions(&other, &[rule]);
        let errors = refused();
        for error in &errors {
            for part in ["two answers", "the optimization next"] {
                assert!(error.contains(part), "{error}");
            }
        }
        let start = "run/new does not start with the rules of run/faster, because there is a \
                     contradiction about one of them: ";
        assert!(errors[1].starts_with(start), "{}", errors[1]);
    }
    fs::write(&other, format!("damaged\n{right}")).unwrap();
    let [error, from] = refused();
    let place = format!("{}: line 1: ", other.display());
    for part in ["nobody knows whether", &*place] {
        assert!(
            error.contains(part) && from.contains(part),
            "{error}\n{from}"
        );
    }
    assert!(error.contains("repair or move this log"), "{error}");

    // It never had the first rule, and it has replaced the second one.
    for (rule, name) in [(base::WRONG_ADD, "third"), (DOUBLE, "fourth")] {
        fs::write(&other, &right).unwrap();
        add_contradictions(&other, &[rule]);
        resume().unwrap();
        drop(try_after(&test, NAME, name).unwrap());
    }
    // RUN still has this one (Q475). Last, because the log of RUN has the contradiction then.
    fs::write(&other, &right).unwrap();
    add_contradictions(&other, &[base::ADD]);
    let before = fs::read_to_string(&own).unwrap();
    let error = resume().unwrap_err();
    for part in ["two answers", "the optimization next"] {
        assert!(error.contains(part), "{error}");
    }
    assert_eq!(fs::read_to_string(&own).unwrap(), before);
}

/// The program is killed between any two of the files, or cannot write some of them. The next
/// start completes the others, whichever it is, and before anything else can refuse.
#[test]
fn the_next_start_completes_what_a_stop_has_left_out() {
    let mut test = Test::new("contradicted-between");
    let proofs = copy_files(&test);
    let run = test.start();
    measured(&run, "a", DOUBLE, json!([]));
    accept(&run, "a", 1).unwrap();
    drop(run);
    drop(try_after(&test, NAME, "next").unwrap());
    let own = log_of(&test.folder, "next");
    let logs = [
        test.folder.join(RUN).join("log.jsonl"),
        log_of(&test.folder, NAME),
    ];
    let first = first_line(&test.folder, "next");
    let (add, double) = (text_of(&first, "add"), text_of(&first, "double"));
    add_contradictions(&own, &[&add, &double]);
    // The tool can have been corrected since.
    let versions = &mut test.options.versions;
    versions.insert("the compiler".into(), "new".into());

    let files = [&logs[0], &logs[1], &proofs];
    let before = files.map(|file| fs::read_to_string(file).unwrap());
    let mut after = None;
    let marked = before[2]
        .lines()
        .map(|line| match line.starts_with("add ") {
            true => {
                let words: Vec<_> = line.split(' ').collect();
                let [name, hash, .., origin] = words[..] else {
                    panic!("{line}");
                };
                format!("{name} {hash} wrong contradicted {origin}\n")
            }
            false => format!("{line}\n"),
        });
    let marked: String = marked.collect();
    for start in ["--from", "--continue", "without options"] {
        // Each of the three files is written already or not.
        for written in 0..8 {
            for (index, file) in files.iter().enumerate() {
                let is_written = written >> index & 1 == 1;
                match &after {
                    Some(after) if is_written => {
                        let after: &[String; 3] = after;
                        fs::write(file, &after[index]).unwrap();
                    }
                    _ => fs::write(file, &before[index]).unwrap(),
                }
            }
            let names = |name| (RUN, name);
            let (model, options) = (model("toymin"), test.options.clone());
            let result = match start {
                "--from" => try_after(&test, "next", "new"),
                "--continue" => try_resume(model, &test.folder, names("next"), options),
                _ => try_start(model, &test.folder, names("new"), options),
            };
            let error = result.map(|_| ()).unwrap_err();
            assert!(error.contains("two answers"), "{start} {written}: {error}");
            assert!(!error.contains("Also"), "{start} {written}: {error}");
            assert_eq!(contradicted(&logs[0]), [&*add], "{start} {written}");
            assert_eq!(contradicted(&logs[1]), [&*double], "{start} {written}");
            let now = files.map(|file| fs::read_to_string(file).unwrap());
            assert_eq!(now[2], marked, "{start} {written}");
            after.get_or_insert(now);
            assert!(!log_of(&test.folder, "new").exists());
        }
    }
}

/// Q475: RUN has heard of a contradiction since, about any of its rules.
#[test]
fn no_optimization_continues_after_the_run_was_contradicted() {
    let test = Test::new("contradicted-run");
    let proofs = copy_files(&test);
    drop(test.start());
    let own = log_of(&test.folder, NAME);
    let of_run = test.folder.join(RUN).join("log.jsonl");
    let resume = || {
        let names = (RUN, NAME);
        try_resume(model("toymin"), &test.folder, names, test.options.clone()).map(|_| ())
    };
    resume().unwrap();
    // The own log has nothing against its rules.
    add_contradictions(&of_run, &[&text_of(&first_line(&test.folder, NAME), "add")]);
    let names = (RUN, "new");
    let new = try_start(model("toymin"), &test.folder, names, test.options.clone());
    let why = new.map(|_| ()).unwrap_err();
    let before = [&own, &of_run, &proofs].map(|file| fs::read_to_string(file).unwrap());
    assert_eq!(resume().unwrap_err(), why);
    let after = [&own, &of_run, &proofs].map(|file| fs::read_to_string(file).unwrap());
    assert_eq!(before, after);
}

/// Q484: then nobody knows whether the prover contradicts itself about a rule of RUN. What a
/// program leaves that was killed is no reason.
#[test]
fn no_start_beside_a_damaged_log() {
    let test = Test::new("contradicted-unreadable");
    drop(test.start());
    let log = log_of(&test.folder, NAME);
    let right = fs::read_to_string(&log).unwrap();
    let start = |name: &str| {
        let names = (RUN, name);
        try_start(model("toymin"), &test.folder, names, test.options.clone()).map(|_| ())
    };
    fs::write(&log, format!("damaged\n{right}")).unwrap();
    let error = start("new").unwrap_err();
    let place = format!("{}: line 1: ", log.display());
    for part in ["nobody knows whether", &*place] {
        assert!(error.contains(part), "{error}");
    }
    let cut = format!("{right}{}", &right[..20]);
    for (name, left) in [("empty", ""), ("first", &right[..20]), ("later", &cut)] {
        fs::write(&log, left).unwrap();
        start(name).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(fs::read_to_string(&log).unwrap(), left);
    }
}

/// Nobody knows what is in it either.
#[test]
fn no_start_beside_a_folder_that_nobody_may_open() {
    let test = Test::new("contradicted-no-permission");
    drop(test.start());
    let folder = test.folder.join(RUN).join(NAME);
    let allow = |mode| fs::set_permissions(&folder, Permissions::from_mode(mode)).unwrap();
    allow(0o000);
    let new = try_start(
        model("toymin"),
        &test.folder,
        (RUN, "new"),
        test.options.clone(),
    );
    // So that the folder can be removed.
    allow(0o700);
    let error = new.map(|_| ()).unwrap_err();
    let place = format!("{}: ", log_of(&test.folder, NAME).display());
    for part in ["nobody knows whether", &*place] {
        assert!(error.contains(part), "{error}");
    }
}

/// Nobody can read the rules with another ISA, so this says nothing about a contradiction.
#[test]
fn another_isa_is_no_contradiction() {
    let test = Test::new("contradicted-isa");
    drop(test.start());
    let (other, options) = (model("toyflags"), || test.options.clone());
    let new = try_start(other, &test.folder, (RUN, "new"), options());
    let error = new.map(|_| ()).unwrap_err();
    assert_eq!(error, format!("the run {RUN} is for toymin, not toyflags"));
    let old = try_resume(other, &test.folder, (RUN, NAME), options());
    let error = old.map(|_| ()).unwrap_err();
    assert_eq!(error, format!("{NAME} is for toymin, not toyflags"));
}
