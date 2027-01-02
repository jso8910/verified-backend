//! Q569: the start searches for another rule if the prover refuses one of the run now.
use std::num::NonZero;

use base::{ADD, WRONG_ADD, proved_by_another_prover};
use harness::log::Optimizes;
use search::Versions;

use super::{from::say_wrong, *};

const SUB: &str = "select sub\n  (sub $a $b)\n  SUB rd=$dst ra=$a rb=$b";
const WRONG_SUB: &str = "select sub\n  (sub $a $b)\n  ADD rd=$dst ra=$a rb=$b";
/// Right, and another rule than `ADD`.
const TURNED: &str = "select add\n  (add $a $b)\n  ADD rd=$dst ra=$b rb=$a";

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

pub fn log_of_run(folder: &Path) -> PathBuf {
    folder.join(RUN).join("log.jsonl")
}

pub fn log_of(folder: &Path, name: &str) -> PathBuf {
    folder.join(RUN).join(name).join("log.jsonl")
}

/// How a log has this text.
fn inside(text: &str) -> String {
    let text = json!(text).to_string();
    text[1..text.len() - 1].to_owned()
}

fn change(log: &Path, old: &str, new: &str) {
    let text = fs::read_to_string(log).unwrap();
    assert!(text.contains(old), "{old}");
    fs::write(log, text.replace(old, new)).unwrap();
}

fn first(folder: &Path, name: &str) -> Optimizes {
    let text = fs::read_to_string(log_of(folder, name)).unwrap();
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
        let _starting = one_start();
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

    // In the files of both, only this rule is from the search of the first one.
    let rules = folder.join("rules");
    for name in [NAME, "next"] {
        let run = try_resume(model("toymin"), &folder, (RUN, name), options()).unwrap();
        run.write_unfinished(&rules, &versions(model("toymin")))
            .unwrap();
        let files = harness::files_of(&rules, "toymin", &format!("{RUN}/{name}"));
        let proofs = fs::read_to_string(files.join("toymin.proofs")).unwrap();
        let proofs = proofs::ProofFile::read(&proofs).unwrap();
        for entry in &proofs.entries {
            let expected = match entry.name == again.new_name {
                true => format!("search:{RUN}/{NAME}"),
                false => format!("llm:{RUN}"),
            };
            assert_eq!(entry.origin.to_string(), expected, "{}", entry.name);
        }
    }

    // No other rule has this origin.
    let log = log_of(&folder, NAME);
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
pub fn begin(run: &Optimization) {
    run.begin("o", None).unwrap();
    run.change_areas(areas()).unwrap();
    run.begin("a", Some("sums")).unwrap();
}

/// An agent submits this rule under another name.
fn submit_again(run: &Optimization, rule: &str) -> Result<Value, String> {
    note(run, "a", "idea", "text");
    let again = rule.replace("select add\n", "select again\n");
    submit(run, "a", &again, json!([]))
}

/// The same for the rule that the start has replaced.
#[track_caller]
pub fn is_refused(run: &Optimization) {
    let answer = submit_again(run, WRONG_ADD).unwrap();
    assert_eq!(answer["state"], "refused", "{answer}");
    let problem = &answer["results"][0]["problem"];
    assert!(problem["wrong"].is_string(), "{answer}");
    // Everybody can go on.
    work(run);
    run.rules().unwrap();
}

/// Another version of the prover.
fn other() -> Versions {
    let mut other = Versions::current();
    other.tool = "other".into();
    other
}

/// Adds a "proved" about the replaced rule to a log, from this version of the prover.
fn add_proved(log: &Path, prover: &Versions) {
    add_answer(log, prover, WRONG_ADD, "proved");
}

pub fn add_answer(log: &Path, prover: &Versions, rule: &str, answer: &str) {
    let text = fs::read_to_string(log).unwrap();
    let proof = json!({
        "rule": "add", "text": rule, "answer": answer, "milliseconds": 1, "tested": "",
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
        let _starting = one_start();
        let (model, rules) = (model("toymin"), folder.join("rules"));
        let names = (RUN, NAME, "next");
        Optimization::start_after(model, &folder, names, &rules, settings(), options())
    };
    hears(next.unwrap());
    drop(try_start(model("toymin"), &folder, (RUN, "last"), with("add")).unwrap());
    assert_eq!(fs::read(&log).unwrap(), before, "the run stays as it is");
}

/// Q613: the run also has an old answer about the refused rule with other names of its values.
#[test]
fn the_names_of_the_values_of_the_replaced_rule_do_not_count() {
    let renamed = WRONG_ADD.replace("$a", "$x").replace("$b", "$a");
    let refused_beside = |name: &str, prover: &Versions| {
        let folder = refused(name);
        add_answer(&log_of_run(&folder), prover, &renamed, "proved");
        folder
    };
    let folder = refused_beside("other-names", &other());
    let start = |name| try_start(model("toymin"), &folder, (RUN, name), with("add"));
    let run = start(NAME).unwrap();
    assert_eq!(
        first(&folder, NAME).searched_again.unwrap().old_prover,
        other()
    );
    begin(&run);
    is_refused(&run);
    drop(run);
    let run = resume(model("toymin"), &folder, options()).unwrap();
    let answer = submit_again(&run, &renamed).unwrap();
    assert_eq!(answer["state"], "refused", "{answer}");
    work(&run);
    run.rules().unwrap();
    drop(run);
    // A later start reads both logs.
    drop(start("second").unwrap());

    // The version that refuses the rule has proved it too.
    let folder = refused_beside("other-names-today", &Versions::current());
    let error = try_with(&folder, NAME, with("add")).unwrap_err();
    assert!(error.contains("SERIOUS MISTAKE"), "{error}");
    // Or it does that after the start.
    let folder = refused("other-names-later");
    try_with(&folder, NAME, with("add")).unwrap();
    add_answer(
        &log_of_run(&folder),
        &Versions::current(),
        &renamed,
        "proved",
    );
    let error = resume(model("toymin"), &folder, options()).map(drop);
    let error = error.unwrap_err();
    assert!(error.contains("SERIOUS MISTAKE"), "{error}");
}

/// Q570: everything else ends the optimization and the run, as without the option.
#[test]
fn every_other_contradiction_is_still_serious() {
    let started = |name: &str| {
        let folder = refused(name);
        let run = try_start(model("toymin"), &folder, (RUN, NAME), with("add")).unwrap();
        begin(&run);
        let own = log_of(&folder, NAME);
        (folder, run, own)
    };
    let serious = |folder: &Path, error: &str| {
        assert!(error.contains("SERIOUS MISTAKE"), "{error}");
        // Nobody can start from the run again.
        let error = try_with(folder, "later", with("add")).unwrap_err();
        assert!(error.contains("SERIOUS MISTAKE"), "{error}");
    };
    // After the refusal, any version has proved the rule in the log of the run, or in that of
    // the optimization. `--continue` finds it, and also a later start without that.
    for (name, is_own, prover) in [
        ("today-run", false, Versions::current()),
        ("today-own", true, Versions::current()),
        ("other-run", false, other()),
        ("other-own", true, other()),
    ] {
        for is_continued in [true, false] {
            let (folder, run, own) = started(&format!("{name}-{is_continued}"));
            drop(run);
            let log = if is_own { own } else { log_of_run(&folder) };
            add_proved(&log, &prover);
            let error = match is_continued {
                true => resume(model("toymin"), &folder, options()).map(drop),
                false => try_with(&folder, "later", with("add")),
            };
            serious(&folder, &error.unwrap_err());
        }
    }
    // Another rule of the run is wrong in the log of the optimization.
    let (folder, run, own) = started("another-rule");
    drop(run);
    say_wrong(&own, SUB);
    serious(&folder, "SERIOUS MISTAKE");
}

/// Q570 and Q355: the refusal at the start counts like every other "wrong".
#[test]
fn a_later_proof_of_the_refused_rule_is_a_contradiction() {
    let started = |name: &str| {
        let folder = refused(name);
        try_with(&folder, NAME, with("add")).unwrap();
        // As if the prover had refused this right rule.
        for log in [log_of_run(&folder), log_of(&folder, NAME)] {
            change(&log, &inside(WRONG_ADD), &inside(TURNED));
        }
        folder
    };
    // An agent submits it.
    let folder = started("proved-by-agent");
    let run = resume(model("toymin"), &folder, options()).unwrap();
    begin(&run);
    submit_again(&run, TURNED).unwrap();
    while let Ok(true) = run.work() {}
    let error = run.contradiction().expect("the start has refused it");
    assert!(error.contains("SERIOUS MISTAKE"), "{error}");
    drop(run);
    let error = try_with(&folder, "later", with("add")).unwrap_err();
    assert!(error.contains("SERIOUS MISTAKE"), "{error}");
    // Another start proves it, as a rule of the run.
    let folder = started("proved-by-start");
    let error = try_with(&folder, "later", options()).unwrap_err();
    let expected = format!("line 1 of the log of the run {RUN}/{NAME}");
    assert!(
        error.contains("SERIOUS MISTAKE") && error.contains(&expected),
        "{error}"
    );
    let error = resume(model("toymin"), &folder, options()).map(drop);
    assert!(error.unwrap_err().contains("SERIOUS MISTAKE"));
}

/// Another version has called the rule wrong that the search finds now. This is a
/// contradiction too (Q355), also if the run never had this rule.
#[test]
fn the_new_rule_was_wrong_before() {
    let folder = refused("new-wrong");
    try_with(&folder, NAME, with("add")).unwrap();
    let new = first(&folder, NAME).searched_again.unwrap().new;
    add_answer(&log_of_run(&folder), &other(), &new, "wrong");
    let error = try_with(&folder, "second", with("add")).unwrap_err();
    assert!(error.contains("SERIOUS MISTAKE"), "{error}");
}

#[test]
fn the_new_rule_gets_a_free_name_and_no_old_steps() {
    let folder = refused("name");
    try_with(&folder, NAME, with("add")).unwrap();
    let name = first(&folder, NAME).searched_again.unwrap().new_name;
    // Now another rule of the run has this name already.
    let folder = refused("name-taken");
    let log = log_of_run(&folder);
    change(&log, "select sub\\n", &format!("select {name}\\n"));
    change(&log, r#""rule":"sub""#, &format!(r#""rule":"{name}""#));
    try_with(&folder, NAME, with("add")).unwrap();
    let again = first(&folder, NAME).searched_again.unwrap();
    assert_eq!(again.new_name, format!("{name}.2"));

    // The rule with steps is refused.
    let folder = small_base("again-steps");
    try_with(&folder, "normal", options()).unwrap();
    let normal = first(&folder, "normal");
    let mut rules = normal.rules.iter().map(|rule| &rule.text);
    let old = rules.find(|text| text.contains(base::COMMENT)).unwrap();
    let wrong = old.replace("XOR", "OR");
    let name = old.split_whitespace().nth(1).unwrap();
    assert!(wrong != *old && normal.steps.contains_key(name));
    proved_by_another_prover(&folder, &[(old, &wrong)]);
    try_with(&folder, NAME, with(name)).unwrap();
    let start = first(&folder, NAME);
    assert!(start.steps.is_empty(), "{:?}", start.steps);
    drop(resume(model("toymin"), &folder, options()).unwrap());
}

/// Only a whole first line counts, and what it says is proved like everything else.
#[test]
fn a_damaged_or_changed_first_line_gives_no_rule() {
    let folder = refused("damaged");
    try_with(&folder, NAME, with("add")).unwrap();
    let log = log_of(&folder, NAME);
    let whole = fs::read_to_string(&log).unwrap();
    let end = whole.find('\n').unwrap();
    let resume = || resume(model("toymin"), &folder, options()).map(drop);
    // The program was killed during the start.
    for cut in [0, 1, end / 2, end] {
        fs::write(&log, &whole[..cut]).unwrap();
        let error = resume().unwrap_err();
        assert!(error.contains("has not started"), "{cut}: {error}");
    }
    fs::write(&log, &whole[..end / 2]).unwrap();
    try_with(&folder, NAME, with("add")).unwrap();
    resume().unwrap();
    // Somebody has changed it.
    let again = first(&folder, NAME).searched_again.unwrap();
    change(&log, &inside(&again.new), &inside(WRONG_ADD));
    let error = resume().unwrap_err();
    assert!(error.contains("SERIOUS MISTAKE"), "{error}");
}

#[test]
fn only_a_rule_that_the_prover_refuses_now_is_replaced() {
    let error_in = |folder: &Path, options| {
        let error = try_with(folder, NAME, options).unwrap_err();
        // The file can exist, because it is opened before the rules are proved.
        let log = fs::read(log_of(folder, NAME));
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
    add_proved(&log, &Versions::current());
    add_proved(&log, &other());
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
        let _starting = one_start();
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
