//! An orchestrator, its agents and the agent of the final report, all with the real tools of
//! an optimization.
use std::{
    collections::{BTreeMap, BTreeSet},
    process,
    sync::mpsc,
};

use harness::{
    Optimization,
    log::{OptimizationEvent, Progress},
};
use runner::{Budget, Ended, Interrupts, Optimizing, Stop, how_ended, optimize};
use server::optimization::{self, StartingRules};

use super::{base, *};

/// The test whose runner is in another process.
pub const INTERRUPTED: &str = "optimizing_interrupted";
const ORCHESTRATOR: &str = FIRST;
const SUMS: &str = "round1-group2-agent1";
const SHIFTS: &str = "round1-group3-agent1";
const DONE: &str = "the agent has nothing more to do";
const LIMIT_USED: &str = "the token limit is used up";

/// The settings of all tests here.
const OPTIONS: Optimizing = Optimizing {
    budget: Budget {
        whole: 100_000.0,
        reserve: 1000.0,
        for_a_round: 100.0,
    },
    rounds: 1,
    agents_in_a_round: 3,
    orchestrator_limit: 10_000.0,
    before_limit_share: 0.8,
    raise_budget_to: None,
    starting: StartingRules::WithoutSearch,
};

/// Where [`base::base`] makes the first run.
fn folder_of(name: &str) -> String {
    format!("optimization-{name}/{RUN}")
}

/// The optimization is a folder in the one of its first run, and has the same name.
fn at(name: &str) -> Test {
    let mut test = Test::at(&folder_of(name), 0);
    test.settings.agents = 2;
    test.settings.entry_limit = 5000.0;
    test
}

fn test(name: &str) -> Test {
    let first = base::base(name);
    let log = fs::read(first.join(RUN).join("log.jsonl")).unwrap();
    let mut test = Test::new(&folder_of(name), 0);
    fs::write(test.folder.join("log.jsonl"), log).unwrap();
    let Test { settings, .. } = at(name);
    test.settings = settings;
    test
}

fn open(test: &Test, options: harness::Options) -> Optimization<'static> {
    let runs = test.folder.parent().unwrap();
    let names = (RUN, RUN);
    match test.log().is_empty() {
        true => base::try_start(model("toymin"), runs, names, options).unwrap(),
        false => base::try_resume(model("toymin"), runs, names, options).unwrap(),
    }
}

/// Starts it, or continues it.
fn work(test: &Test, options: &Optimizing) -> Result<Result<(), Stop>, String> {
    work_with(test, options, base::options())
}

fn work_with(
    test: &Test,
    options: &Optimizing,
    harness: harness::Options,
) -> Result<Result<(), Stop>, String> {
    let interrupts = Interrupts::listen().unwrap();
    optimize(&open(test, harness), &test.settings, options, &interrupts)
}

/// Waits for news with a question. The end of an agent can come before it.
const WAIT_FOR_QUESTION: &str = r#"
call wait_for_news '{}'
until grep -qF '"question":' "$seen/wait_for_news"; do
    # Then nobody is left who could ask.
    ! grep -qF '"working":[]' "$seen/wait_for_news" || exit 97
    call wait_for_news '{}'
done
"#;

/// Answers the question in the last news.
fn decide(answer: &str) -> String {
    format!(
        r#"number=$(grep -o '"question":[0-9]*' "$seen/wait_for_news" | grep -o '[0-9]*$')
call decide '{{"question": '"$number"', "answer": "{answer}", "reason": "secretreason"}}'
"#
    )
}

fn happened(test: &Test) -> Vec<OptimizationEvent> {
    let events = test.lines().into_iter().map(|line| line.event);
    let events = events.filter_map(|event| match event {
        Event::Optimization(happened) => Some(happened),
        _ => None,
    });
    events.collect()
}

fn reports(test: &Test) -> Vec<String> {
    let reports = happened(test).into_iter().filter_map(|event| match event {
        OptimizationEvent::ReportWritten { text, .. } => Some(text),
        _ => None,
    });
    reports.collect()
}

/// The names of the areas with a place, in the order of the log.
fn places(test: &Test) -> Vec<String> {
    test.pick(|event| match event {
        RunnerEvent::Place {
            text,
            is_outside: false,
            is_report: false,
            ..
        } => Some(text),
        _ => None,
    })
}

/// Everything that this agent heard.
fn heard(test: &Test, name: &str) -> String {
    let mut calls = vec![];
    let mut heard = String::new();
    for line in test.lines() {
        match line.event {
            Event::Called { agent, .. } if agent == name => calls.push(line.number),
            Event::Answered { call, answer, .. } if calls.contains(&call) => {
                heard += &json!(answer).to_string();
            }
            Event::Runner(RunnerEvent::Agent {
                agent,
                system,
                first_message,
                tools,
                ..
            }) if agent == name => heard += &[system, first_message, tools].concat(),
            _ => {}
        }
    }
    heard
}

/// Submits an idea that is outside of every area here, so the orchestrator is asked.
fn ask_about_xor() -> String {
    let note = json!({ "name": "idea", "text": "secretnote" });
    let submission = json!({
        "rules": "select xor_xor\n  (xor (xor $a $b) $b)\n  MOV rd=$dst ra=$a",
        "replaces": [],
        "note": "idea",
    });
    format!("call write_notes '{note}'\ncall submit_change '{submission}'\n")
}

/// Two areas, a question that is refused and one that is allowed, a smaller area, and an agent
/// more. No agent hears why, or of the others.
#[test]
fn an_orchestrator_leads_its_agents() {
    let test = test("optimizing");
    let change = json!({ "areas": [{ "name": "shifts", "list": ["(shl _ _)"] }] });
    let orchestrator = [
        &*start_agent("sums", &["(add _ _)", "(sub _ _)"]),
        &start_agent("shifts", &["(shl _ _)", "(shl _ #_)"]),
        WAIT_FOR_QUESTION,
        &decide("outside_of_area"),
        "touch \"$steps/refused\"\n",
        WAIT_FOR_QUESTION,
        &format!("call change_areas '{change}'\n"),
        &start_agent("late", &["(shl _ #_)"]),
        &decide("in_scope"),
        "touch \"$steps/allowed\"\n",
        WAIT_FOR_ALL,
        "call end_round '{}'\n",
        &end_run(),
    ];
    test.step(ORCHESTRATOR, 0, &orchestrator.concat());
    let sums = [
        &*ask_about_xor(),
        "wait_for refused\ncall work_list '{\"submission\": 1}'\n",
        &finished("done"),
    ];
    test.step(SUMS, 0, &sums.concat());
    let large = json!({ "about": "area_too_large", "text": "secrethalf" });
    let shifts = [
        &*format!("wait_for refused\ncall ask_orchestrator '{large}'\n"),
        "wait_for allowed\ncall list_areas '{}'\ncall read_notes '{}'\n",
        &finished("done"),
    ];
    test.step(SHIFTS, 0, &shifts.concat());
    let late = "round1-group4-agent1";
    let more = "call list_areas '{}'\ncall list_rules '{\"others\": true}'\n";
    test.step(late, 0, &[more, &*finished("done")].concat());
    let report = "round1-group5-agent1";
    test.step(report, 0, &write_report());
    assert_eq!(work(&test, &OPTIONS), Ok(Ok(())));

    assert_eq!(places(&test), ["sums", "shifts", "late"]);
    assert_eq!(test.ends(), [DONE; 5]);
    assert_eq!(reports(&test), ["the report"]);
    let decided = happened(&test).into_iter().filter_map(|event| match event {
        OptimizationEvent::Decided { is_allowed, .. } => Some(is_allowed),
        _ => None,
    });
    assert_eq!(decided.collect::<Vec<_>>(), [false, true]);
    let sums = heard(&test, SUMS);
    assert!(sums.contains("outside of your area"), "{sums}");
    let shifts = heard(&test, SHIFTS);
    assert!(shifts.contains(r#""yours":["(shl _ _)"]"#), "{shifts}");
    for (agent, own, others) in [
        (SUMS, "sums", ["plan of shifts", "plan of late"]),
        (SHIFTS, "shifts", ["plan of sums", "plan of late"]),
        (late, "late", ["plan of sums", "plan of shifts"]),
    ] {
        let heard = heard(&test, agent);
        assert!(heard.contains(&format!("the plan of {own}")), "{heard}");
        for secret in ["secretreason", "used_percent", "last note"]
            .iter()
            .chain(&others)
        {
            assert!(!heard.contains(secret), "{agent} heard {secret}");
        }
        for text in ["secretnote", "secrethalf"] {
            // Only its author can read it again.
            assert!(agent == SUMS || !heard.contains(text), "{agent}: {text}");
        }
    }
    assert!(heard(&test, report).contains("the last note"));
    assert_eq!(how_ended(&test.lines()), Ok(Ended::Finished));
    // Nothing starts again after the end.
    assert_eq!(work(&test, &OPTIONS), Ok(Ok(())));
    assert_eq!(how_ended(&test.lines()), Ok(Ended::Finished));
    assert_eq!(test.agents().len(), 5);
}

/// The instructions, the tools and what they do fit together, also if the option is missing
/// when it continues. Nothing is measured here, so no share is known.
#[test]
fn hears_of_the_shares_only_if_the_optimization_shows_them() {
    for (name, shows_shares) in [
        ("optimizing_without_shares", false),
        ("optimizing_with_shares", true),
    ] {
        let test = test(name);
        let start = harness::Options {
            shows_shares,
            ..base::options()
        };
        drop(open(&test, start));
        let asks = match shows_shares {
            true => "call time_shares '{}'\ncall pattern_cycles '{\"pattern\": \"(add _ _)\"}'\n",
            false => "",
        };
        let areas = start_agent("sums", &["(add _ _)"]);
        let orchestrator = [asks, &areas, WAIT_FOR_ALL, &end_run()].concat();
        test.step(ORCHESTRATOR, 0, &orchestrator);
        test.step(SUMS, 0, &[asks, &finished("done")].concat());
        let report = "round1-group3-agent1";
        test.step(report, 0, &write_report());
        assert_eq!(work(&test, &OPTIONS), Ok(Ok(())));
        for agent in [ORCHESTRATOR, SUMS] {
            let heard = heard(&test, agent);
            for tool in ["time_shares", "pattern_cycles"] {
                assert_eq!(heard.contains(tool), shows_shares, "{agent}: {tool}");
            }
            // Of both tools.
            let answers = heard.matches("It is not known yet which share").count();
            assert_eq!(answers, 2 * usize::from(shows_shares), "{agent}");
        }
        for tool in ["time_shares", "pattern_cycles"] {
            assert!(!heard(&test, report).contains(tool), "{tool}");
        }
    }
}

/// A runner that never lets the orchestrator stop would spend everything.
#[test]
fn each_role_has_its_limit() {
    let mut test = test("optimizing_limits");
    test.settings.agents = 1;
    test.settings.entry_limit = 1000.0;
    // The second area still waits when the orchestrator has used up its limit.
    let orchestrator = [
        &*start_agent("sums", &["(add _ _)"]),
        &start_agent("shifts", &["(shl _ _)"]),
        "wait_for sums\nsleep 1\n",
        &working(300, 0),
    ];
    test.step(ORCHESTRATOR, 0, &orchestrator.concat());
    // It hears that its limit is near, and then uses it up.
    let mut messages = vec![begun("session")];
    messages.extend(answer("a", 850, 0));
    messages.push(result("a"));
    let near = format!(
        "last='{}'\ntouch \"$steps/sums\"\nsleep 3\n{}hang\n",
        ended("interrupted", 850, 0),
        print(&messages)
    );
    test.step(SUMS, 0, &near);
    test.step(SUMS, 1, &working(200, 0));
    let report = "round1-group4-agent1";
    test.step(report, 0, &write_report());
    let options = Optimizing {
        orchestrator_limit: 250.0,
        ..OPTIONS
    };
    assert_eq!(work(&test, &options), Ok(Ok(())));
    let ends = [
        LIMIT_USED,
        "the orchestrator works no more",
        LIMIT_USED,
        DONE,
    ];
    assert_eq!(test.ends(), ends);
    let told = test.arguments(SUMS, 1).join("\n");
    assert!(told.contains("Your work in this area ends soon"), "{told}");
    assert_eq!(reports(&test), ["the report"]);
}

/// Then only the final report is written, from the reserve.
#[test]
fn the_report_comes_also_without_a_budget() {
    let test = test("optimizing_budget");
    // The stop ends its call. As Claude Code does, it has written a message before, and then
    // waits until it is interrupted.
    let orchestrator = [
        &*format!("last='{}'\n", ended("interrupted", 0, 0)),
        &print(&[begun("session")]),
        &start_agent("sums", &["(add _ _)"]),
        "touch \"$steps/started\"\ncall wait_for_news '{}'\nhang\n",
    ];
    test.step(ORCHESTRATOR, 0, &orchestrator.concat());
    test.step(SUMS, 0, &format!("wait_for started\n{}", working(1000, 0)));
    test.step("round1-group3-agent1", 0, &write_report());
    let options = Optimizing {
        budget: Budget {
            whole: 1900.0,
            ..OPTIONS.budget
        },
        ..OPTIONS
    };
    assert_eq!(work(&test, &options), Ok(Err(Stop::BudgetUsed)));
    assert_eq!(reports(&test), ["the report"]);
    assert_eq!(how_ended(&test.lines()), Ok(Ended::BudgetUsed));
}

/// What `runner_in_another_process` does.
pub fn in_this_process(name: &str) {
    let result = work(&at(name), &OPTIONS);
    assert_eq!(result, Ok(Err(Stop::Interrupted)));
    std::process::exit(7);
}

/// Its call has no end of its own, and the server waits for all calls.
#[test]
fn ctrl_c_ends_waiting_for_news() {
    let test = test(INTERRUPTED);
    let orchestrator = start_agent("sums", &["(add _ _)"]);
    let waits = [&*orchestrator, WAIT_FOR_ALL].concat();
    test.step(ORCHESTRATOR, 0, &waits);
    test.step(SUMS, 0, &working(100, 0));
    let mut runner = in_another_process(INTERRUPTED).spawn().unwrap();
    // The start proves all rules again, and has no limit of its own. See
    // `only_one_orchestrator_takes_over`.
    while !test.log().contains("\"began\"") {
        assert_eq!(runner.try_wait().unwrap(), None);
        thread::sleep(Duration::from_millis(20));
    }
    let is_waiting = || {
        let mut lines = test.lines().into_iter();
        let is_it = |line: Line| match line.event {
            Event::Called { call, .. } => json!(call).to_string().contains("wait_for_news"),
            _ => false,
        };
        lines.any(is_it) && test.seen(SUMS, 0, "id").is_some()
    };
    wait_until(is_waiting);
    interrupt(&runner);
    assert_eq!(status_of_stopped(&mut runner).code(), Some(7));
    assert!(how_ended(&test.lines()).is_err());
    // The news of the end come to the next process of the same orchestrator.
    let goes_on = [WAIT_FOR_ALL, &*end_run()].concat();
    test.step(ORCHESTRATOR, 1, &goes_on);
    test.step(SUMS, 1, &finished("done"));
    test.step("round1-group3-agent1", 0, &write_report());
    assert_eq!(work(&test, &OPTIONS), Ok(Ok(())));
    let last = test.seen(ORCHESTRATOR, 1, "wait_for_news").unwrap();
    assert!(last.contains("`sums` has ended"), "{last}");
    assert_eq!(reports(&test), ["the report"]);
}

/// The process of each role ends once without a word. Another agent takes over, and
/// the new orchestrator hears what the old one may have missed.
#[test]
fn each_role_can_crash() {
    let test = test("optimizing_crashes");
    let second = |agent: &str| agent.replace("agent1", "agent2");
    let orchestrator = [
        &*print(&[begun("session")]),
        &start_agent("sums", &["(add _ _)"]),
        // Its process stops while its call waits.
        "call wait_for_news '{}' &\nsleep 1\ntouch \"$steps/waits\"\nexit 1\n",
    ];
    test.step(ORCHESTRATOR, 0, &orchestrator.concat());
    let goes_on = [WAIT_FOR_ALL, &*end_run()].concat();
    test.step(&second(ORCHESTRATOR), 0, &goes_on);
    let crash = [&*print(&[begun("session")]), "wait_for waits\nexit 1\n"].concat();
    test.step(SUMS, 0, &crash);
    test.step(&second(SUMS), 0, &finished("done"));
    let report = "round1-group3-agent1";
    test.step(
        report,
        0,
        &[&*print(&[begun("session")]), "exit 1\n"].concat(),
    );
    test.step(&second(report), 0, &write_report());
    assert_eq!(work(&test, &OPTIONS), Ok(Ok(())));
    let news = test.seen(&second(ORCHESTRATOR), 0, "wait_for_news");
    let news = news.unwrap();
    assert!(news.contains("`sums` has ended"), "{news}");
    assert_eq!(test.agents().len(), 6);
    assert_eq!(test.ends(), [DONE; 3]);
    assert_eq!(reports(&test), ["the report"]);
}

/// Each name has the round in which its agent began, also those of the second orchestrator
/// and of the report.
#[test]
fn names_have_the_real_round() {
    let test = test("optimizing_names");
    let first = [
        &*print(&[begun("session")]),
        &start_agent("sums", &["(add _ _)"]),
        WAIT_FOR_ALL,
        "call end_round '{}'\n",
        &start_agent("shifts", &["(shl _ _)"]),
        "exit 1\n",
    ];
    test.step(ORCHESTRATOR, 0, &first.concat());
    let second = "round2-group1-agent2";
    test.step(second, 0, &[WAIT_FOR_ALL, &*end_run()].concat());
    let report = "round2-group4-agent1";
    test.step(report, 0, &write_report());
    let options = Optimizing {
        rounds: 2,
        ..OPTIONS
    };
    assert_eq!(work(&test, &options), Ok(Ok(())));
    let mut agents = test.agents();
    agents.sort();
    let expected = [ORCHESTRATOR, SUMS, second, "round2-group3-agent1", report];
    assert_eq!(agents, expected);
    assert_eq!(reports(&test), ["the report"]);
}

/// The end of the second orchestrator is the last one, for both reasons in each order and
/// whatever the setting for attempts is. An agent that works finishes, and no other starts.
#[test]
fn only_one_orchestrator_takes_over() {
    let crash = [&*print(&[begun("session")]), "exit 1\n"].concat();
    let too_long = long(900);
    for (name, attempts, first, second) in [
        ("optimizing_crash_crash", 2, &crash, &crash),
        ("optimizing_crash_long", 2, &crash, &too_long),
        ("optimizing_long_crash", 2, &too_long, &crash),
        ("optimizing_long_long", 2, &too_long, &too_long),
        ("optimizing_one_attempt", 1, &crash, &crash),
        ("optimizing_three_attempts", 3, &crash, &crash),
    ] {
        let mut test = test(name);
        test.settings.attempts = attempts;
        test.settings.agents = 1;
        test.settings.conversation = Some(Conversation {
            note_at: 800,
            end_at: 900,
        });
        let starts = [
            &*start_agent("sums", &["(add _ _)"]),
            &start_agent("shifts", &["(shl _ _)"]),
            "wait_for sums\n",
            first,
        ];
        test.step(ORCHESTRATOR, 0, &starts.concat());
        test.step("round1-group1-agent2", 0, second);
        let works = "touch \"$steps/sums\"\nwait_for ended\n";
        test.step(SUMS, 0, &[works, &*finished("done")].concat());
        test.step("round1-group4-agent1", 0, &write_report());
        let works_no_more = "the orchestrator works no more".to_string();
        // The start proves all rules again. That can take longer than the limit of
        // `wait_until` if other tests prove too, so it ends before the waiting begins.
        let started = open(&test, base::options());
        let interrupts = Interrupts::listen().unwrap();
        thread::scope(|scope| {
            // The first agent works until the second area is dropped.
            scope.spawn(|| {
                wait_until(|| test.ends().contains(&works_no_more));
                fs::write(test.steps().join("ended"), "").unwrap();
            });
            let ended = optimize(&started, &test.settings, &OPTIONS, &interrupts);
            assert_eq!(ended, Ok(Ok(())), "{name}");
        });
        let agents = [
            ORCHESTRATOR,
            SUMS,
            "round1-group1-agent2",
            "round1-group4-agent1",
        ];
        assert_eq!(test.agents(), agents, "{name}");
        let ends = [
            "no other agent may take over",
            "the orchestrator works no more",
            DONE,
            DONE,
        ];
        assert_eq!(test.ends(), ends, "{name}");
        assert_eq!(reports(&test), ["the report"], "{name}");
    }
}

/// A conversation that got too long is the one reason for a new orchestrator, also if its
/// session is lost or its process crashes instead of writing the note, and wherever the runner
/// is killed.
#[test]
fn a_long_conversation_counts_without_its_note() {
    let crash = "exit 1\n";
    let lost = ["echo 'No conversation found' >&2\n", crash].concat();
    for (name, instead_of_note) in [("lost", &*lost), ("crashed", crash)] {
        let mut test = test(&format!("optimizing_note_{name}"));
        test.settings.conversation = Some(Conversation {
            note_at: 800,
            end_at: 900,
        });
        fs::write(test.steps().join("ask"), optimization::ask_for_note()).unwrap();
        let script = format!(
            "case $agent in\n*-group1-agent1)\n\
             if grep -qF \"$(head -n 1 \"$steps/ask\")\" \"$seen/arguments\"; then\n{instead_of_note}fi\n\
             {}\n;;\n*-group1-*)\n{}\n;;\n*)\n{}\n;;\nesac\n",
            long(850),
            [&*print(&[begun("session")]), crash].concat(),
            write_report(),
        );
        test.default_step(&script);
        let check = |what: &str| {
            assert_eq!(work(&test, &OPTIONS), Ok(Ok(())), "{what}");
            let agents = [ORCHESTRATOR, "round1-group1-agent2", "round1-group2-agent1"];
            assert_eq!(test.agents(), agents, "{what}");
            assert_eq!(
                test.ends(),
                ["no other agent may take over", DONE],
                "{what}"
            );
            let count = |is_it: fn(&RunnerEvent) -> bool| {
                test.events().iter().filter(|event| is_it(event)).count()
            };
            assert_eq!(count(|e| matches!(e, RunnerEvent::TooLong { .. })), 1);
            let sessions = usize::from(name == "lost");
            assert_eq!(count(|e| matches!(e, RunnerEvent::Lost { .. })), sessions);
            assert_eq!(test.failures().len(), 2 - sessions, "{what}");
        };
        check(name);
        let log = test.log();
        let lines: Vec<_> = log.split_inclusive('\n').collect();
        for (index, line) in test.lines().iter().enumerate() {
            if !matches!(
                line.event,
                Event::Runner(
                    RunnerEvent::TooLong { .. }
                        | RunnerEvent::Lost { .. }
                        | RunnerEvent::Failed { .. }
                )
            ) {
                continue;
            }
            for kept in [index, index + 1] {
                fs::write(
                    test.folder.join(RUN).join("log.jsonl"),
                    lines[..kept].concat(),
                )
                .unwrap();
                check(&format!("{name}, {kept} lines, at {line:?}"));
            }
        }
    }
}

/// It hears once that the run goes on. The second time, its place ends as it is.
#[test]
fn an_orchestrator_does_not_stop_by_accident() {
    for (name, second, note) in [
        ("optimizing_reminded", end_run(), Some("the last note")),
        ("optimizing_stops_twice", finished("done"), None),
    ] {
        let test = test(name);
        test.step(ORCHESTRATOR, 0, &finished("done"));
        test.step(ORCHESTRATOR, 1, &second);
        test.step("round1-group2-agent1", 0, &write_report());
        assert_eq!(work(&test, &OPTIONS), Ok(Ok(())));
        let told = test.arguments(ORCHESTRATOR, 1).join("\n");
        assert!(told.contains("The run has not ended yet"), "{told}");
        let is_it = |event: &RunnerEvent| matches!(event, RunnerEvent::Reminded { .. });
        let count = test.events().iter().filter(|event| is_it(event)).count();
        assert_eq!(count, 1);
        if note.is_some() {
            // As if the runner had been killed after this line.
            let lines = test.lines();
            let at = |line: &Line| matches!(&line.event, Event::Runner(event) if is_it(event));
            let cut = lines.iter().position(at).unwrap();
            let log = test.log();
            let kept: String = log.split_inclusive('\n').take(cut + 1).collect();
            fs::write(test.folder.join(RUN).join("log.jsonl"), kept).unwrap();
            test.step(ORCHESTRATOR, 2, &second);
            test.step("round1-group2-agent1", 1, &write_report());
            assert_eq!(work(&test, &OPTIONS), Ok(Ok(())));
            let told = test.arguments(ORCHESTRATOR, 2).join("\n");
            assert!(told.contains("The run has not ended yet"), "{told}");
        }
        assert_eq!(test.ends(), [DONE; 2]);
        assert_eq!(
            open(&test, base::options()).last_note().unwrap().as_deref(),
            note
        );
        assert_eq!(reports(&test), ["the report"]);
    }
}

#[test]
fn it_continues_only_with_the_same_numbers() {
    let test = test("optimizing_numbers");
    test.step(ORCHESTRATOR, 0, &end_run());
    test.step("round1-group2-agent1", 0, &write_report());
    assert_eq!(work(&test, &OPTIONS), Ok(Ok(())));
    let lines = test.lines().len();
    for (options, expected) in [
        (
            Optimizing {
                rounds: 2,
                ..OPTIONS
            },
            "rounds 1",
        ),
        (
            Optimizing {
                agents_in_a_round: 2,
                ..OPTIONS
            },
            "agents_in_a_round 3",
        ),
        (
            Optimizing {
                orchestrator_limit: 20_000.0,
                ..OPTIONS
            },
            "orchestrator_limit 10000.0",
        ),
    ] {
        let error = work(&test, &options).unwrap_err();
        assert!(error.contains(expected), "{error}");
    }
    let began =
        |line: &harness::log::Line| matches!(&line.event, Event::Runner(RunnerEvent::Began { .. }));
    assert!(!test.lines()[lines..].iter().any(began));
}

/// Stops all tests if this takes too long. A call that never returns keeps the runner waiting
/// for ever, so nothing else could end the test.
fn within<T>(limit: Duration, what: &str, work: impl FnOnce() -> T) -> T {
    let (done, is_done) = mpsc::channel::<()>();
    thread::scope(|scope| {
        scope.spawn(move || {
            if is_done.recv_timeout(limit) == Err(mpsc::RecvTimeoutError::Timeout) {
                eprintln!("no end after {limit:?}: {what}");
                process::abort();
            }
        });
        let result = work();
        drop(done);
        result
    })
}

/// Whether an answer to an orchestrator has this text, and the same process then made another
/// call. Only then, the orchestrator has read it.
fn has_read(test: &Test, text: &str) -> bool {
    let mut callers = BTreeMap::new();
    let mut unread = BTreeSet::new();
    for line in test.lines() {
        match line.event {
            Event::Called { agent, .. } => {
                if unread.contains(&agent) {
                    return true;
                }
                callers.insert(line.number, agent);
            }
            Event::Answered { call, answer, .. } => {
                let caller = &callers[&call];
                if caller.contains("-group1-") && json!(answer).to_string().contains(text) {
                    unread.insert(caller.clone());
                }
            }
            Event::Optimization(OptimizationEvent::ProcessStopped { agent, .. }) => {
                unread.remove(&agent);
            }
            Event::Runner(RunnerEvent::Began { .. }) => unread.clear(),
            _ => {}
        }
    }
    false
}

/// As if the runner had been killed after each of these lines of the log: checks that the run
/// goes on from there. Every check gets what it is about.
fn check_after(test: &Test, is_cut: impl Fn(&Event) -> bool, check: impl Fn(&str)) {
    let log = test.log();
    let lines: Vec<_> = log.split_inclusive('\n').collect();
    let path = test.folder.join(RUN).join("log.jsonl");
    for (index, line) in test.lines().into_iter().enumerate() {
        if is_cut(&line.event) {
            fs::write(&path, lines[..=index].concat()).unwrap();
            check(&format!("{index}: {line:?}"));
        }
    }
}

/// Answers all questions, until nobody works.
const ANSWER_ALL: &str = r#"
while :; do
    call wait_for_news '{}'
    for number in $(grep -o '"question":[0-9]*' "$seen/wait_for_news" | grep -o '[0-9]*$'); do
        call decide '{"question": '"$number"', "answer": "outside_of_area", "reason": "r"}'
    done
    ! grep -qF '"working":[]' "$seen/wait_for_news" || break
done
"#;

/// As if the runner had been killed after each call and answer, each line of the optimization,
/// and each line of the runner that says who works. The run has one round and measures nothing;
/// [`a_longer_run_continues_wherever_it_was_killed`] has the other kinds of lines. The first
/// orchestrator always crashes when it gets its first news, and the agent asks
/// something. The agents do the same again. Then everything is there once, each question has
/// an answer, no news is lost, and no call waits for ever.
#[test]
fn it_continues_wherever_it_was_killed() {
    let whole = test("optimizing_killed");
    let first = [
        &*print(&[begun("session")]),
        &start_agent("sums", &["(add _ _)", "(sub _ _)"]),
        "call wait_for_news '{}'\nexit 1\n",
    ];
    let asks = [
        ask_about_xor(),
        // Without it, there was no question at all.
        "call work_list '{}'\ngrep -q '\"submission\"' \"$seen/work_list\" || exit 97\n".into(),
        "while grep -q waits_for_orchestrator \"$seen/work_list\"; do\n    sleep 0.1\n    \
         call work_list '{}'\ndone\n"
            .into(),
        finished("done"),
    ];
    let script = format!(
        "case $agent in\n*-group1-agent1)\n{}\n;;\n*-group1-*)\n{}\n;;\n*-group3-*)\n{}\n;;\n\
         *)\n{}\n;;\nesac\n",
        first.concat(),
        [ANSWER_ALL, &*end_run()].concat(),
        write_report(),
        asks.concat(),
    );
    whole.default_step(&script);
    let check = |what: &str| {
        let end = within(3 * LONG, what, || work(&whole, &OPTIONS));
        assert_eq!(end, Ok(Ok(())), "{what}");
        assert_eq!(how_ended(&whole.lines()), Ok(Ended::Finished), "{what}");
        assert_eq!(places(&whole), ["sums"], "{what}");
        assert_eq!(reports(&whole), ["the report"], "{what}");
        let ends = whole.ends();
        assert_eq!(ends.len(), 3, "{what}");
        // The second one if the runner was killed after the work was done.
        let is_right = |end: &String| end == DONE || end.starts_with("the work is done: ");
        assert!(ends.iter().all(is_right), "{what}: {ends:?}");
        assert_eq!(whole.failures(), ["exit code 1"], "{what}");
        assert!(has_read(&whole, "`sums` has ended"), "{what}");
        let mut asking = BTreeSet::new();
        let mut count = [0; 2];
        for event in happened(&whole) {
            match event {
                OptimizationEvent::RunEnded { .. } => count[0] += 1,
                OptimizationEvent::Moved { submission, to, .. } => {
                    asking.remove(&submission);
                    if matches!(to, Progress::Asking { .. }) {
                        count[1] += 1;
                        asking.insert(submission);
                    }
                }
                _ => {}
            }
        }
        assert_eq!(count[0], 1, "{what}");
        assert!(count[1] > 0, "{what}");
        assert!(asking.is_empty(), "{what}: {asking:?}");
    };
    check("the whole run");
    let is_cut = |event: &Event| match event {
        Event::Optimization(_) | Event::Called { .. } | Event::Answered { .. } => true,
        Event::Runner(event) => matches!(
            event,
            RunnerEvent::Began { .. }
                | RunnerEvent::Round { .. }
                | RunnerEvent::Place { .. }
                | RunnerEvent::Agent { .. }
                | RunnerEvent::Session { .. }
                | RunnerEvent::Failed { .. }
                | RunnerEvent::GroupEnded { .. }
                | RunnerEvent::RoundClosed { .. }
        ),
        _ => false,
    };
    check_after(&whole, is_cut, check);
}

/// The kinds of lines that [`it_continues_wherever_it_was_killed`] does not have.
fn kind_of_longer(event: &Event) -> Option<&'static str> {
    Some(match event {
        Event::Optimization(event) => match event {
            OptimizationEvent::Measured { .. } => "measured",
            OptimizationEvent::Renewed { .. } => "renewed",
            OptimizationEvent::Shown { .. } => "shown",
            OptimizationEvent::NotAccepted { .. } => "not_accepted",
            OptimizationEvent::Asked { .. } => "asked",
            OptimizationEvent::AreasSet { .. } => "areas_set",
            OptimizationEvent::RoundEnded { .. } => "round_ended",
            _ => return None,
        },
        Event::Changed(_) => "changed",
        Event::Runner(event) => match event {
            RunnerEvent::TooLong { .. } => "too_long",
            RunnerEvent::Replaced { .. } => "replaced",
            RunnerEvent::Reminded { .. } => "reminded",
            RunnerEvent::Lost { .. } => "lost",
            _ => return None,
        },
        _ => return None,
    })
}

/// As if the runner had been killed after each line of [`kind_of_longer`]. There are two
/// rounds. The first orchestrator has a long conversation, the second one stops too early and
/// its session is lost, and the third one ends the run. An agent asks something and accepts two
/// changes. The second one is worse together with the first, so it is measured again, and
/// refused once.
#[test]
fn a_longer_run_continues_wherever_it_was_killed() {
    let mut whole = test("optimizing_killed_longer");
    whole.settings.conversation = Some(Conversation {
        note_at: 800,
        end_at: 900,
    });
    let (stand_in, measuring) = measured::measuring(model("toymin"), &whole.folder);
    let together = measured::program(measured::RUNS - 5, measured::OTHERS, 0);
    stand_in.write("with/double+add_sub", together);
    let harness = harness::Options {
        measuring: Some(measuring),
        ..base::options()
    };
    fs::write(whole.steps().join("ask"), optimization::ask_for_note()).unwrap();
    let sums = start_agent(
        "sums",
        &["(add _ _)", "(sub _ _)", "(shl _ _)", "(shl _ #_)"],
    );
    // Whatever is done already is refused, or is not there any more.
    let leads = [
        &*sums,
        ANSWER_ALL,
        "call overview '{}'\nif grep -qF '\"rounds_left\":1' \"$seen/overview\"; then\n\
         call end_round '{}'\nfi\n",
        &start_agent("more", &["(xor _ _)"]),
    ]
    .concat();
    let submit = |number: usize, rules: &str| {
        let change = json!({ "rules": rules, "replaces": [], "note": "idea" });
        format!(
            "grep -qF '\"submission\":{number}' \"$seen/work_list\" || \
             call submit_change '{change}'\n"
        )
    };
    let accept = |number: usize| {
        format!(
            "until grep -qE '\"is_accepted\":true|already' \"$seen/accept\" 2>/dev/null; do\n    \
             call accept '{{\"submission\": {number}}}'\n    sleep 0.05\ndone\n\
             rm \"$seen/accept\"\n"
        )
    };
    let note = json!({ "name": "idea", "text": "a note" });
    let asks = json!({ "about": "area_too_large", "text": "why" });
    let improves = [
        &*format!("call write_notes '{note}'\ncall ask_orchestrator '{asks}'\n"),
        "call work_list '{}'\n",
        &submit(1, "select double\n  (shl $a 1)\n  ADD rd=$dst ra=$a rb=$a"),
        &submit(
            2,
            "select add_sub\n  (add (sub $a $b) $b)\n  MOV rd=$dst ra=$a",
        ),
        // It has to see both results first.
        "while :; do\n    call work_list '{}'\n    \
         [ \"$(grep -oE '\"state\":\"(measured|accepted)\"' \"$seen/work_list\" | wc -l)\" -lt 2 ] \
         || break\n    sleep 0.05\ndone\n",
        &accept(1),
        &accept(2),
        &finished("done"),
    ]
    .concat();
    let script = format!(
        "case $agent in\n\
         *-group1-agent1)\n\
         if grep -qF \"$(head -n 1 \"$steps/ask\")\" \"$seen/arguments\"; then\n{}exit\nfi\n\
         {sums}call wait_for_news '{{}}'\n{}\n;;\n\
         *-group1-agent2)\n\
         if grep -qxF -e --resume \"$seen/arguments\"; then\n\
         echo 'No conversation found' >&2\nexit 1\nfi\n{leads}{}\n;;\n\
         *-group1-*)\n{leads}{ANSWER_ALL}{}\n;;\n\
         *-group2-*)\n{improves}\n;;\n\
         *-group3-*)\n{}\n;;\n\
         *)\n{}\n;;\nesac\n",
        finished("the note"),
        long(850),
        finished("stops"),
        end_run(),
        finished("done"),
        write_report(),
    );
    whole.default_step(&script);
    let options = Optimizing {
        rounds: 2,
        ..OPTIONS
    };
    let check = |what: &str| {
        let end = within(3 * LONG, what, || {
            work_with(&whole, &options, harness.clone())
        });
        assert_eq!(end, Ok(Ok(())), "{what}");
        assert_eq!(places(&whole), ["sums", "more"], "{what}");
        assert_eq!(reports(&whole), ["the report"], "{what}");
        assert_eq!(whole.ends().len(), 4, "{what}");
        assert_eq!(whole.failures(), [""; 0], "{what}");
        for area in ["sums", "more"] {
            let news = format!("`{area}` has ended");
            assert!(has_read(&whole, &news), "{what}: {area}");
        }
        let mut count = BTreeMap::new();
        for line in whole.lines() {
            if let Some(kind) = kind_of_longer(&line.event) {
                *count.entry(kind).or_insert(0) += 1;
            }
        }
        // Each change is accepted once, the round ends once, and one conversation was too long.
        for (kind, expected) in [
            ("changed", 2),
            ("round_ended", 1),
            ("too_long", 1),
            ("replaced", 1),
            ("lost", 1),
        ] {
            assert_eq!(count.get(kind), Some(&expected), "{what}: {kind}");
        }
        count
    };
    let count = check("the whole run");
    assert_eq!(count.len(), 12, "{count:?}");
    let is_cut = |event: &Event| kind_of_longer(event).is_some();
    check_after(&whole, is_cut, |what| {
        check(what);
    });
}

/// The orchestrator reads the refusal, ends its turn, and is reminded. Then it asks again.
#[test]
fn a_refusal_before_the_reminder_was_heard() {
    let test = test("refusal_reminder");
    let script = format!(
        "call end_run '{{\"note\": \"the last note\"}}'\n{}",
        finished("done")
    );
    test.step(ORCHESTRATOR, 0, &script);
    test.step(ORCHESTRATOR, 1, &script);
    test.step("round1-group2-agent1", 0, &write_report());
    assert_eq!(work(&test, &OPTIONS), Ok(Ok(())));
    let is_refusal = |line: &Line| {
        matches!(
            line.event,
            Event::Optimization(OptimizationEvent::EndRefused { .. })
        )
    };
    assert_eq!(
        test.lines().iter().filter(|line| is_refusal(line)).count(),
        1
    );
    let note = open(&test, base::options()).last_note().unwrap();
    assert_eq!(note.as_deref(), Some("the last note"));
    assert_eq!(test.failures(), [""; 0]);
}
