//! The tools of the orchestrator and of the agent of the final report. The test plays the
//! runner.
use std::{
    fs,
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
    time::Duration,
};

use harness::{
    Idea, Job, Leading, Optimization, Settings,
    log::{Event, OptimizationEvent, RoundEndedBy, RunnerEvent},
    tools::{ORCHESTRATOR, describe},
};
use serde_json::{Value, json};

use super::{
    ADD_SUB, DOUBLE, NAME, RUN, SUB_ADD, Target, XOR_XOR,
    accepting::{accept_and_work, together},
    base::{one_start, small_base},
    call, happened, lines, log,
    measuring::{OTHERS, RUNS, Test, finish},
    model, news, note, options, resume, round_ends, settings, show, submit, work,
};

pub const LEADING: Leading = Leading {
    rounds: 2,
    agents_in_a_round: 2,
    limit: 400,
};
const SOON: Duration = Duration::from_secs(60);

pub fn begin(model: Target, name: &str) -> (Optimization<'static>, PathBuf) {
    begin_with(model, name, settings())
}

pub fn begin_with(
    model: Target,
    name: &str,
    settings: Settings,
) -> (Optimization<'static>, PathBuf) {
    let folder = small_base(name);
    let run = {
        let _starting = one_start();
        let finished = folder.join("rules");
        Optimization::start(model, &folder, (RUN, NAME), &finished, settings, options()).unwrap()
    };
    run.lead_with(LEADING);
    run.budget_is(37, true);
    run.begin("o", None).unwrap();
    (run, folder)
}

pub fn wanted(name: &str, list: &[&str]) -> Value {
    json!({ "name": name, "description": format!("the plan of {name}"), "list": list })
}

/// What the runner does for an area.
pub fn place(run: &Optimization, group: usize, area: &str, agent: &str) {
    let event = RunnerEvent::Place {
        round: 0,
        group,
        limit: 400.0,
        text: area.into(),
        is_outside: false,
        is_report: false,
    };
    run.record_runner(event).unwrap();
    run.begin(agent, Some(area)).unwrap();
}

pub fn end(run: &Optimization, group: usize) {
    end_because(run, group, "nothing more to do");
}

fn end_because(run: &Optimization, group: usize, reason: &str) {
    let event = RunnerEvent::GroupEnded {
        round: 0,
        group,
        reason: reason.into(),
    };
    run.record_runner(event).unwrap();
}

fn try_end_run(run: &Optimization, agent: &str) -> Result<Value, String> {
    call(run, agent, "end_run", json!({ "note": "n" }))
}

/// Why the tool does not end the run yet.
fn refused(run: &Optimization, agent: &str) -> String {
    let why = try_end_run(run, agent).unwrap_err();
    assert!(why.starts_with("The run has not ended"), "{why}");
    assert!(why.ends_with("call `end_run` again"), "{why}");
    why
}

/// While a round and more than half of the budget are left.
pub fn end_early(run: &Optimization) {
    refused(run, "o");
    try_end_run(run, "o").unwrap();
}

/// The areas `sums` with the agent `a`, and `shifts` with `b`.
pub fn two_agents(run: &Optimization) {
    for (group, name, list, agent) in [
        (0, "sums", ["(add _ _)", "(sub _ _)"], "a"),
        (1, "shifts", ["(shl _ _)", "(shl _ #_)"], "b"),
    ] {
        call(run, "o", "start_agent", wanted(name, &list)).unwrap();
        place(run, group, name, agent);
    }
}

pub fn wait(run: &Optimization) -> Value {
    call(run, "o", "wait_for_news", json!({})).unwrap()
}

#[test]
fn starts_only_what_the_settings_and_the_areas_allow() {
    let (run, folder) = begin(model("toymin"), "start-agent");
    let started = |arguments: Value| call(&run, "o", "start_agent", arguments);
    let with_limit = |limit: u64| {
        let mut arguments = wanted("sums", &["(add _ _)"]);
        arguments["limit"] = limit.into();
        arguments
    };
    // Nobody is told about the argument, but a call that has it hears why it is refused (Q566).
    let mut tools = describe(ORCHESTRATOR).into_iter();
    let tool = tools.find(|tool| tool.name == "start_agent").unwrap();
    let arguments = tool.arguments["properties"].as_object().unwrap();
    assert_eq!(
        Vec::from_iter(arguments.keys()),
        ["description", "list", "name"]
    );
    let other = "every area gets the normal limit of 400 tokens";
    let before = happened(&folder).len();
    for (arguments, expected) in [
        (with_limit(401), other),
        (with_limit(399), other),
        (with_limit(0), other),
        (wanted("two words", &[]), "a name of at most"),
        (wanted("sums", &["(add 1 _)"]), ""),
    ] {
        let error = started(arguments).unwrap_err();
        assert!(error.contains(expected), "{error}");
    }
    assert_eq!(happened(&folder).len(), before);

    started(with_limit(400)).unwrap();
    let error = started(wanted("sums", &["(shl _ _)"])).unwrap_err();
    assert!(error.contains("already"), "{error}");
    // Both have the same entry.
    started(wanted("others", &["(add _ _)"])).unwrap_err();
    started(wanted("shifts", &["(shl _ _)"])).unwrap();
    let error = started(wanted("third", &[])).unwrap_err();
    assert!(error.contains("at most 2 agents"), "{error}");
    let all = run.wanted().unwrap();
    let all: Vec<_> = all.iter().map(|one| (&*one.area.name, one.limit)).collect();
    assert_eq!(all, [("sums", 400), ("shifts", 400)]);

    // Nothing ends while they work, or before they have started.
    for (tool, arguments) in [("end_round", json!({})), ("end_run", json!({"note": "n"}))] {
        let error = call(&run, "o", tool, arguments).unwrap_err();
        assert!(error.contains("`sums`, `shifts`"), "{error}");
    }
    place(&run, 0, "sums", "a");
    place(&run, 1, "shifts", "b");
    end(&run, 0);
    end(&run, 1);
    let ended = call(&run, "o", "end_round", json!({})).unwrap();
    assert_eq!(ended, json!({ "is_done": true, "rounds_left": 1 }));
    assert_eq!(round_ends(&folder), [RoundEndedBy::Orchestrator]);
    call(&run, "o", "end_round", json!({})).unwrap_err();

    let error = started(wanted("sums", &["(add _ _)"])).unwrap_err();
    assert!(error.contains("already"), "{error}");
    run.budget_is(90, false);
    let overview = call(&run, "o", "overview", json!({})).unwrap();
    assert_eq!(overview["rounds_left"], 0);
    let error = started(wanted("again", &["(add _ _)"])).unwrap_err();
    assert!(error.contains("too little of the budget"), "{error}");
    run.budget_is(50, true);
    started(wanted("again", &["(add _ _)"])).unwrap();
    place(&run, 2, "again", "c");
    end(&run, 2);
    let ended = call(&run, "o", "end_round", json!({})).unwrap();
    assert_eq!(ended["rounds_left"], 0);
    let error = started(wanted("more", &[])).unwrap_err();
    assert!(error.contains("no other round"), "{error}");
    call(&run, "o", "end_run", json!({ "note": "the last note" })).unwrap();
    assert_eq!(run.last_note().unwrap().as_deref(), Some("the last note"));
    call(&run, "o", "end_run", json!({ "note": "" })).unwrap_err();
}

/// Q647: only if a round and more than half of the budget are left.
#[test]
fn only_an_early_end_is_refused() {
    for (name, used, is_enough, is_last, is_refused) in [
        ("end-early", 49, true, false, true),
        ("end-at-half", 50, true, false, false),
        ("end-without-a-round", 0, true, true, false),
        ("end-without-the-budget-for-one", 0, false, false, false),
    ] {
        let (run, folder) = begin(model("toymin"), name);
        if is_last {
            let last = Leading {
                rounds: 1,
                ..LEADING
            };
            run.lead_with(last);
        }
        two_agents(&run);
        run.budget_is(used, is_enough);
        // The agents come first, and this is not the refusal that comes once.
        let why = try_end_run(&run, "o").unwrap_err();
        assert!(why.contains("`sums`, `shifts`"), "{name}: {why}");
        end(&run, 0);
        end(&run, 1);
        if is_refused {
            // No area ended at its limit, so the answer names none.
            assert!(!refused(&run, "o").contains("read_notes"), "{name}");
        }
        try_end_run(&run, "o").unwrap_or_else(|why| panic!("{name}: {why}"));
        assert_eq!(refused_count(&folder), usize::from(is_refused), "{name}");
    }
    // Nobody asks the orchestrator if the run must end.
    let (run, folder) = begin(model("toymin"), "forced-end");
    run.begin_report("r").unwrap();
    assert_eq!(refused_count(&folder), 0);
}

fn refused_count(folder: &Path) -> usize {
    let is_it = |event: &&OptimizationEvent| matches!(event, OptimizationEvent::EndRefused { .. });
    happened(folder).iter().filter(is_it).count()
}

/// Of all rounds, the newest first. The orchestrator reads the notes itself.
#[test]
fn the_refusal_names_the_areas_at_their_limit() {
    let limit = harness::LIMIT_USED;
    let begin = |name| {
        let mut settings = settings();
        settings.listed_characters = 200;
        begin_with(model("toymin"), name, settings).0
    };
    let run = begin("end-areas");
    two_agents(&run);
    note(&run, "a", "empty", "");
    note(&run, "a", "long", &"word ".repeat(30));
    // The notes stay with the area if another agent takes over.
    run.take_over("a", "a2").unwrap();
    end_because(&run, 0, limit);
    note(&run, "b", "unused", "not at the limit");
    end(&run, 1);
    call(&run, "o", "end_round", json!({})).unwrap();
    let why = refused(&run, "o");
    let expected = "limit was used up: `sums`, where the agent `a2` has the notes `empty`, `long`.";
    assert!(why.contains(expected), "{why}");
    assert!(!why.contains("word") && !why.contains("shifts"), "{why}");
    let read = json!({ "agent": "a2", "name": "long" });
    let read = call(&run, "o", "read_notes", read).unwrap();
    assert!(read.to_string().contains("word word"), "{read}");

    let run = begin("end-rounds");
    two_agents(&run);
    for number in 0..30 {
        note(&run, "b", &format!("idea-{number:02}"), "a note");
    }
    end_because(&run, 0, limit);
    end_because(&run, 1, limit);
    call(&run, "o", "end_round", json!({})).unwrap();
    let more = Leading {
        rounds: 3,
        ..LEADING
    };
    run.lead_with(more);
    call(&run, "o", "start_agent", wanted("more", &["(xor _ _)"])).unwrap();
    place(&run, 2, "more", "c");
    note(&run, "c", "newest", "a note");
    end_because(&run, 2, limit);
    let why = refused(&run, "o");
    let expected = "used up: `more`, where the agent `c` has the notes `newest`; \
                    `shifts`, where the agent `b` has the notes `idea-00`, `idea-01`";
    assert!(why.contains(expected), "{why}");
    let last = "; `sums`, where nobody wrote a note. A note can";
    assert!(why.contains(last), "{why}");
    let shown = why.matches("`idea-").count();
    assert!((2..30).contains(&shown), "{why}");
    let more = format!(" and {} more; `sums`", 30 - shown);
    assert!(why.contains(&more), "{why}");
}

/// The refusal comes once for the whole run. But whoever did not hear it hears it again.
#[test]
fn the_refusal_comes_once_if_it_was_heard() {
    let model = model("toymin");
    let begin = |name| {
        let (run, folder) = begin(model, name);
        two_agents(&run);
        end(&run, 0);
        end(&run, 1);
        (run, folder)
    };
    let again = |run, folder: &Path| {
        drop::<Optimization>(run);
        let run = resume(model, folder, options()).unwrap();
        run.lead_with(LEADING);
        run.budget_is(37, true);
        run
    };
    // A restart exactly between the refusal and the next call. Perhaps the answer got lost.
    let (run, folder) = begin("refused-restart");
    refused(&run, "o");
    let run = again(run, &folder);
    refused(&run, "o");
    call(&run, "o", "overview", json!({})).unwrap();
    // Now it has gone on, so the next restart changes nothing.
    let run = again(run, &folder);
    try_end_run(&run, "o").unwrap();
    assert_eq!(refused_count(&folder), 2);

    // The same with another orchestrator.
    let (run, folder) = begin("refused-replaced");
    refused(&run, "o");
    run.take_over("o", "p").unwrap();
    refused(&run, "p");
    call(&run, "p", "overview", json!({})).unwrap();
    run.take_over("p", "q").unwrap();
    try_end_run(&run, "q").unwrap();
    assert_eq!(refused_count(&folder), 2);

    // Killed before the next call.
    let (run, folder) = begin("refused-killed");
    refused(&run, "o");
    run.process_stopped("o", false).unwrap();
    refused(&run, "o");
    // It reads the refusal and ends its turn without a call. This survives a restart.
    run.process_stopped("o", true).unwrap();
    let run = again(run, &folder);
    try_end_run(&run, "o").unwrap();
    assert_eq!(refused_count(&folder), 2);

    // In the next round, after other work. A restart of an agent does not matter.
    let (run, folder) = begin("refused-round");
    let more = Leading {
        rounds: 3,
        ..LEADING
    };
    run.lead_with(more);
    refused(&run, "o");
    call(&run, "o", "end_round", json!({})).unwrap();
    call(&run, "o", "start_agent", wanted("more", &["(xor _ _)"])).unwrap();
    place(&run, 2, "more", "c");
    run.process_stopped("c", false).unwrap();
    end(&run, 2);
    try_end_run(&run, "o").unwrap();
    assert_eq!(refused_count(&folder), 1);
}

/// Everything that the orchestrator must react to, and nothing twice.
#[test]
fn the_orchestrator_hears_what_is_new() {
    let (run, _) = begin(model("toymin"), "leader-news");
    // Nobody works, so nothing can come.
    let nothing = wait(&run);
    assert_eq!(nothing["news"], json!([]));
    assert_eq!(nothing["used_percent_of_budget"], 37);
    two_agents(&run);
    note(&run, "a", "idea", "a note");
    submit(&run, "a", XOR_XOR, json!([])).unwrap();
    work(&run);
    // No other tool swallows the question.
    call(&run, "o", "overview", json!({})).unwrap();
    call(&run, "o", "list_rules", json!({})).unwrap();
    let asked = wait(&run);
    assert_eq!(asked["news"][0]["about"], "new_rule");
    assert_eq!(asked["working"], json!(["sums", "shifts"]));
    let question = asked["news"][0]["question"].clone();
    let answer = json!({ "question": question, "answer": "in_scope", "reason": "a reason" });
    call(&run, "o", "decide", answer.clone()).unwrap();
    call(&run, "o", "decide", answer).unwrap_err();

    let large = json!({ "about": "area_too_large", "text": "the other half" });
    call(&run, "b", "ask_orchestrator", large).unwrap();
    let too_large = wait(&run)["news"][0].clone();
    assert_eq!(too_large["about"], "area_too_large");
    let arguments =
        json!({ "question": too_large["question"], "answer": "in_scope", "reason": "" });
    let error = call(&run, "o", "decide", arguments).unwrap_err();
    assert!(error.contains("still the same"), "{error}");
    let change = |name: &str| json!({ "areas": [{ "name": name, "list": ["(shl _ _)"] }] });
    call(&run, "o", "change_areas", change("unknown")).unwrap_err();
    call(&run, "o", "change_areas", change("shifts")).unwrap();
    let yours = call(&run, "b", "list_areas", json!({})).unwrap();
    assert_eq!(yours["yours"], json!(["(shl _ _)"]));
    let all = call(&run, "o", "overview", json!({})).unwrap();
    assert_eq!(all["areas"][1]["list"], json!(["(shl _ _)"]));
    assert_eq!(all["areas"][0]["agent"], "a");
    assert_eq!(all["submissions"][0]["submission"], 1);
    assert_eq!(all["open_questions"].as_array().unwrap().len(), 1);
    let one = json!({ "agent": "a", "submission": 1 });
    let one = call(&run, "o", "overview", one).unwrap();
    assert_eq!(one["note"]["text"], "a note");

    end(&run, 0);
    end(&run, 1);
    let ended = wait(&run);
    assert_eq!(ended["news"].as_array().unwrap().len(), 2, "{ended}");
    assert_eq!(ended["working"], json!([]));
    assert!(ended["news"][0].as_str().unwrap().contains("`sums`"));
    assert_eq!(wait(&run)["news"], json!([]));
}

/// The server waits for all calls, so each of these must wake one that waits.
#[test]
fn waiting_always_ends() {
    let ends: [(&str, fn(&Optimization), &str); 6] = [
        ("news", |run| end(run, 0), "`sums`"),
        ("stopped", |run| run.stop_waiting(), "the run stops"),
        (
            "process",
            |run| run.process_stopped("o", false).unwrap(),
            "the run stops",
        ),
        (
            "replaced",
            |run| run.take_over("o", "p").unwrap(),
            "another agent",
        ),
        (
            "question",
            |run| {
                let large = json!({ "about": "area_too_large", "text": "half" });
                call(run, "a", "ask_orchestrator", large).unwrap();
            },
            "area_too_large",
        ),
        ("report", |run| report(run, "a"), "has reported a problem"),
    ];
    for (name, act, expected) in ends {
        let (run, _) = begin(model("toymin"), &format!("waiting-{name}"));
        two_agents(&run);
        thread::scope(|scope| {
            let (sender, answers) = mpsc::channel();
            let run = &run;
            scope.spawn(move || sender.send(call(run, "o", "wait_for_news", json!({}))));
            let early = answers.recv_timeout(Duration::from_millis(300));
            act(run);
            let answer = answers.recv_timeout(SOON);
            // Otherwise a failure would wait for ever.
            run.stop_waiting();
            assert!(early.is_err(), "{name}: {early:?}");
            let answer = json!(answer.unwrap()).to_string();
            assert!(answer.contains(expected), "{name}: {answer}");
        });
        // A call that comes after the stop must not wait either.
        let after = call(&run, "o", "wait_for_news", json!({}));
        assert!(after.is_err(), "{name}: {after:?}");
    }
}

fn report(run: &Optimization, agent: &str) {
    let arguments = json!({ "kind": "general", "text": "secret text" });
    call(run, agent, "report_problem", arguments).unwrap();
}

/// Q524: one line for an agent that has reported something, without its text, once and also after a restart.
#[test]
fn the_orchestrator_hears_of_reports() {
    let model = model("toymin");
    let (run, folder) = begin(model, "news-reports");
    two_agents(&run);
    // Not its own ones.
    report(&run, "o");
    // One line for all that it has not heard of.
    report(&run, "a");
    report(&run, "a");
    let expected =
        json!(["The agent `a` of the area `sums` has reported a problem. `overview` shows it"]);
    assert_eq!(wait(&run)["news"], expected);
    drop(run);
    // Nobody knows whether it has arrived.
    let run = resume(model, &folder, options()).unwrap();
    run.lead_with(LEADING);
    assert_eq!(wait(&run)["news"], expected);
    let all = call(&run, "o", "overview", json!({})).unwrap();
    assert_eq!(all["reports"][1]["text"], "secret text", "{all}");
    drop(run);
    let run = resume(model, &folder, options()).unwrap();
    run.lead_with(LEADING);
    report(&run, "b");
    let news = wait(&run)["news"].clone();
    assert_eq!(news.as_array().unwrap().len(), 1, "{news}");
    assert!(news[0].as_str().unwrap().contains("`shifts`"), "{news}");
}

/// What nobody has reacted to comes again, after a kill and for the next orchestrator.
#[test]
fn no_news_are_lost() {
    let model = model("toymin");
    let (run, folder) = begin(model, "lost-news");
    two_agents(&run);
    let large = json!({ "about": "area_too_large", "text": "half" });
    call(&run, "b", "ask_orchestrator", large).unwrap();
    end(&run, 0);
    let first = wait(&run);
    assert_eq!(first["news"].as_array().unwrap().len(), 2);
    drop(run);
    let run = resume(model, &folder, options()).unwrap();
    run.lead_with(LEADING);
    assert_eq!(wait(&run)["news"], first["news"]);
    // Its process stopped, and perhaps the answer has not arrived.
    run.process_stopped("o", false).unwrap();
    assert_eq!(wait(&run)["news"], first["news"]);
    run.take_over("o", "p").unwrap();
    let again = call(&run, "p", "wait_for_news", json!({})).unwrap();
    assert_eq!(again["news"], first["news"]);
    // It goes on, so it has them. An open question still comes again for the next one.
    call(&run, "p", "overview", json!({})).unwrap();
    run.take_over("p", "q").unwrap();
    let again = call(&run, "q", "wait_for_news", json!({})).unwrap();
    assert_eq!(again["news"], json!([first["news"][0]]));
}

/// Q462: only the orchestrator hears the share of the budget. No agent hears a reason, or the
/// name or the description of the area of another one.
#[test]
fn agents_hear_nothing_of_the_orchestrator() {
    let (run, folder) = begin(model("toymin"), "leader-secrets");
    run.budget_is(4711, true);
    two_agents(&run);
    note(&run, "a", "idea", "secretnote");
    submit(&run, "a", XOR_XOR, json!([])).unwrap();
    note(&run, "b", "idea", "own");
    submit(&run, "b", SUB_ADD, json!([])).unwrap();
    let large = json!({ "about": "area_too_large", "text": "half" });
    call(&run, "b", "ask_orchestrator", large).unwrap();
    work(&run);
    for question in wait(&run)["news"].as_array().unwrap() {
        let arguments = json!({
            "question": question["question"],
            "answer": "outside_of_area",
            "reason": "secretreason",
        });
        call(&run, "o", "decide", arguments).unwrap();
    }
    let change = json!({ "areas": [{ "name": "shifts", "list": ["(shl _ _)"] }] });
    call(&run, "o", "change_areas", change).unwrap();
    end(&run, 0);
    for (tool, arguments) in [
        ("work_list", json!({ "wait": true })),
        ("work_list", json!({ "submission": 1 })),
        ("list_areas", json!({ "pattern": "(add _ _)" })),
        ("list_rules", json!({ "others": true })),
        ("read_notes", json!({})),
    ] {
        call(&run, "b", tool, arguments).unwrap();
    }
    let leading = [
        "overview",
        "wait_for_news",
        "start_agent",
        "decide",
        "end_run",
    ];
    for tool in leading {
        call(&run, "b", tool, json!({})).unwrap_err();
    }
    let mut calls = vec![];
    let mut news = 0;
    for line in lines(&folder) {
        match line.event {
            Event::Called { agent, .. } if agent == "b" => calls.push(line.number),
            Event::Answered { call, answer, .. } if calls.contains(&call) => {
                let text = json!(answer).to_string();
                news += usize::from(text.contains("\"news\""));
                let of_others = ["sums", "shifts", "plan of", "xor_xor"];
                for secret in ["secret", "4711", "percent"].iter().chain(&of_others) {
                    assert!(!text.contains(secret), "{secret}: {text}");
                }
            }
            _ => {}
        }
    }
    assert!(news > 0, "it heard nothing at all");
}

#[test]
fn another_agent_writes_the_report() {
    let (run, _) = begin(model("toymin"), "report");
    two_agents(&run);
    let problem = json!({ "kind": "general", "text": "too slow" });
    call(&run, "a", "report_problem", problem).unwrap();
    // The orchestrator has both tools too, and the agent of the report has neither.
    let problem = json!({ "kind": "harness", "text": "no filter" });
    call(&run, "o", "report_problem", problem.clone()).unwrap();
    let found = call(&run, "o", "find_instructions", json!({ "name": "add" })).unwrap();
    assert!(found.to_string().contains("ADD"), "{found}");
    end(&run, 0);
    end(&run, 1);
    end_early(&run);
    call(&run, "o", "write_report", json!({ "text": "r" })).unwrap_err();
    run.begin_report("r").unwrap();
    let all = call(&run, "r", "overview", json!({})).unwrap();
    assert_eq!(
        all["reports"],
        json!([
            { "agent": "a", "kind": "general", "text": "too slow" },
            { "agent": "o", "kind": "harness", "text": "no filter" },
        ])
    );
    call(&run, "r", "report_problem", problem).unwrap_err();
    call(&run, "r", "find_instructions", json!({})).unwrap_err();
    call(&run, "r", "start_agent", wanted("more", &[])).unwrap_err();
    run.take_over("r", "s").unwrap();
    let worker = run.worker(Job::Report).unwrap().unwrap();
    assert_eq!((&*worker.agent, worker.has_taken_over), ("s", true));
    call(&run, "s", "write_report", json!({ "text": "the report" })).unwrap();
    call(&run, "s", "write_report", json!({ "text": "other" })).unwrap_err();
    assert_eq!(run.report().unwrap().as_deref(), Some("the report"));
}

/// A long list fills the conversation of whoever asks for it, and of each agent that takes over.
#[test]
fn a_long_list_of_rules_is_shortened() {
    let listed = |name, characters| {
        let mut settings = settings();
        settings.listed_characters = characters;
        let (run, _) = begin_with(model("toymin"), name, settings);
        two_agents(&run);
        move |agent, arguments| call(&run, agent, "list_rules", arguments).unwrap()
    };
    let gone = |name, rule: &str| {
        let (run, _) = begin_with(model("toymin"), name, settings());
        two_agents(&run);
        call(&run, "o", "list_rules", json!({ "after": rule })).unwrap_err()
    };
    let names = |answer: &Value| -> Vec<_> {
        let rules = answer["rules"].as_array().unwrap().iter();
        rules.map(|rule| rule["id"]["name"].clone()).collect()
    };
    let whole = listed("whole-list", 100_000);
    let all = whole("o", json!({}));
    assert_eq!(all["left_out"], 0);
    assert!(!all["note"].as_str().unwrap().contains("pattern"), "{all}");

    let most = all["rules"].to_string().len() / 2;
    let short = listed("short-list", most);
    for (agent, arguments) in [("o", json!({})), ("a", json!({ "others": true }))] {
        let part = short(agent, arguments);
        let (shown, all) = (names(&part), names(&all));
        assert!(!shown.is_empty() && shown.len() < all.len(), "{part}");
        assert_eq!(shown, all[..shown.len()]);
        assert_eq!(part["left_out"], all.len() - shown.len());
        assert!(part["rules"].to_string().len() <= most + 2 + shown.len());
        assert!(
            part["note"].as_str().unwrap().contains("`pattern`"),
            "{part}"
        );
    }
    // The name in the note leads to the next part, and the last part has no such note. Also
    // if each rule is longer than an answer may be.
    let single = listed("single-rules", 1);
    for (agent, others) in [("o", false), ("a", true)] {
        for list in [&short, &single] {
            let mut seen = vec![];
            let mut arguments = json!({});
            if others {
                arguments["others"] = json!(true);
            }
            loop {
                let part = list(agent, arguments.clone());
                let shown = names(&part);
                let last = shown.last().expect("each part has a rule").clone();
                seen.extend(shown);
                assert_eq!(part["left_out"], names(&all).len() - seen.len());
                let note = part["note"].as_str().unwrap();
                let next = format!("`{}` as `after`", last.as_str().unwrap());
                assert_eq!(note.contains(&next), part["left_out"] != 0, "{note}");
                if part["left_out"] == 0 {
                    break;
                }
                arguments["after"] = last;
            }
            assert_eq!(seen, names(&all));
        }
    }
    // The last rule can go away in the meantime.
    let why = gone("gone-rule", "gone");
    assert!(
        why.contains("`gone`") && why.contains("without `after`"),
        "{why}"
    );
    // The advice about the pattern helps, too.
    let add = json!({ "pattern": "(add _ _)" });
    let (narrow, same) = (short("o", add.clone()), whole("o", add));
    assert_eq!(
        (&narrow["left_out"], &narrow["rules"]),
        (&json!(0), &same["rules"])
    );
}

/// The program can be killed after each line. Then every call has an answer, no answer says
/// that nothing changed if something did, and the same calls lead to the same end.
#[test]
fn leading_continues_wherever_it_was_killed() {
    let model = model("toymin");
    let (run, folder) = begin(model, "killed-leader");
    two_agents(&run);
    let change = json!({ "areas": [{ "name": "shifts", "list": ["(shl _ _)"] }] });
    call(&run, "o", "change_areas", change).unwrap();
    end(&run, 0);
    end(&run, 1);
    call(&run, "o", "end_round", json!({})).unwrap();
    end_early(&run);
    drop(run);
    let text = fs::read_to_string(log(&folder)).unwrap();
    let all: Vec<_> = text.lines().collect();
    let events: Vec<_> = lines(&folder).into_iter().map(|line| line.event).collect();
    let is_begin = |event: &Event| {
        let Event::Optimization(happened) = event else {
            return false;
        };
        matches!(happened, OptimizationEvent::Began { .. })
    };
    let first = events.iter().position(is_begin).unwrap();
    for count in first + 1..all.len() {
        let last = &events[count - 1];
        // The other lines change nothing about it.
        if !matches!(last, Event::Optimization(_) | Event::Called { .. }) {
            continue;
        }
        fs::write(log(&folder), all[..count].join("\n") + "\n").unwrap();
        let run = resume(model, &folder, options()).unwrap_or_else(|e| panic!("{count}: {e}"));
        run.lead_with(LEADING);
        run.budget_is(37, true);
        let wants = events[..count].iter().filter(|event| {
            let Event::Optimization(happened) = event else {
                return false;
            };
            matches!(happened, OptimizationEvent::AgentWanted { .. })
        });
        assert_eq!(run.wanted().unwrap().len(), wants.count(), "{count}");
        call(&run, "o", "overview", json!({})).unwrap();
        if let Event::Called { .. } = last {
            let answer = lines(&folder)
                .into_iter()
                .find_map(|line| match line.event {
                    Event::Answered { call, answer, .. } if call as usize == count - 1 => {
                        Some(answer)
                    }
                    _ => None,
                });
            let error = answer.unwrap().unwrap_err();
            assert!(error.contains("`overview`"), "{count}: {error}");
        }
        let is_over = run.last_note().unwrap().is_some();
        let wanted = run.wanted().unwrap();
        let is_working = wanted.iter().any(|one| one.has_ended.is_none());
        // Only a call after the refusal shows that the orchestrator has heard it.
        let refusal = |event: &Event| {
            let Event::Optimization(happened) = event else {
                return false;
            };
            matches!(happened, OptimizationEvent::EndRefused { .. })
        };
        let refusal = events[..count].iter().position(refusal);
        let is_call = |event: &Event| matches!(event, Event::Called { .. });
        let has_heard = refusal.is_some_and(|at| events[at..count].iter().any(is_call));
        if !is_over && !is_working && !has_heard {
            refused(&run, "o");
        }
        let ended = try_end_run(&run, "o");
        assert_eq!(ended.is_ok(), !is_over && !is_working, "{count}: {ended:?}");
    }
}

/// What waited for the orchestrator goes to the agent of a fitting area in the next round, with
/// its note, and with nothing else.
#[test]
fn a_waiting_idea_goes_to_the_next_round() {
    let model = model("toymin");
    let (run, folder) = begin(model, "waiting-idea");
    two_agents(&run);
    note(&run, "a", "idea", "the note of a");
    note(&run, "a", "other", "a secret note");
    let waits = submit(&run, "a", XOR_XOR, json!([])).unwrap();
    assert_eq!(waits["state"], "waits_for_orchestrator");
    // Without a result, and nobody was asked about it.
    submit(&run, "a", SUB_ADD, json!([])).unwrap();
    end(&run, 0);
    end(&run, 1);
    call(&run, "o", "end_round", json!({})).unwrap();

    for (group, name, list, agent) in [(2, "more", "(shl _ _)", "c"), (3, "xors", "(xor _ _)", "d")]
    {
        call(&run, "o", "start_agent", wanted(name, &[list])).unwrap();
        place(&run, group, name, agent);
    }
    assert_eq!(run.ideas("c").unwrap(), []);
    let expected = [Idea {
        submission: 1,
        note: "the note of a".into(),
    }];
    assert_eq!(run.ideas("d").unwrap(), expected);
    drop(run);
    let run = resume(model, &folder, options()).unwrap();
    run.lead_with(LEADING);
    assert_eq!(run.ideas("d").unwrap(), expected);
    run.take_over("d", "e").unwrap();
    assert_eq!(run.ideas("e").unwrap(), expected);
    work(&run);
    assert_eq!(show(&run, "e", 1)["state"], "proved");
    // For another version, it writes a note of its own.
    note(&run, "e", "idea", "the note of e");
    let next = submit(&run, "e", XOR_XOR, json!([])).unwrap();
    assert_eq!(next["submission"], 2, "{next}");
    assert!(!json!(lines(&folder).last()).to_string().contains("secret"));
}

/// The same for a measured one, but never for an accepted one.
#[test]
fn a_measured_idea_goes_to_the_next_round() {
    let mut test = Test::new("measured-idea");
    test.options.has_areas = true;
    for both in ["add_sub+double", "double+add_sub"] {
        together(&test, both, RUNS - 6, OTHERS + 6);
    }
    let run = test.try_start().unwrap();
    run.lead_with(LEADING);
    run.budget_is(37, true);
    run.begin("o", None).unwrap();
    two_agents(&run);
    for (agent, rule) in [("a", ADD_SUB), ("b", DOUBLE)] {
        note(&run, agent, "idea", "text");
        submit(&run, agent, rule, json!([])).unwrap();
        assert_eq!(finish(&run, agent, 1)["state"], "measured");
    }
    assert_eq!(accept_and_work(&run, "a", 1).unwrap()["is_accepted"], true);
    end(&run, 0);
    end(&run, 1);
    call(&run, "o", "end_round", json!({})).unwrap();
    for (group, name, list, agent) in [
        (2, "more", ["(add _ _)", "(sub _ _)"], "c"),
        (3, "again", ["(shl _ _)", "(shl _ #_)"], "d"),
    ] {
        call(&run, "o", "start_agent", wanted(name, &list)).unwrap();
        place(&run, group, name, agent);
    }
    assert_eq!(run.ideas("c").unwrap(), []);
    assert_eq!(run.ideas("d").unwrap().len(), 1);
    // Whoever reads the results knows who had the idea, but its new agent does not hear it.
    let all = call(&run, "o", "overview", json!({})).unwrap();
    let all = all["submissions"].as_array().unwrap();
    let handed = all.iter().find(|one| one["agent"] == "d").unwrap();
    assert_eq!(handed["first_agent"], "b");
    assert!(!all.iter().any(|one| one["first_agent"] == "a"));
    let shown = [
        show(&run, "d", 1),
        call(&run, "d", "work_list", json!({})).unwrap(),
    ];
    assert!(!json!(shown).to_string().contains("first_agent"));
    // The rules have changed since, so `accept` measures it again, and the agent has not seen
    // that result.
    assert_eq!(finish(&run, "d", 1)["state"], "measured");
    let again = accept_and_work(&run, "d", 1).unwrap();
    assert_eq!(again["is_accepted"], false, "{again}");
    assert!(again["measured"].is_object(), "{again}");
    assert_eq!(accept_and_work(&run, "d", 1).unwrap()["is_accepted"], true);
    assert_eq!(run.ideas("d").unwrap(), []);
}

/// Then a question has no answer, and nobody waits for one. It stays open for the report.
#[test]
fn nobody_waits_for_an_orchestrator_that_is_gone() {
    let (run, _) = begin(model("toymin"), "leader-gone");
    let outside = RunnerEvent::Place {
        round: 0,
        group: 9,
        limit: 400.0,
        text: String::new(),
        is_outside: true,
        is_report: false,
    };
    run.record_runner(outside).unwrap();
    two_agents(&run);
    note(&run, "a", "idea", "a note");
    let waits = submit(&run, "a", XOR_XOR, json!([])).unwrap();
    assert_eq!(waits.get("question"), None);
    let large = json!({ "about": "area_too_large", "text": "why" });
    let done = call(&run, "a", "ask_orchestrator", large.clone()).unwrap();
    assert_eq!(done, json!({ "is_done": true }));
    end(&run, 9);
    let shown = show(&run, "a", 1);
    assert_eq!(shown["state"], "waits_for_orchestrator");
    let expected = "nobody can answer this question any more, so go on with other ideas";
    assert_eq!(shown["question"], expected);
    // Also about what it asked by itself, before and after the end.
    assert_eq!(shown["news"], json!([expected]));
    let answer = call(&run, "b", "ask_orchestrator", large).unwrap();
    assert_eq!(answer, json!({ "question": expected }));
    assert_eq!(news(&run, "b"), [""; 0]);
    assert_eq!(run.questions().unwrap().len(), 3);

    // At the limit for open questions, no text says that an answer will come (Q425).
    // Each needs its own note, because rules of one idea can share a question (Q523).
    let submit_new = |number: usize| {
        let name = format!("idea{number}");
        note(&run, "a", &name, "a note");
        let arguments = json!({ "note": name, "rules": XOR_XOR });
        call(&run, "a", "submit_change", arguments).unwrap()
    };
    let most = options().open_questions;
    for number in 3..=most {
        let answer = submit_new(number);
        assert_eq!(answer["state"], "waits_for_orchestrator", "{answer}");
    }
    let answer = submit_new(most + 1);
    assert_eq!(answer["state"], "refused", "{answer}");
    assert_eq!(answer["refused"], json!([expected]));
    let answer = submit(&run, "a", DOUBLE, json!([])).unwrap();
    assert_eq!(answer["state"], "refused", "{answer}");
    let about = json!({
        "about": "refused_idea", "submission": answer["submission"], "text": "why",
    });
    let error = call(&run, "a", "ask_orchestrator", about).unwrap_err();
    assert_eq!(error, expected);

    // The report does not take the areas for unfinished work of somebody.
    run.begin_report("r").unwrap();
    let all = call(&run, "r", "overview", json!({})).unwrap();
    let ended = "the run stopped before this area was finished";
    assert_eq!(all["areas"][1]["has_ended"], ended);
}
