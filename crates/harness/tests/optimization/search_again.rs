//! Q569: the start searches for another rule if the prover refuses one of the run now.
use std::num::NonZero;

use base::{ADD, WRONG_ADD, proved_by_another_prover};
use harness::log::Optimizes;
use search::Versions;

use super::{from::say_wrong, *};

const SUB: &str = "select sub\n  (sub $a $b)\n  SUB rd=$dst ra=$a rb=$b";
const WRONG_SUB: &str = "select sub\n  (sub $a $b)\n  ADD rd=$dst ra=$a rb=$b";

fn with(rule: &str) -> Options {
    Options {
        search_again: Some(rule.into()),
        ..options()
    }
}

fn try_with(folder: &Path, name: &str, options: Options) -> Result<(), String> {
    try_start(model("toymin"), folder, (RUN, name), options).map(drop)
}

/// The run has a rule that is wrong, and that another version of the prover has proved.
fn refused(name: &str) -> PathBuf {
    let folder = small_base(&format!("again-{name}"));
    proved_by_another_prover(&folder, &[(ADD, WRONG_ADD)]);
    folder
}

fn log_of_run(folder: &Path) -> PathBuf {
    folder.join(RUN).join("log.jsonl")
}

fn change(log: &Path, old: &str, new: &str) {
    let text = fs::read_to_string(log).unwrap();
    assert!(text.contains(old), "{old}");
    fs::write(log, text.replace(old, new)).unwrap();
}

fn first(folder: &Path, name: &str) -> Optimizes {
    let text = fs::read_to_string(folder.join(RUN).join(name).join("log.jsonl")).unwrap();
    let line: Line = serde_json::from_str(text.lines().next().unwrap()).unwrap();
    match line.event {
        Event::Optimizes(first) => *first,
        other => panic!("{other:?}"),
    }
}

fn place(first: &Optimizes, text: &str) -> usize {
    let mut rules = first.rules.iter();
    let place = rules.position(|rule| rule.text == text);
    place.unwrap_or_else(|| panic!("no {text}"))
}

#[test]
fn a_search_replaces_the_refused_rule() {
    let folder = refused("replaced");
    let log = log_of_run(&folder);
    let before = fs::read(&log).unwrap();
    try_with(&folder, NAME, with("add")).unwrap();
    assert_eq!(fs::read(&log).unwrap(), before, "the run stays as it is");

    let start = first(&folder, NAME);
    let again = start.searched_again.as_ref().unwrap();
    assert_eq!((&*again.optimization, &*again.old_name), (NAME, "add"));
    assert_eq!(
        (&*again.old.text, &again.old.optimization),
        (WRONG_ADD, &None)
    );
    assert!(!again.reason.is_empty());
    assert_eq!(again.old_prover.tool, "another");
    assert_eq!(again.prover, Versions::current());
    assert_ne!(again.new_name, "add");
    assert!(again.new.contains("  (add $a $b)\n  ADD "), "{}", again.new);
    let summary = again.summary(RUN);
    let origin = format!(
        "found `{}` instead. Its origin is `search:run/{NAME}`",
        again.new_name
    );
    assert!(
        summary.contains("`add`") && summary.contains(&origin),
        "{summary}"
    );

    // In the place of the old rule, and everything else is as in the run.
    let normal = small_base("again-normal");
    try_with(&normal, NAME, options()).unwrap();
    let normal = first(&normal, NAME);
    let index = place(&start, &again.new);
    assert_eq!(index, place(&normal, ADD));
    let rule = &start.rules[index];
    assert_eq!((rule.line, rule.optimization.as_deref()), (0, Some(NAME)));
    let others = |first: &Optimizes| {
        let mut rules = first.rules.clone();
        rules.remove(index);
        rules
    };
    assert_eq!(others(&start), others(&normal));
    // The new rule is proved like all others, and the log never calls the old one wrong in an
    // answer: that would contradict the run.
    let proofs = &start.questions.proofs;
    assert_eq!(proofs.len(), start.rules.len());
    assert_eq!(proofs[index].text.as_ref(), Some(&again.new));
    assert!(normal.searched_again.is_none());

    // Another start from the run still needs the option.
    try_with(&folder, "second", with("add")).unwrap();
    let error = try_with(&folder, "third", options()).unwrap_err();
    assert!(error.contains("SERIOUS MISTAKE"), "{error}");
}

#[test]
fn continuing_takes_the_rule_from_the_log() {
    let folder = refused("continued");
    try_with(&folder, NAME, with("add")).unwrap();
    // Without them, no search is possible.
    change(&log_of_run(&folder), "pattern_limit_seconds", "nothing");
    let resume = |options| {
        let run = resume(model("toymin"), &folder, options)?;
        let rules = run.rules()?;
        Ok::<_, String>(rules)
    };
    let again = first(&folder, NAME).searched_again.unwrap();
    assert!(resume(options()).unwrap().contains(&again.new));
    assert!(resume(with("add")).unwrap().contains(&again.new));
    let error = resume(with("sub")).unwrap_err();
    let expected = "faster started with --search-again add, and this cannot change. Now it is \
                    --search-again sub";
    assert_eq!(error, expected);

    // One that starts from it has the rule too, with its origin, and says it.
    let after = |name: &str, options| {
        let _only = only_start();
        let (model, rules) = (model("toymin"), folder.join("rules"));
        let names = (RUN, NAME, name);
        Optimization::start_after(model, &folder, names, &rules, settings(), options).map(drop)
    };
    let error = after("next", with("add")).unwrap_err();
    assert!(error.contains("only searched again for a start"), "{error}");
    after("next", options()).unwrap();
    let next = first(&folder, "next");
    assert_eq!(next.rules, first(&folder, NAME).rules);
    assert_eq!(next.searched_again, Some(again.clone()));

    // No other rule has this origin.
    let log = folder.join(RUN).join(NAME).join("log.jsonl");
    let text = fs::read_to_string(&log).unwrap();
    let (line, others) = text.split_once('\n').unwrap();
    let mut line: Value = serde_json::from_str(line).unwrap();
    let rules = line["event"]["optimizes"]["rules"].as_array_mut().unwrap();
    let rule = rules.iter_mut().find(|rule| rule["text"] == again.new);
    rule.unwrap()["text"] = ADD.into();
    fs::write(&log, format!("{line}\n{others}")).unwrap();
    let error = resume(options()).unwrap_err();
    assert!(
        error.contains("not in line 1 of the optimization faster"),
        "{error}"
    );
}

/// The agent `a` begins.
fn begin(run: &Optimization) {
    run.begin("o", None).unwrap();
    run.change_areas(areas()).unwrap();
    run.begin("a", Some("sums")).unwrap();
}

/// An agent submits the rule that the start has replaced, under another name.
fn submit_old(run: &Optimization) -> Result<Value, String> {
    note(run, "a", "idea", "text");
    let again = WRONG_ADD.replace("select add\n", "select again\n");
    submit(run, "a", &again, json!([]))
}

#[track_caller]
fn is_refused(run: &Optimization) {
    let answer = submit_old(run).unwrap();
    assert_eq!(answer["state"], "refused", "{answer}");
    let problem = &answer["results"][0]["problem"];
    assert!(problem["wrong"].is_string(), "{answer}");
    // Everybody can go on.
    work(run);
    run.rules().unwrap();
}

/// Adds an answer about the replaced rule to a log, from this version of the prover.
fn add_proved(log: &Path, prover: &Versions) {
    let text = fs::read_to_string(log).unwrap();
    let proof = json!({
        "rule": "add", "text": WRONG_ADD, "answer": "proved", "milliseconds": 1, "tested": "",
    });
    let event = json!({ "continued": {
        "proof_seconds": 1.0, "question_seconds": 1.0, "prover": prover, "stack_pointer": [],
        "proofs": [proof],
    } });
    let number = text.lines().count();
    let line = json!({ "number": number, "milliseconds": 0, "event": event });
    fs::write(log, format!("{text}{line}\n")).unwrap();
}

/// Q570.
#[test]
fn an_agent_hears_that_the_replaced_rule_is_wrong() {
    let folder = refused("submitted");
    let log = log_of_run(&folder);
    let before = fs::read(&log).unwrap();
    let hears = |run: Optimization<'static>| {
        begin(&run);
        is_refused(&run);
    };
    let start = |name, options| try_start(model("toymin"), &folder, (RUN, name), options);
    hears(start(NAME, with("add")).unwrap());
    let run = resume(model("toymin"), &folder, options()).unwrap();
    is_refused(&run);
    drop(run);
    // Later starts read its log, in which the rule is wrong.
    hears(start("second", with("add")).unwrap());
    let next = {
        let _only = only_start();
        let (model, rules) = (model("toymin"), folder.join("rules"));
        let names = (RUN, NAME, "next");
        Optimization::start_after(model, &folder, names, &rules, settings(), options())
    };
    hears(next.unwrap());
    drop(try_start(model("toymin"), &folder, (RUN, "last"), with("add")).unwrap());
    assert_eq!(fs::read(&log).unwrap(), before, "the run stays as it is");
}

/// Q570: everything else ends the optimization and the run, as without the option.
#[test]
fn every_other_contradiction_is_still_serious() {
    let started = |name: &str| {
        let folder = refused(name);
        let run = try_start(model("toymin"), &folder, (RUN, NAME), with("add")).unwrap();
        begin(&run);
        let own = folder.join(RUN).join(NAME).join("log.jsonl");
        (folder, run, own)
    };
    let serious = |folder: &Path, error: &str| {
        assert!(error.contains("SERIOUS MISTAKE"), "{error}");
        // Nobody can start from the run again.
        let error = try_with(folder, "later", with("add")).unwrap_err();
        assert!(error.contains("SERIOUS MISTAKE"), "{error}");
    };
    // Today's version has proved the rule in the log of the run, or in that of the optimization.
    for (name, is_own) in [("today-run", false), ("today-own", true)] {
        let (folder, run, own) = started(name);
        drop(run);
        let log = if is_own { own } else { log_of_run(&folder) };
        add_proved(&log, &Versions::current());
        let run = resume(model("toymin"), &folder, options()).unwrap();
        serious(&folder, &submit_old(&run).unwrap_err());
    }
    // The same is found at a later start, if the program was killed before it told the run.
    let (folder, run, _) = started("today-later");
    is_refused(&run);
    drop(run);
    add_proved(&log_of_run(&folder), &Versions::current());
    serious(&folder, "SERIOUS MISTAKE");
    // Another rule of the run is wrong in the log of the optimization.
    let (folder, run, own) = started("another-rule");
    drop(run);
    say_wrong(&own, SUB);
    serious(&folder, "SERIOUS MISTAKE");
}

#[test]
fn only_a_rule_that_the_prover_refuses_now_is_replaced() {
    let error_in = |folder: &Path, options| {
        let error = try_with(folder, NAME, options).unwrap_err();
        // The file can exist, because it is opened before the rules are proved.
        let log = fs::read(folder.join(RUN).join(NAME).join("log.jsonl"));
        assert!(log.unwrap_or_default().is_empty(), "{error}");
        error
    };
    let serious = |folder: &Path| {
        let error = error_in(folder, with("add"));
        assert!(error.contains("SERIOUS MISTAKE: the rule `add`"), "{error}");
    };
    // The same version has proved it.
    let folder = refused("same-version");
    change(&log_of_run(&folder), "another", &Versions::current().tool);
    serious(&folder);
    // The same version has proved it once.
    let folder = refused("once-the-same-version");
    let log = log_of_run(&folder);
    let mut other = Versions::current();
    other.tool = "other".into();
    add_proved(&log, &Versions::current());
    add_proved(&log, &other);
    serious(&folder);
    // Nobody knows which version has proved it.
    let folder = refused("unknown-version");
    change(&log_of_run(&folder), r#""prover":"#, r#""nothing":"#);
    serious(&folder);

    // It is right.
    let folder = small_base("again-right");
    proved_by_another_prover(&folder, &[]);
    let error = error_in(&folder, with("add"));
    assert!(error.contains("the rule `add` is proved again"), "{error}");
    // There is no time to find out. The first rule is proved alone, so the error names it, and
    // not the next one after a search.
    let error = {
        let _only = only_start();
        let (model, rules) = (model("toymin"), folder.join("rules"));
        let late = Settings {
            proofs_at_once: NonZero::<usize>::MIN,
            ..Settings::new(Duration::ZERO)
        };
        Optimization::start(model, &folder, (RUN, NAME), &rules, late, with("constant")).map(drop)
    };
    let error = error.unwrap_err();
    let expected = "`constant` was proved before, but not again: unknown";
    assert!(error.contains(expected), "{error}");
    let error = error_in(&folder, with("nothing"));
    assert_eq!(error, "the run run has no rule named `nothing`");

    // Another one is refused too.
    let folder = small_base("again-two");
    proved_by_another_prover(&folder, &[(ADD, WRONG_ADD), (SUB, WRONG_SUB)]);
    let error = error_in(&folder, with("add"));
    assert!(error.contains("SERIOUS MISTAKE: the rule `sub`"), "{error}");
}

#[test]
fn the_start_says_why_the_search_finds_nothing() {
    let folder = refused("without-search");
    change(&log_of_run(&folder), "pattern_limit_seconds", "nothing");
    let error = try_with(&folder, NAME, with("add")).unwrap_err();
    assert!(
        error.contains("does not have the limits of its search"),
        "{error}"
    );
    assert!(error.starts_with("the prover refuses the rule `add` of the run run now ("));
    // The search only knows this pattern with other names.
    let folder = small_base("again-other-pattern");
    let other = WRONG_ADD.replace("$a", "$x");
    proved_by_another_prover(&folder, &[(ADD, &other)]);
    let error = try_with(&folder, NAME, with("add")).unwrap_err();
    assert!(
        error.contains("not look for the pattern (add $x $b)"),
        "{error}"
    );
}
