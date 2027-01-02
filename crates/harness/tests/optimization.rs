//! A scripted client plays the agents of an optimization, and its orchestrator. No submission
//! gets a proof from the log, and no agent sees what another one does.
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::Duration,
};

use harness::{
    Beginning, News, OpenQuestion, Optimization, Options, Run, Settings, Subject,
    areas::{Allowed, Area, Decision, Part},
    log::{
        Asked, DecidedAbout, Event, Limit, Line, OptimizationEvent, Progress, Reason, RoundEndedBy,
        RunnerEvent,
    },
    tools::Call,
};
use model::TargetModel;
use serde_json::{Value, json};

#[path = "optimization/accepting.rs"]
mod accepting;
#[path = "optimization/applied.rs"]
mod applied;
#[path = "attacks/optimization.rs"]
mod attacks;
#[path = "common/base.rs"]
mod base;
#[path = "optimization/better_rules.rs"]
mod better_rules;
#[allow(dead_code)] // This file needs only a few of them.
mod common;
#[path = "optimization/files.rs"]
mod files;
#[path = "optimization/from.rs"]
mod from;
#[path = "../../../tests/hand_written.rs"]
mod hand_written;
#[path = "optimization/in_steps.rs"]
mod in_steps;
#[path = "optimization/leading.rs"]
mod leading;
#[path = "optimization/measuring.rs"]
mod measuring;
#[path = "optimization/questions.rs"]
mod one_question;
#[path = "common/saved.rs"]
mod saved;
#[path = "optimization/search_again.rs"]
mod search_again;
#[path = "optimization/shares.rs"]
mod shares;
#[path = "optimization/start_rules.rs"]
mod start_rules;
#[path = "common/times.rs"]
mod times;
#[path = "optimization/waiting.rs"]
mod waiting;
use base::{
    CLANG_AT_THE_LIMIT, COMMENT, RUN, base, finished_run, one_start, options, settings, small_base,
    try_resume, try_start,
};
use common::{LIMIT, folder, model, versions};
use times::time_in;

const NAME: &str = "faster";

/// Right rules. The first two fit the area `sums`, the next one fits `shifts`, and the last
/// ones fit no area.
const ADD_SUB: &str = "select add_sub\n  (add (sub $a $b) $b)\n  MOV rd=$dst ra=$a";
const SUB_ADD: &str = "select sub_add\n  (sub (add $a $b) $b)\n  MOV rd=$dst ra=$a";
const DOUBLE: &str = "select double\n  (shl $a 1)\n  ADD rd=$dst ra=$a rb=$a";
const XOR_XOR: &str = "select xor_xor\n  (xor (xor $a $b) $b)\n  MOV rd=$dst ra=$a";
const OR_SAME: &str = "select or_or\n  (or (or $a $b) $b)\n  OR rd=$dst ra=$a rb=$b";
/// Wrong for almost all inputs.
const WRONG: &str = "select wrong\n  (add (sub $a $b) $b)\n  MOV rd=$dst ra=$b";
/// Wrong only for one `$b`, which random inputs do not find.
const RARE: &str = "select rare\n  (add $a (eq (xor $b 0x1234567) 0x7654321))\n  MOV rd=$dst ra=$a";

type Target = &'static TargetModel<'static>;

fn start(model: Target, folder: &Path) -> Optimization<'static> {
    try_start(model, folder, (RUN, NAME), options()).unwrap()
}

fn resume(model: Target, folder: &Path, options: Options) -> Result<Optimization<'static>, String> {
    try_resume(model, folder, (RUN, NAME), options)
}

fn area(name: &str, entries: &[&str]) -> Area {
    Area {
        name: name.into(),
        description: format!("the plan of {name}"),
        entries: entries.iter().map(ToString::to_string).collect(),
    }
}

fn areas() -> Vec<Area> {
    vec![
        area("sums", &["(add _ _)", "(sub _ _)"]),
        area("shifts", &["(shl _ _)"]),
    ]
}

/// With an orchestrator `o`, and the agents `a` for `sums` and `b` for `shifts`.
fn with_agents(model: Target, folder: &Path) -> Optimization<'static> {
    with_options(model, folder, options())
}

fn with_options(model: Target, folder: &Path, options: Options) -> Optimization<'static> {
    let run = try_start(model, folder, (RUN, NAME), options).unwrap();
    run.begin("o", None).unwrap();
    run.change_areas(areas()).unwrap();
    run.begin("a", Some("sums")).unwrap();
    run.begin("b", Some("shifts")).unwrap();
    run
}

/// No answer has a time (Q215).
fn call(run: &Optimization, agent: &str, tool: &str, arguments: Value) -> Result<Value, String> {
    let answer = run.call_json(agent, tool, &arguments);
    let text = json!(answer).to_string();
    assert_eq!(time_in(&text), None, "{tool} {arguments}: {text}");
    Ok(json!(answer?))
}

fn note(run: &Optimization, agent: &str, name: &str, text: &str) {
    let arguments = json!({ "name": name, "text": text });
    let answer = call(run, agent, "write_notes", arguments).unwrap();
    assert_eq!(answer["is_done"], true);
}

/// With the note `idea`.
fn submit(run: &Optimization, agent: &str, rules: &str, replaces: Value) -> Result<Value, String> {
    let arguments = json!({ "rules": rules, "replaces": replaces, "note": "idea" });
    call(run, agent, "submit_change", arguments)
}

/// The same with steps for the proofs.
fn submit_in_steps(
    run: &Optimization,
    agent: &str,
    rules: &str,
    replaces: Value,
    proofs: &str,
) -> Result<Value, String> {
    let arguments =
        json!({ "rules": rules, "replaces": replaces, "note": "idea", "proofs": proofs });
    call(run, agent, "submit_change", arguments)
}

fn show(run: &Optimization, agent: &str, submission: u64) -> Value {
    call(run, agent, "work_list", json!({ "submission": submission })).unwrap()
}

/// How the agent names the accepted rule with this name.
fn id(run: &Optimization, agent: &str, name: &str) -> Value {
    let all = call(run, agent, "list_rules", json!({ "others": true })).unwrap();
    let rules = all["rules"].as_array().unwrap().iter();
    let mut rules = rules.filter(|rule| rule["id"]["name"] == name);
    let rule = rules.next().unwrap_or_else(|| panic!("{all}"));
    rule["id"].clone()
}

fn work(run: &Optimization) {
    while run.work().unwrap() {}
}

fn news(run: &Optimization, agent: &str) -> Vec<String> {
    let news = run.news(agent, Duration::ZERO).unwrap().into_iter();
    let texts = news.map(|news| match news {
        News::Text(text) => text,
        News::Question(question) => panic!("{question:?}"),
    });
    texts.collect()
}

fn questions(run: &Optimization) -> Vec<OpenQuestion> {
    let news = run.news("o", Duration::ZERO).unwrap().into_iter();
    let questions = news.map(|news| match news {
        News::Question(question) => *question,
        News::Text(text) => panic!("{text}"),
    });
    questions.collect()
}

fn log(folder: &Path) -> PathBuf {
    folder.join(RUN).join(NAME).join("log.jsonl")
}

fn lines(folder: &Path) -> Vec<Line> {
    let text = fs::read_to_string(log(folder)).unwrap();
    let lines = text.lines().map(|line| serde_json::from_str(line).unwrap());
    lines.collect()
}

fn happened(folder: &Path) -> Vec<OptimizationEvent> {
    let events = lines(folder).into_iter().map(|line| line.event);
    let events = events.filter_map(|event| match event {
        Event::Optimization(happened) => Some(happened),
        _ => None,
    });
    events.collect()
}

fn round_ends(folder: &Path) -> Vec<RoundEndedBy> {
    let ends = happened(folder).into_iter();
    let ends = ends.filter_map(|event| match event {
        OptimizationEvent::RoundEnded { by } => Some(by),
        _ => None,
    });
    ends.collect()
}

/// Of the last answer.
fn reasons(folder: &Path) -> (Vec<Reason>, Option<Limit>) {
    let lines = lines(folder).into_iter().rev();
    let mut found = lines.filter_map(|line| match line.event {
        Event::Answered { refused, limit, .. } => Some((refused, limit)),
        Event::Refused { refused, limit, .. } => Some((refused, Some(limit))),
        _ => None,
    });
    let (refused, limit) = found.next().unwrap();
    (refused.into_iter().collect(), limit)
}

#[test]
fn a_change_is_checked_and_proved() {
    let model = model("toymin");
    let folder = small_base("proved");
    let run = with_agents(model, &folder);
    let rules = run.rules().unwrap();
    let error = submit(&run, "a", ADD_SUB, json!([])).unwrap_err();
    assert!(error.contains("no note named `idea`"), "{error}");
    assert_eq!(reasons(&folder), (vec![Reason::NoNote], None));

    note(&run, "a", "idea", "the first text");
    let answer = submit(&run, "a", ADD_SUB, json!([])).unwrap();
    assert_eq!(answer["submission"], 1, "{answer}");
    assert_eq!(answer["state"], "waits_for_proof", "{answer}");
    assert_eq!(answer["costs"][0]["rule"], "add_sub");
    let not_compared = answer["not_checked"].as_str().unwrap();
    assert!(
        not_compared.contains("does not compare the costs of `rewrite` rules"),
        "{answer}"
    );
    // The submission keeps the note as it was.
    note(&run, "a", "idea", "the second text");
    work(&run);
    let shown = show(&run, "a", 1);
    assert_eq!(shown["state"], "proved", "{shown}");
    assert_eq!(shown["results"][0]["is_proved"], true, "{shown}");
    assert_eq!(shown["note"]["text"], "the first text");
    assert_eq!(shown["rules"], ADD_SUB);
    // The call says what is new, but only once.
    assert_eq!(shown["news"], json!(["submission 1 is proved"]));
    assert_eq!(show(&run, "a", 1)["news"], Value::Null);

    // Random inputs find the first one, and only the proof finds the second one.
    let wrong = submit(&run, "a", WRONG, json!([])).unwrap();
    assert_eq!(wrong["state"], "refused", "{wrong}");
    assert!(
        wrong["results"][0]["problem"]["wrong"].is_string(),
        "{wrong}"
    );
    let rare = submit(&run, "a", RARE, json!([])).unwrap();
    assert_eq!(rare["state"], "waits_for_proof", "{rare}");
    work(&run);
    assert_eq!(news(&run, "a"), ["submission 3 is refused"]);
    let rare = show(&run, "a", 3);
    assert_eq!(rare["state"], "refused", "{rare}");
    assert!(rare["results"][0]["problem"]["wrong"].is_string(), "{rare}");

    // Nobody has accepted anything.
    assert_eq!(run.rules().unwrap(), rules);
    let costs = happened(&folder)
        .into_iter()
        .filter_map(|event| match event {
            OptimizationEvent::Moved {
                to:
                    Progress::Checked {
                        are_costs_compared,
                        areas,
                    },
                ..
            } => Some((are_costs_compared, areas)),
            _ => None,
        });
    let in_list = vec![Decision::InScope(Allowed::List)];
    let expected = [(true, in_list.clone()), (true, in_list)];
    assert_eq!(costs.collect::<Vec<_>>(), expected);
}

#[test]
fn a_submission_that_cannot_be_read_gets_no_number() {
    let model = model("toymin");
    let folder = small_base("not-read");
    let run = with_agents(model, &folder);
    note(&run, "a", "idea", "text");
    let double = id(&run, "a", "add");
    let renamed = ADD_SUB.replace("add_sub", "add");
    let many = (0..51).map(|number| ADD_SUB.replace("add_sub", &format!("add_sub{number}")));
    let many = many.collect::<Vec<_>>().join("\n\n");
    let long = format!("; {}", "x".repeat(64 << 10));
    let outdated = json!({ "name": "add", "number": 7 });
    for (rules, replaces, reason, expected) in [
        ("", json!([]), Reason::Format, "no rules to add"),
        ("select", json!([]), Reason::Format, ""),
        (
            "switch off (add _ _)",
            json!([]),
            Reason::NotBuilt,
            "not built yet",
        ),
        (&many, json!([]), Reason::Limit, "51 rules"),
        (&long, json!([]), Reason::Limit, "at most 65536"),
        (&renamed, json!([]), Reason::Names, "already an accepted"),
        (
            &format!("{ADD_SUB}\n\n{ADD_SUB}"),
            json!([]),
            Reason::Format,
            "two rules",
        ),
        ("", json!([double, double]), Reason::Names, "twice"),
        ("", json!([outdated]), Reason::Outdated, "(add $a $b)"),
        (
            "",
            json!([{ "name": "none", "number": 0 }]),
            Reason::NoSuchRule,
            "no accepted rule",
        ),
    ] {
        let error = submit(&run, "a", rules, replaces).unwrap_err();
        assert!(error.contains(expected), "{error}");
        assert_eq!(reasons(&folder).0, [reason], "{error}");
    }
    assert!(
        !happened(&folder)
            .iter()
            .any(|event| matches!(event, OptimizationEvent::Submitted { .. }))
    );
    // What the agent has to write is as short as a report.
    let arguments = json!({ "name": "long", "text": "x".repeat(201) });
    let error = call(&run, "a", "write_notes", arguments).unwrap_err();
    assert!(error.contains("at most 200"), "{error}");
    assert_eq!(reasons(&folder).1, Some(Limit::NoteCharacters));
    let ask = |length| {
        let text = "x".repeat(length);
        let arguments = json!({ "about": "area_too_large", "text": text });
        call(&run, "a", "ask_orchestrator", arguments)
    };
    let error = ask(301).unwrap_err();
    assert!(error.contains("at most 300"), "{error}");
    assert_eq!(reasons(&folder).1, Some(Limit::QuestionCharacters));
    ask(300).unwrap();
    let arguments = json!({ "name": "../b", "text": "" });
    call(&run, "a", "write_notes", arguments).unwrap_err();

    // At most two at a time, and the next one as soon as one is ready.
    submit(&run, "a", ADD_SUB, json!([])).unwrap();
    submit(&run, "a", SUB_ADD, json!([])).unwrap();
    let error = submit(&run, "a", ADD_SUB, json!([])).unwrap_err();
    assert!(error.contains("2 of your submissions"), "{error}");
    let limit = Some(Limit::Submissions);
    assert_eq!(reasons(&folder), (vec![Reason::TooMany], limit));
    assert!(run.work().unwrap());
    submit(&run, "a", ADD_SUB, json!([])).unwrap();
}

/// Everybody can see the lists of the areas and the accepted rules, and nothing else.
#[test]
fn nobody_sees_what_another_agent_does() {
    let model = model("toymin");
    let folder = small_base("secrets");
    let run = with_agents(model, &folder);
    note(&run, "a", "idea", "the secret of a");
    submit(&run, "a", ADD_SUB, json!([])).unwrap();
    work(&run);
    submit(&run, "a", RARE, json!([])).unwrap();
    submit(&run, "a", XOR_XOR, json!([])).unwrap();

    let error = submit(&run, "b", DOUBLE, json!([])).unwrap_err();
    assert!(error.contains("no note named `idea`"), "{error}");
    note(&run, "b", "idea", "of b");
    let outside = submit(&run, "b", SUB_ADD, json!([])).unwrap();
    assert_eq!(
        outside["refused"],
        json!(["outside of your area: `sub_add`"])
    );
    let double = submit(&run, "b", DOUBLE, json!([])).unwrap();
    // Counted for each agent.
    assert_eq!(double["submission"], 2);
    let pattern = |pattern: &str| json!({ "pattern": pattern, "others": true });
    let mut answers = vec![outside, double];
    for (tool, arguments) in [
        ("work_list", json!({})),
        ("work_list", json!({ "submission": 1 })),
        ("list_areas", json!({ "pattern": "(add _ (shl _ _))" })),
        ("list_rules", json!({})),
        ("list_rules", pattern("(xor (xor _ _) _)")),
        ("list_rules", pattern("(add _ _)")),
        ("read_notes", json!({})),
        ("read_notes", json!({ "name": "idea" })),
    ] {
        answers.push(call(&run, "b", tool, arguments).unwrap());
    }
    assert_eq!(answers[4]["pattern_is_in"], "another_area");
    assert_eq!(answers[4]["yours"], json!(["(shl _ _)"]));
    assert_eq!(answers[4]["all"].as_array().unwrap().len(), 3);
    assert_eq!(answers[8], json!({ "notes": ["idea"] }));
    let names = |answer: &Value| -> Vec<String> {
        let rules = answer["rules"].as_array().unwrap().iter();
        rules
            .map(|rule| rule["id"]["name"].as_str().unwrap().into())
            .collect()
    };
    assert_eq!(names(&answers[5]), ["shl", "shl_constant"]);
    assert_eq!(names(&answers[6]), [""; 0]);
    assert_eq!(names(&answers[7]), ["add", "add_constant"]);
    for error in [
        call(&run, "b", "work_list", json!({ "submission": 3 })).unwrap_err(),
        call(&run, "b", "read_notes", json!({ "name": "other" })).unwrap_err(),
        call(&run, "b", "read_notes", json!({ "agent": "a" })).unwrap_err(),
        call(&run, "b", "accept", json!({})).unwrap_err(),
    ] {
        answers.push(error.into());
    }
    for answer in answers {
        let text = answer.to_string();
        for secret in ["secret", "add_sub", "rare", "xor_xor", "sums", "plan"] {
            assert!(!text.contains(secret), "{secret}: {text}");
        }
    }
    // Not even a number that grows with the work of others.
    let report = |text: &str| {
        let arguments = json!({ "kind": "general", "text": text });
        call(&run, "b", "report_problem", arguments)
    };
    assert_eq!(report("unclear").unwrap(), json!({ "is_done": true }));
    let about_areas = json!({ "kind": "areas", "text": "too small" });
    call(&run, "b", "report_problem", about_areas).unwrap();
    let error = report(&"x".repeat(10_001)).unwrap_err();
    assert!(error.contains("at most 10000"), "{error}");
    assert_eq!(reasons(&folder).1, Some(Limit::ReportCharacters));
    // The orchestrator sees all notes, and has no tool for rules of its own.
    let notes = call(&run, "o", "read_notes", json!({})).unwrap();
    assert_eq!(notes["notes"].as_array().unwrap().len(), 2, "{notes}");
    assert!(!notes.to_string().contains("secret"));
    let arguments = json!({ "agent": "a", "name": "idea" });
    let notes = call(&run, "o", "read_notes", arguments).unwrap();
    assert_eq!(notes["notes"][0]["text"], "the secret of a");
    assert!(submit(&run, "o", ADD_SUB, json!([])).is_err());
    let answer = call(&run, "stranger", "work_list", json!({}));
    assert!(answer.is_err());
}

/// An agent can leave an optional entry open again, but no required one.
#[test]
fn only_required_entries_are_protected() {
    let model = model("toymin");
    let folder = small_base("required");
    let run = start(model, &folder);
    let all = area("all", &["(add _ _)", "(eq _ _)", "(sext8 _)", "(shl _ _)"]);
    run.change_areas(vec![all]).unwrap();
    run.begin("a", Some("all")).unwrap();
    note(&run, "a", "idea", "text");
    let add = id(&run, "a", "add");
    let refused = submit(&run, "a", "", json!([add])).unwrap();
    assert_eq!(refused["state"], "refused", "{refused}");
    let why = refused["refused"][0].as_str().unwrap();
    assert!(why.contains("would no longer be covered"), "{refused}");
    // Another rule for the same entry can take its place.
    let better = "select add2\n  (add $a $b)\n  ADD rd=$dst ra=$b rb=$a";
    let replaced = submit(&run, "a", better, json!([add])).unwrap();
    assert_eq!(replaced["state"], "waits_for_proof", "{replaced}");
    let optional = id(&run, "a", "shl_constant");
    let removed = submit(&run, "a", "", json!([optional])).unwrap();
    assert_eq!(removed["state"], "waits_for_proof", "{removed}");
    work(&run);
    assert_eq!(show(&run, "a", 2)["state"], "proved");
    assert_eq!(show(&run, "a", 3)["state"], "proved");
}

#[test]
fn the_orchestrator_decides_what_fits_no_list() {
    let model = model("toymin");
    let folder = small_base("orchestrator");
    let run = with_agents(model, &folder);
    note(&run, "a", "idea", "the note of a");
    let both = format!("{XOR_XOR}\n\n{OR_SAME}");
    let answer = submit(&run, "a", &both, json!([])).unwrap();
    assert_eq!(answer["state"], "waits_for_orchestrator", "{answer}");
    // A wrong rule asks nobody.
    let wrong = "select wrong\n  (xor (xor $a $b) $b)\n  MOV rd=$dst ra=$b";
    let wrong = submit(&run, "a", wrong, json!([])).unwrap();
    assert_eq!(wrong["state"], "refused");
    assert!(!run.work().unwrap());

    let asked = questions(&run);
    assert_eq!(asked, run.questions().unwrap());
    let [xor, or] = &asked[..] else {
        panic!("{asked:?}");
    };
    let Subject::NewRule { rules, note: about } = &xor.subject else {
        panic!("{xor:?}");
    };
    assert!(rules.len() == 1 && rules[0].contains("xor_xor") && about.text == "the note of a");
    assert_eq!((xor.agent.as_str(), xor.area.as_str()), ("a", "sums"));
    run.decide(xor.question, true, "a secret reason").unwrap();
    assert!(run.decide(xor.question, false, "").is_err());
    assert!(!run.work().unwrap());
    // The other question stays the same one, but nobody hears it again.
    assert_eq!(run.questions().unwrap(), std::slice::from_ref(or));
    assert_eq!(questions(&run), []);
    run.decide(or.question, false, "a secret reason").unwrap();
    work(&run);
    let heard = news(&run, "a");
    let expected = [
        "submission 1, in scope: `xor_xor`",
        "submission 1, outside of your area: `or_or`",
        "submission 1 is refused",
    ];
    assert_eq!(heard, expected);
    assert_eq!(
        show(&run, "a", 1)["refused"],
        json!(["outside of your area: `or_or`"])
    );
    // The answer holds for the whole idea.
    let again = submit(&run, "a", XOR_XOR, json!([])).unwrap();
    assert_eq!(again["state"], "waits_for_proof", "{again}");

    // One appeal for each idea, and a yes needs other areas.
    let ask = |submission: u64| {
        let arguments =
            json!({ "about": "refused_idea", "submission": submission, "text": "please" });
        call(&run, "a", "ask_orchestrator", arguments)
    };
    assert!(ask(2).unwrap_err().contains("not refused as outside"));
    // The orchestrator itself refused this one.
    assert!(ask(1).unwrap_err().contains("already decided"));
    // Also not beside a rule that a list refuses (Q449).
    let mixed = submit(&run, "a", &format!("{OR_SAME}\n\n{DOUBLE}"), json!([])).unwrap();
    assert_eq!(mixed["state"], "refused", "{mixed}");
    assert!(ask(4).unwrap_err().contains("`or_or`. There is no second"));
    assert_eq!(questions(&run), []);
    news(&run, "a");
    note(&run, "a", "doubles", "text");
    let arguments = json!({ "rules": DOUBLE, "note": "doubles" });
    let double = || call(&run, "a", "submit_change", arguments.clone()).unwrap();
    assert_eq!(double()["state"], "refused");
    ask(5).unwrap();
    assert!(ask(5).unwrap_err().contains("already asked"));
    let [appeal] = &questions(&run)[..] else {
        panic!("one question");
    };
    let Subject::RefusedIdea { outside, .. } = &appeal.subject else {
        panic!("{appeal:?}");
    };
    assert_eq!(outside, &["double"]);
    let error = run.decide(appeal.question, true, "").unwrap_err();
    assert!(error.contains("change the areas"), "{error}");
    // Now it is in no list, so the orchestrator would be asked once more.
    let mut changed = areas();
    changed[1].entries.clear();
    run.change_areas(changed.clone()).unwrap();
    assert_eq!(news(&run, "b").len(), 1);
    let error = run.decide(appeal.question, true, "").unwrap_err();
    assert!(error.contains("change the areas"), "{error}");
    changed[0].entries.push("(shl _ _)".into());
    run.change_areas(changed).unwrap();
    run.decide(appeal.question, true, "").unwrap();
    // Not the agent whose list is the same.
    assert_eq!(news(&run, "b"), [""; 0]);
    let heard = news(&run, "a");
    assert!(
        heard[0].starts_with("the entries of your area"),
        "{heard:?}"
    );
    assert!(heard[1].contains("in scope now"), "{heard:?}");
    work(&run);
    assert_eq!(double()["state"], "waits_for_proof");

    // The area is too large.
    let arguments = json!({ "about": "area_too_large", "text": "very" });
    call(&run, "a", "ask_orchestrator", arguments.clone()).unwrap();
    let error = call(&run, "a", "ask_orchestrator", arguments).unwrap_err();
    assert!(error.contains("the size of your area"), "{error}");
    let [large] = &questions(&run)[..] else {
        panic!("one question");
    };
    run.decide(large.question, false, "").unwrap();
    assert!(news(&run, "a").contains(&"your area stays as it is".into()));

    // The log says what each answer was about, without counting questions.
    let (mut decided, mut asked, mut asks) = (vec![], vec![], vec![]);
    for line in lines(&folder) {
        match line.event {
            Event::Optimization(OptimizationEvent::Decided { about, .. }) => decided.push(about),
            Event::Optimization(OptimizationEvent::Asked { .. }) => {
                let line = line.number;
                asked.push(DecidedAbout::Asked { line });
            }
            Event::Optimization(OptimizationEvent::Moved {
                submission,
                to: Progress::Asking { parts },
                ..
            }) => {
                let part = |(edit, part)| DecidedAbout::Rule {
                    submission,
                    edit,
                    part,
                };
                asks.extend(parts.into_iter().map(part));
            }
            _ => {}
        }
    }
    assert_eq!(decided.len(), 4);
    assert_eq!(decided[..2], asks[..2]);
    assert!(matches!(
        asks[1],
        DecidedAbout::Rule {
            edit: 1,
            part: Part::New,
            ..
        }
    ));
    assert_eq!(decided[2..], asked);

    // No reason reaches an agent.
    let text = fs::read_to_string(log(&folder)).unwrap();
    let secret = text.lines().filter(|line| line.contains("a secret reason"));
    assert!(secret.clone().count() == 2 && secret.clone().all(|line| line.contains("decided")));
}

#[test]
fn another_agent_takes_over() {
    let model = model("toymin");
    let folder = small_base("take-over");
    let run = with_agents(model, &folder);
    note(&run, "a", "idea", "of a");
    submit(&run, "a", WRONG, json!([])).unwrap();
    submit(&run, "a", ADD_SUB, json!([])).unwrap();
    submit(&run, "a", XOR_XOR, json!([])).unwrap();
    assert!(run.begin("a", Some("sums")).is_err());
    assert!(run.begin("c", Some("none")).is_err());
    assert!(run.begin("p", None).is_err());
    assert!(run.take_over("a", "b").is_err());
    // The submissions keep their numbers.
    run.take_over("a", "c").unwrap();
    for error in [
        call(&run, "a", "work_list", json!({})).unwrap_err(),
        run.news("a", Duration::from_secs(100)).unwrap_err(),
        run.take_over("a", "d").unwrap_err(),
    ] {
        assert!(error.contains("another agent has taken over"), "{error}");
    }
    let asked = questions(&run);
    assert_eq!(asked[0].agent, "c");
    run.decide(asked[0].question, true, "").unwrap();
    work(&run);
    let list = call(&run, "c", "work_list", json!({})).unwrap();
    let states: Vec<_> = list["submissions"].as_array().unwrap().iter().collect();
    let states: Vec<_> = states.iter().map(|one| one["state"].clone()).collect();
    assert_eq!(states, ["refused", "proved", "proved"]);
    let read = call(&run, "c", "read_notes", json!({ "name": "idea" })).unwrap();
    assert_eq!(read["text"], "of a");
    // The answer of the orchestrator still holds.
    let again = submit(&run, "c", XOR_XOR, json!([])).unwrap();
    assert_eq!(again["submission"], 4);
    assert_eq!(again["state"], "waits_for_proof", "{again}");

    // A new orchestrator gets the open questions.
    let same = submit(&run, "c", OR_SAME, json!([])).unwrap();
    assert_eq!(same["state"], "waits_for_orchestrator");
    assert_eq!(questions(&run).len(), 1);
    assert_eq!(questions(&run).len(), 0);
    run.take_over("o", "p").unwrap();
    assert_eq!(run.news("p", Duration::ZERO).unwrap().len(), 1);

    run.end_round().unwrap();
    assert_eq!(round_ends(&folder), [RoundEndedBy::Runner]);
    let error = call(&run, "c", "work_list", json!({})).unwrap_err();
    assert!(error.contains("round has ended"), "{error}");
    assert!(!run.work().unwrap());
    assert_eq!(run.questions().unwrap(), []);
    assert_eq!(run.all_notes().unwrap().len(), 1);
    // The next round starts without anything.
    run.begin("d", Some("sums")).unwrap();
    let list = call(&run, "d", "work_list", json!({})).unwrap();
    assert_eq!(list["submissions"], json!([]));
    let notes = call(&run, "d", "read_notes", json!({})).unwrap();
    assert_eq!(notes, json!({ "notes": [] }));
}

#[test]
fn several_threads_work_for_two_agents() {
    let model = model("toymin");
    let folder = small_base("threads");
    let run = with_agents(model, &folder);
    let is_stopped = AtomicBool::new(false);
    thread::scope(|scope| {
        for _ in 0..3 {
            scope.spawn(|| {
                run.keep_working(|| is_stopped.load(Ordering::Relaxed))
                    .unwrap()
            });
        }
        let play = |agent: &'static str, rule: &'static str| {
            note(&run, agent, "idea", "text");
            for number in 1..=4 {
                let renamed = rule.replacen("\n", &format!("_{number}\n"), 1);
                while submit(&run, agent, &renamed, json!([])).is_err() {
                    call(&run, agent, "work_list", json!({ "wait": true })).unwrap();
                }
            }
            for submission in 1..=4 {
                let arguments = json!({ "submission": submission, "wait": true });
                let shown = call(&run, agent, "work_list", arguments).unwrap();
                assert_eq!(shown["state"], "proved", "{shown}");
            }
        };
        let agents = [("a", ADD_SUB), ("b", DOUBLE)];
        let agents = agents.map(|(agent, rule)| scope.spawn(move || play(agent, rule)));
        let results = agents.map(|agent| agent.join());
        is_stopped.store(true, Ordering::Relaxed);
        results.into_iter().for_each(Result::unwrap);
    });
    let mut agents = BTreeMap::new();
    let mut proving = BTreeSet::new();
    for event in happened(&folder) {
        match event {
            OptimizationEvent::Submitted { call, agent, .. } => {
                agents.insert(call, agent);
            }
            OptimizationEvent::Moved { submission, to, .. } => {
                match to {
                    Progress::Proving => proving.insert(submission),
                    _ => proving.remove(&submission),
                };
                for agent in ["a", "b"] {
                    let own = proving.iter().filter(|call| agents[*call] == agent);
                    assert!(own.count() <= 2);
                }
            }
            _ => {}
        }
    }
}

fn add_sub_steps() -> String {
    in_steps::steps("add_sub", in_steps::TRUE)
}

/// The names of what is not refused after it was asked, so that every state is in the log.
fn play_everything(run: &Optimization) {
    note(run, "a", "idea", "the first text");
    submit(run, "a", WRONG, json!([])).unwrap();
    submit_in_steps(run, "a", ADD_SUB, json!([]), &add_sub_steps()).unwrap();
    note(run, "a", "idea", "the second text");
    submit(run, "a", RARE, json!([])).unwrap();
    work(run);
    submit(run, "a", XOR_XOR, json!([])).unwrap();
    submit(run, "a", OR_SAME, json!([])).unwrap();
    let asked = questions(run);
    run.decide(asked[0].question, true, "").unwrap();
    run.decide(asked[1].question, false, "").unwrap();
    work(run);
    note(run, "a", "doubles", "the second text");
    let arguments = json!({ "rules": DOUBLE, "note": "doubles" });
    call(run, "a", "submit_change", arguments).unwrap();
    let arguments = json!({ "about": "refused_idea", "submission": 6, "text": "please" });
    call(run, "a", "ask_orchestrator", arguments).unwrap();
    run.take_over("a", "c").unwrap();
    news(run, "c");
    submit(run, "c", SUB_ADD, json!([])).unwrap();
}

/// The program can be killed after each step. Then the submissions go on to the same end,
/// every call has an answer, and only a proof of this program counts.
#[test]
fn continues_wherever_it_was_killed() {
    let model = model("toymin");
    let folder = small_base("killed");
    let run = with_agents(model, &folder);
    play_everything(&run);
    drop(run);
    let text = fs::read_to_string(log(&folder)).unwrap();
    let all: Vec<_> = text.lines().collect();
    let expected = BTreeMap::from([
        (WRONG, "refused"),
        (ADD_SUB, "proved"),
        (RARE, "refused"),
        (XOR_XOR, "proved"),
        (OR_SAME, "refused"),
        (SUB_ADD, "proved"),
        (DOUBLE, "refused"),
    ]);
    // Before that, there is nobody who can do anything.
    for count in 6..=all.len() {
        fs::write(log(&folder), all[..count].join("\n") + "\n").unwrap();
        let before = lines(&folder);
        // The other lines change nothing about a submission.
        if !matches!(
            &before[count - 1].event,
            Event::Called {
                call: Call::SubmitChange(_),
                ..
            } | Event::Optimization(
                OptimizationEvent::Submitted { .. }
                    | OptimizationEvent::Moved { .. }
                    | OptimizationEvent::Decided { .. }
                    | OptimizationEvent::Asked { .. }
                    | OptimizationEvent::TookOver { .. }
            )
        ) {
            continue;
        }
        let run = resume(model, &folder, options()).unwrap_or_else(|e| panic!("{count}: {e}"));
        let has_replaced = before.iter().any(|line| {
            matches!(
                line.event,
                Event::Optimization(OptimizationEvent::TookOver { .. })
            )
        });
        let agent = if has_replaced { "c" } else { "a" };
        let list = |run: &Optimization| -> Vec<Value> {
            let list = call(run, agent, "work_list", json!({})).unwrap();
            list["submissions"].as_array().unwrap().clone()
        };
        let is_proved = |one: &Value| one["state"] == "proved";
        assert!(!list(&run).iter().any(is_proved), "{count}");
        // The orchestrator gets every open question again, and answers as before.
        for question in questions(&run) {
            let is_allowed = match &question.subject {
                Subject::NewRule { rules, .. } => rules[0].contains("xor_xor"),
                _ => false,
            };
            run.decide(question.question, is_allowed, "").unwrap();
        }
        work(&run);
        for question in questions(&run) {
            let Subject::NewRule { rules, .. } = &question.subject else {
                panic!("{question:?}");
            };
            run.decide(question.question, rules[0].contains("xor_xor"), "")
                .unwrap();
        }
        work(&run);
        // The fact is proved again, with the same steps.
        let has_steps = list(&run).len() > 1;
        let expected_facts = has_steps.then(|| in_steps::true_fact("add_sub"));
        assert_eq!(in_steps::facts(&run, agent), Vec::from_iter(expected_facts));
        let numbers: Vec<_> = list(&run)
            .iter()
            .map(|one| one["submission"].clone())
            .collect();
        assert_eq!(numbers, (1..=numbers.len()).collect::<Vec<_>>());
        for number in numbers {
            let shown = show(&run, agent, number.as_u64().unwrap());
            let rules = shown["rules"].as_str().unwrap();
            assert_eq!(shown["state"], expected[rules], "{count}: {shown}");
            let note = match [WRONG, ADD_SUB].contains(&rules) {
                true => "the first text",
                false => "the second text",
            };
            assert_eq!(shown["note"]["text"], note, "{count}");
            let steps = (rules == ADD_SUB).then(add_sub_steps);
            assert_eq!(shown["proofs"], json!(steps), "{count}");
        }
        drop(run);
        // What this program proved has its proofs in the new lines.
        let after = lines(&folder);
        let mut open = BTreeSet::new();
        let mut calls = BTreeMap::new();
        for line in &after {
            match &line.event {
                Event::Called { call, .. } => {
                    open.insert(line.number);
                    calls.insert(line.number, call);
                }
                Event::Answered { call, .. } => assert!(open.remove(call), "{count}"),
                _ => {}
            }
        }
        assert!(open.is_empty(), "{count}: {open:?}");
        let new = after[before.len()..].iter().map(|line| &line.event);
        let mut proved = BTreeSet::new();
        for event in new {
            if let Event::Optimization(OptimizationEvent::Moved {
                submission,
                to: Progress::Proved { .. },
                questions,
                ..
            }) = event
            {
                let Call::SubmitChange(arguments) = calls[submission] else {
                    panic!("line {submission} submits nothing");
                };
                let proof = &questions.proofs[0];
                assert_eq!(proof.text.as_ref(), Some(&arguments.rules), "{count}");
                assert!(proof.solver.method.is_some(), "{count}: {proof:?}");
                let has_steps = arguments.rules == ADD_SUB;
                assert_eq!(proof.proved_facts().count(), usize::from(has_steps));
                proved.insert(arguments.rules.clone());
            }
        }
        let submitted = after.iter().filter_map(|line| match &line.event {
            Event::Optimization(OptimizationEvent::Submitted { call, .. }) => Some(calls[call]),
            _ => None,
        });
        let right = submitted.filter_map(|call| match call {
            Call::SubmitChange(arguments) => Some(arguments.rules.clone()),
            _ => None,
        });
        let right = right.filter(|rules| expected[&**rules] == "proved");
        assert_eq!(proved, right.collect(), "{count}");
    }
}

/// For example with another version of the tool. Nothing may count as proved then.
#[test]
fn a_log_with_rules_that_cannot_be_read_does_not_continue() {
    let model = model("toymin");
    let folder = small_base("not-readable");
    let run = with_agents(model, &folder);
    note(&run, "a", "idea", "text");
    // One replaces a rule, one is proved, the areas refuse one, and the orchestrator decides
    // about one.
    let old = id(&run, "a", "add_constant");
    submit(&run, "a", "", json!([old])).unwrap();
    submit_in_steps(&run, "a", ADD_SUB, json!([]), &add_sub_steps()).unwrap();
    work(&run);
    submit(&run, "a", DOUBLE, json!([])).unwrap();
    submit(&run, "a", OR_SAME, json!([])).unwrap();
    run.decide(questions(&run)[0].question, false, "").unwrap();
    drop(run);
    let right = fs::read_to_string(log(&folder)).unwrap();
    let is_not_continued = |wrong: &dyn Fn(&str) -> Option<String>| {
        let mut changed = None;
        let lines = right.lines().enumerate().map(|(number, line)| {
            let new = wrong(line).filter(|_| changed.is_none());
            changed = changed.or(new.is_some().then_some(number + 1));
            new.unwrap_or_else(|| line.into()) + "\n"
        });
        let text: String = lines.collect();
        fs::write(log(&folder), &text).unwrap();
        let error = resume(model, &folder, options()).map(|_| ()).unwrap_err();
        // The line that has the wrong text, and not one that refers to it.
        let line = format!("line {} of the log", changed.unwrap());
        assert!(error.contains(&line), "{error}");
        assert_eq!(fs::read_to_string(log(&folder)).unwrap(), text);
    };
    for name in ["add_sub", "double", "or_or"] {
        is_not_continued(&|line| {
            let is_it = line.contains("\"called\"") && line.contains(&format!("select {name}"));
            is_it.then(|| line.replace(" rd=", "X rd="))
        });
    }
    // Steps that cannot be read, that are for no rule, and that do not fit their rule. No proof
    // goes on without them.
    for (old, new) in [
        ("fact secret", "facts secret"),
        ("proof add_sub", "proof other"),
        ("use secret $a", "use secret $c"),
    ] {
        is_not_continued(&|line| {
            let is_it = line.contains("\"called\"") && line.contains(old);
            is_it.then(|| line.replace(old, new))
        });
    }
    // The others came without steps, as in an old log.
    let with_steps = right.lines().filter(|line| line.contains("\"proofs\":\""));
    assert_eq!(with_steps.count(), 1);
    // Only this line has the text of the replaced rule.
    is_not_continued(&|line| {
        let is_it = line.contains("\"submitted\"") && line.contains("select add_constant");
        is_it.then(|| line.replace(" rd=", "X rd="))
    });
    is_not_continued(&|line| {
        let is_it = line.contains("areas_set");
        is_it.then(|| line.replace("(add _ _)", "(addX _ _)"))
    });
    fs::write(log(&folder), right).unwrap();
    resume(model, &folder, options()).unwrap();
}

/// An agent gets its news again if the program was killed before the next call.
#[test]
fn news_that_did_not_arrive_come_again() {
    let model = model("toymin");
    let folder = small_base("news");
    let run = with_agents(model, &folder);
    note(&run, "a", "idea", "text");
    submit(&run, "a", ADD_SUB, json!([])).unwrap();
    work(&run);
    let expected = ["submission 1 is proved"];
    assert_eq!(news(&run, "a"), expected);
    drop(run);
    let run = resume(model, &folder, options()).unwrap();
    // But not before it is proved again, and later news wait too.
    let changed = vec![area("sums", &["(add _ _)"]), area("shifts", &[])];
    run.change_areas(changed).unwrap();
    assert_eq!(news(&run, "a"), [""; 0]);
    let shown = show(&run, "a", 1);
    assert_eq!(shown["state"], "being_proved");
    assert_eq!(shown["results"], json!([]));
    assert_eq!(shown["news"], Value::Null);
    work(&run);
    let heard = news(&run, "a");
    assert_eq!(heard[0], expected[0]);
    assert!(heard[1].starts_with("the entries of your area") && heard.len() == 2);
    assert_eq!(show(&run, "a", 1)["results"][0]["is_proved"], true);
    assert_eq!(news(&run, "a"), [""; 0]);
    drop(run);
    let run = resume(model, &folder, options()).unwrap();
    assert_eq!(news(&run, "a"), [""; 0]);
    // The proof comes again, but this is nothing new.
    work(&run);
    assert_eq!(show(&run, "a", 1)["state"], "proved");
    assert_eq!(news(&run, "a"), [""; 0]);
    // Somebody who waits hears it at once.
    thread::scope(|scope| {
        let waiting = scope.spawn(|| run.news("a", Duration::from_secs(100)).unwrap());
        run.change_areas(vec![area("sums", &[]), area("shifts", &[])])
            .unwrap();
        assert_eq!(waiting.join().unwrap().len(), 1);
        let waiting = scope.spawn(|| run.news("a", Duration::from_secs(100)));
        run.take_over("a", "c").unwrap();
        assert!(waiting.join().unwrap().is_err());
    });
    run.record_runner(RunnerEvent::Unpaused).unwrap();
    assert_eq!(run.runner_events().unwrap().len(), 1);
}

#[test]
fn starts_only_from_a_finished_run_and_continues_only_the_same() {
    let model = model("toymin");
    let folder = base("versions");
    let start_as = |run: &str, name: &str| {
        let started = try_start(model, &folder, (run, name), options());
        started.map(|_| ()).unwrap_err()
    };
    assert!(start_as("none", NAME).contains("there is no log"));
    assert!(!folder.join("none").exists());
    assert!(start_as(RUN, "compiler").contains("cannot be named"));
    assert!(start_as(RUN, "../x").contains("cannot be the name"));
    let selection = Run::start(model, &folder, "open", settings()).unwrap();
    assert!(start_as("open", NAME).contains("another program uses this run"));
    drop(selection);
    assert!(start_as("open", NAME).contains("the run open is not finished"));
    let selection = Run::resume(model, &folder, "open", &folder.join("rules"), settings());
    let selection = selection.unwrap();
    selection
        .finish(&folder.join("rules"), &versions(model))
        .unwrap();
    drop(selection);
    let error = start_as("open", NAME);
    assert!(error.contains("no rule covers"), "{error}");

    assert!(resume(model, &folder, options()).is_err());
    let run = start(model, &folder);
    assert!(start_as(RUN, NAME).contains("another program"));
    drop(run);
    assert!(start_as(RUN, NAME).contains("already started"));
    let before = fs::read(log(&folder)).unwrap();
    let Event::Optimizes(first) = &lines(&folder)[0].event else {
        panic!("the first line says what it is");
    };
    assert!(first.not_checked[0].contains("all programs"), "{first:?}");
    assert_eq!(first.rules.len(), first.questions.proofs.len());
    let mut other = options();
    other.versions.insert("compiler".into(), "2".into());
    other.versions.insert("programs".into(), "b".into());
    let error = resume(model, &folder, other).map(|_| ()).unwrap_err();
    let changes = "compiler was 1, and is 2 now; programs was nothing, and is b now";
    assert!(error.contains(changes), "{error}");
    let mut other = options();
    other.has_areas = false;
    assert!(resume(model, &folder, other).is_err());
    let other = Run::resume(
        model,
        &folder.join(RUN),
        NAME,
        &folder.join("rules"),
        settings(),
    );
    let error = other.map(|_| ()).unwrap_err();
    assert!(error.contains("is an optimization"), "{error}");
    assert_eq!(fs::read(log(&folder)).unwrap(), before);
    let run = resume(model, &folder, options()).unwrap();
    // Its rules have all their names and texts.
    let file = fs::read_to_string(
        finished_run()
            .join("rules/toymin")
            .join(RUN)
            .join("toymin.rules"),
    );
    assert_eq!(run.rules().unwrap(), file.unwrap());
}

/// A rule with steps may have no proof without them.
#[test]
fn the_first_rules_are_proved_with_their_steps() {
    let model = model("toymin");
    let folder = base("steps");
    let run = start(model, &folder);
    run.begin("o", None).unwrap();
    run.change_areas(areas()).unwrap();
    run.begin("a", Some("sums")).unwrap();
    let rules = call(&run, "a", "list_rules", json!({ "others": true })).unwrap();
    assert!(!rules.to_string().contains(COMMENT) && !rules.to_string().contains("same"));
    drop(run);
    drop(resume(model, &folder, options()).unwrap());
    let text = fs::read_to_string(log(&folder)).unwrap();
    let fact = "(eq $x $x)";
    assert_eq!(text.matches(fact).count(), 1);
    fs::write(log(&folder), text.replace(fact, "(eq $x 0)")).unwrap();
    assert!(resume(model, &folder, options()).is_err());
}

/// Without areas, everybody may change everything, and nobody asks the orchestrator.
#[test]
fn works_without_areas() {
    let model = model("toymin");
    let folder = small_base("without-areas");
    let mut options = options();
    options.has_areas = false;
    let run = try_start(model, &folder, (RUN, NAME), options).unwrap();
    run.begin("a", Some("everything")).unwrap();
    note(&run, "a", "idea", "text");
    let rules = format!("{XOR_XOR}\n\n{DOUBLE}");
    let answer = submit(&run, "a", &rules, json!([])).unwrap();
    assert_eq!(answer["state"], "waits_for_proof", "{answer}");
    let asked = Asked::AreaTooLarge;
    assert!(
        !happened(&folder).iter().any(
            |event| matches!(event, OptimizationEvent::Asked { about, .. } if *about == asked)
        )
    );
}
