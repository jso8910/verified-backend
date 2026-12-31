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
