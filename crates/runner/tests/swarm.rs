//! Runs with a program that pretends to be Claude Code: `claude.sh`. No test here needs an
//! LLM. The program prints what Claude Code would print, and the tests look at the log of
//! the run afterwards.
use std::{
    env, fs, mem,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use harness::log::{Event, Line, Reason, RunnerEvent, Tokens, now};
use rules::work_list::WorkList;
use runner::{
    Conversation, Effort, Job, Open, Outcome, Settings, process::CacheTime, tokens::Weights,
};
use serde_json::{Value, json};

#[path = "../../harness/tests/common/base.rs"]
mod base;
#[path = "swarm/breakdown.rs"]
mod breakdown;
/// Only a part of it is needed here.
#[path = "../../server/tests/common/mod.rs"]
#[allow(dead_code)]
mod client;
#[path = "../../harness/tests/common/mod.rs"]
mod common;
#[path = "../../../tests/hand_written.rs"]
mod hand_written;
#[path = "../../harness/tests/common/measured.rs"]
mod measured;
#[path = "swarm/optimizing.rs"]
mod optimizing;
#[path = "swarm/places.rs"]
mod places;
#[path = "../../harness/tests/common/saved.rs"]
mod saved;
#[path = "swarm/scripted.rs"]
mod scripted;
#[path = "swarm/search.rs"]
mod search_first;
use common::{LIMIT, folder, model, path, versions};
use scripted::*;

const RUN: &str = "run";
const FIRST: &str = "round1-group1-agent1";

fn settings() -> Settings {
    Settings {
        program: CLIENT.into(),
        version: VERSION.into(),
        model: MODEL.into(),
        effort: Effort::Xhigh,
        weights: Weights {
            input: 1.0,
            output: 5.0,
            cache_read: 0.1,
            cache_write_5_minutes: 1.25,
            cache_write_1_hour: 2.0,
        },
        cache: CacheTime::FiveMinutes,
        budget: 1e9,
        entry_limit: 1e6,
        dollars_for_a_million: 0.1,
        agents: 1,
        conversation: None,
        retry_after: Duration::from_millis(300),
        give_up_after: LONG,
        stuck_after: LONG,
        attempts: 2,
        stop_time: LONG,
        commit: None,
        only_required: false,
        // Tests of the search switch it on.
        search: false,
        open: Open { group_size: 10 },
    }
}

/// The folders of a test, and what the agents do in it.
struct Test {
    folder: PathBuf,
    harness: harness::Settings,
    settings: Settings,
    /// If there is none, the runner chooses.
    entries: Vec<String>,
}

impl Test {
    /// A run of toymin, with so many required entries.
    fn new(name: &str, entries: usize) -> Self {
        let test = Self::at(name, entries);
        folder(name);
        prepare(&test.steps());
        test.default_step(&finished("done"));
        test
    }

    /// The same without deleting anything.
    fn at(name: &str, entries: usize) -> Self {
        let list = work_list();
        // All from one group, so that the size of a group decides how many there are.
        let of_one_group = list.entries.iter().filter(|entry| {
            entry.is_required && harness::Group::of(entry) == harness::Group::Arithmetic
        });
        let names: Vec<_> = of_one_group.map(|entry| entry.name.clone()).collect();
        Self {
            folder: path(name),
            harness: harness::Settings::new(LIMIT),
            settings: settings(),
            entries: names[..entries].to_vec(),
        }
    }

    fn steps(&self) -> PathBuf {
        self.folder.join("steps")
    }

    /// The program finds this script beside itself. It is a link, because nobody can start a
    /// copy while a process that another test starts still has it open for writing.
    fn script_usage(&mut self, script: &str) {
        let program = self.folder.join("claude.sh");
        if !program.exists() {
            std::os::unix::fs::symlink(settings().program, &program).unwrap();
        }
        fs::write(self.folder.join("usage.sh"), script).unwrap();
        self.settings.program = program;
    }

    /// What the process with this number of this agent does.
    fn step(&self, agent: &str, process: usize, script: &str) {
        fs::write(self.steps().join(format!("{agent}.{process}.sh")), script).unwrap();
    }

    fn default_step(&self, script: &str) {
        fs::write(self.steps().join("default.sh"), script).unwrap();
    }

    /// Something that the program wrote about a process.
    fn seen(&self, agent: &str, process: usize, what: &str) -> Option<String> {
        let path = self.steps().join(format!("{agent}.{process}")).join(what);
        fs::read_to_string(path).ok()
    }

    fn arguments(&self, agent: &str, process: usize) -> Vec<String> {
        let arguments = self.seen(agent, process, "arguments");
        let arguments = arguments.unwrap_or_else(|| panic!("no process {process} of {agent}"));
        arguments.lines().map(str::to_owned).collect()
    }

    fn job(&self, act: impl FnOnce(&Job) -> Result<Outcome, String>) -> Result<Outcome, String> {
        act(&Job {
            model: model("toymin"),
            logs: &self.folder,
            name: RUN,
            rules: &self.folder.join("rules"),
            versions: versions(model("toymin")),
            harness: self.harness.clone(),
            settings: self.settings.clone(),
            entries: (!self.entries.is_empty()).then(|| self.entries.clone()),
            compiler: None,
        })
    }

    fn start(&self) -> Result<Outcome, String> {
        self.job(|job| job.start())
    }

    fn resume(&self) -> Result<Outcome, String> {
        self.resume_with_budget(None)
    }

    fn resume_with_budget(&self, raise_to: Option<f64>) -> Result<Outcome, String> {
        self.job(|job| job.resume_with_budget(raise_to))
    }

    fn log(&self) -> String {
        fs::read_to_string(self.folder.join(RUN).join("log.jsonl")).unwrap_or_default()
    }

    /// As if the program had been killed before the first round.
    fn cut_before_first_round(&self) {
        let log = self.log();
        let lines = log.split_inclusive('\n');
        let before = lines.take_while(|line| !line.contains(r#""round":{"#));
        let path = self.folder.join(RUN).join("log.jsonl");
        fs::write(path, before.collect::<String>()).unwrap();
    }

    /// Without a last line that is not complete yet.
    fn lines(&self) -> Vec<Line> {
        let log = self.log();
        let lines = log
            .split_inclusive('\n')
            .filter(|line| line.ends_with('\n'));
        let lines = lines.map(|line| serde_json::from_str(line).unwrap());
        lines.collect()
    }

    fn events(&self) -> Vec<RunnerEvent> {
        let events = self
            .lines()
            .into_iter()
            .filter_map(|line| match line.event {
                Event::Runner(event) => Some(event),
                _ => None,
            });
        events.collect()
    }

    /// Why agents of each group stopped.
    fn ends(&self) -> Vec<String> {
        self.pick(|event| match event {
            RunnerEvent::GroupEnded { reason, .. } => Some(reason),
            _ => None,
        })
    }

    fn failures(&self) -> Vec<String> {
        self.pick(|event| match event {
            RunnerEvent::Failed { reason, .. } => Some(reason),
            _ => None,
        })
    }

    fn agents(&self) -> Vec<String> {
        self.pick(|event| match event {
            RunnerEvent::Agent { agent, .. } => Some(agent),
            _ => None,
        })
    }

    /// The first event like this, by its place among all of them.
    fn place(&self, is_it: impl Fn(&RunnerEvent) -> bool) -> Option<usize> {
        self.events().iter().position(is_it)
    }

    fn pick<T>(&self, pick: impl FnMut(RunnerEvent) -> Option<T>) -> Vec<T> {
        self.events().into_iter().filter_map(pick).collect()
    }
}

/// The work list of toymin without rules.
fn work_list() -> WorkList {
    let no_rules = rules::RuleSet::parse(model("toymin"), "").unwrap();
    WorkList::new(model("toymin"), &no_rules).unwrap()
}

/// The last message after an error of the API.
fn refused(status: u16) -> Value {
    json!({
        "type": "result", "subtype": "success", "is_error": true,
        "api_error_status": status, "result": format!("error {status}"),
    })
}

/// The last message with this subtype, which is an error.
fn ended_as(subtype: &str, input: u64, output: u64) -> Value {
    let mut last = ended("", input, output);
    last["subtype"] = json!(subtype);
    last["is_error"] = json!(true);
    last["total_cost_usd"] = json!(12.3456);
    last
}

fn limited(resets_at: Option<u64>) -> Value {
    json!({"type": "rate_limit_event",
           "rate_limit_info": {"status": "rejected", "resetsAt": resets_at}})
}

/// A process that is refused until so many seconds after its start.
fn refused_for(seconds: u64) -> String {
    let limit = limited(Some(12345)).to_string();
    let limit = limit.replace("12345", "'$until'");
    format!(
        "until=$(($(date +%s) + {seconds}))\n{}echo '{limit}'\n{}",
        print(&[begun("session")]),
        print(&[refused(429)])
    )
}

fn seconds() -> u64 {
    now() / 1000
}

/// A process with one answer that waits for its tool, until it is interrupted.
fn working(input: u64, output: u64) -> String {
    let mut messages = vec![begun("session")];
    messages.extend(answer("a", input, output));
    let last = ended("interrupted", input, output);
    format!("last='{last}'\n{}hang\n", print(&messages))
}

#[test]
fn a_run_without_problems() {
    let mut test = Test::new("no_problems", 3);
    test.settings.open.group_size = 2;
    test.settings.agents = 2;
    let outcome = test.start().unwrap();
    assert!(!outcome.is_budget_used);
    // Nobody solved anything. So both groups got a second agent.
    assert!(!outcome.missing.is_empty());
    assert_eq!((outcome.second.entries, outcome.second.solved), (3, 0));
    assert_eq!(outcome.spent, 4.0 * 150.0);
    assert_eq!(outcome.second.spent, 2.0 * 150.0);
    assert_eq!(outcome.spent_with_one_hour, outcome.spent);
    let mut agents = test.agents();
    agents.sort();
    let expected = [
        "round1-group1",
        "round1-group2",
        "round2-group1",
        "round2-group2",
    ];
    assert_eq!(agents, expected.map(|group| format!("{group}-agent1")));
    assert_eq!(test.ends(), ["the agent has nothing more to do"; 4]);

    let arguments = test.arguments(FIRST, 0);
    assert!(!arguments.contains(&"--resume".into()));
    assert!(arguments.contains(&MODEL.into()));
    assert!(
        arguments
            .windows(2)
            .any(|pair| pair == ["--effort", "xhigh"])
    );
    assert_eq!(test.seen(FIRST, 0, "mode").unwrap(), "600\n");
    // Its folder is empty.
    assert_eq!(test.seen(FIRST, 0, "files").unwrap(), "");
    assert!(!test.folder.join(RUN).join("agents").exists());
    let log = test.log();
    assert!(log.contains("text of a") && !log.contains("from a tool"));
    assert!(!log.contains("stream_event") && !log.contains("Bearer"));
    assert!(test.folder.join("rules/toymin/run/INCOMPLETE.txt").exists());
    // Nothing starts again after the end.
    let again = test.resume().unwrap();
    assert_eq!(again, outcome);
    assert_eq!(test.agents().len(), 4);
    let snapshots = test.pick(|event| match event {
        RunnerEvent::Began {
            settings: Some(settings),
            ..
        } => Some(settings),
        _ => None,
    });
    assert_eq!(snapshots.len(), 2);
    assert_eq!(snapshots[0], snapshots[1]);
    let options = &snapshots[0].options;
    assert_eq!(options["effort"], "xhigh");
    assert_eq!(options["weights"]["output"], 5.0);
    assert_eq!(
        options["harness"]["submission_rules"],
        test.harness.submission_rules
    );
    assert_eq!(options["agents"], 2);
    assert_eq!(options["group_size"], 2);
    assert_eq!(options["attempts"], 2);
}

#[test]
fn the_budget_stops_everybody() {
    let mut test = Test::new("budget", 2);
    test.settings.open.group_size = 1;
    test.settings.agents = 2;
    test.settings.budget = 1000.0;
    // Only the output of the second agent is too much, which only the partial message says.
    let first = working(100, 10).replace("hang\n", "touch \"$steps/said\"\nhang\n");
    test.step(FIRST, 0, &first);
    let second = ["wait_for said\n", &*working(100, 200)].concat();
    test.step("round1-group2-agent1", 0, &second);
    let start = Instant::now();
    let outcome = test.start().unwrap();
    assert!(start.elapsed() < LONG);
    assert!(outcome.is_budget_used);
    assert_eq!(outcome.spent, 150.0 + 1100.0);
    assert!(!outcome.missing.is_empty());
    assert_eq!(test.agents().len(), 2);
    // They could still say how much they used.
    let compared = test.pick(|event| match event {
        RunnerEvent::Compared { is_possible, .. } => Some(is_possible),
        _ => None,
    });
    assert_eq!(compared, [true, true]);
}

/// A process that is stopped after an answer with so much input, and then prints the lines. It
/// prints them at once, so they are all there when the runner reads the first one.
fn says_at_its_stop(input: u64, lines: &[Value]) -> String {
    let mut before = vec![begun("session")];
    before.extend(answer("a", input, 0));
    before.push(result("a"));
    let lines: Vec<_> = lines.iter().map(Value::to_string).collect();
    format!("last='{}'\n{}hang\n", lines.join("\n"), print(&before))
}

/// What the log has about the tokens of the first process of the first agent: its input, its
/// output, and why it may be more.
fn first_count(test: &Test) -> (u64, u64, Vec<String>) {
    let (mut tokens, mut uncertain) = (Tokens::default(), vec![]);
    for event in test.events() {
        match event {
            RunnerEvent::Tokens { agent, count } if agent == FIRST => tokens = count.total,
            RunnerEvent::CountUncertain { agent, why } if agent == FIRST => uncertain = why,
            RunnerEvent::Silence { agent, .. } if agent == FIRST => break,
            _ => {}
        }
    }
    (tokens.input, tokens.output, uncertain)
}

/// An agent can begin another answer although it must stop. Then it is killed, and what it has
/// printed until then counts once, whatever stopped it.
#[test]
fn all_that_a_stopped_process_has_printed_counts() {
    let next = answer("b", 100, 10);
    let with_end = [&*next, &[ended("interrupted", 1100, 10)]].concat();
    type Change = fn(&mut Settings);
    let ways: [(&str, Change); 4] = [
        ("budget", |settings| settings.budget = 1000.0),
        ("limit", |settings| settings.entry_limit = 1000.0),
        ("long", |settings| {
            settings.conversation = Some(Conversation {
                note_at: 900,
                end_at: 90_000,
            });
        }),
        ("stuck", |settings| {
            settings.stuck_after = Duration::from_secs(2);
        }),
    ];
    for (name, change) in ways {
        for (end, lines) in [("without_end", &next), ("with_end", &with_end)] {
            let name = format!("last_lines_{name}_{end}");
            let mut test = Test::new(&name, 1);
            change(&mut test.settings);
            test.step(FIRST, 0, &says_at_its_stop(1000, lines));
            let outcome = test.start().unwrap();
            assert_eq!(first_count(&test), (1100, 10, vec![]), "{name}");
            if outcome.is_budget_used {
                assert_eq!(outcome.spent, 1150.0, "{name}");
                // The session goes on with one more answer, and with the second round.
                let outcome = test.resume_with_budget(Some(1e6)).unwrap();
                assert_eq!(outcome.spent, 1150.0 + 2.0 * 150.0, "{name}");
            }
        }
    }
    let test = Test::new("last_lines_interrupt", 1);
    test.step(FIRST, 0, &says_at_its_stop(1000, &next));
    let mut runner = in_another_process("last_lines_interrupt").spawn().unwrap();
    wait_until(|| first_count(&test).0 == 1000);
    interrupt(&runner);
    assert!(!status_of_stopped(&mut runner).success());
    assert_eq!(first_count(&test), (1100, 10, vec![]));
}

/// The log says so if the count may be too low, and an error in the last lines is one as always.
#[test]
fn the_last_lines_of_a_stopped_process_can_be_wrong() {
    let next = answer("b", 100, 10);
    let broke_off = "an answer broke off before its exact output arrived";
    let mut test = Test::new("last_lines_cut", 1);
    test.settings.budget = 1000.0;
    let script = says_at_its_stop(1000, &next[..2]);
    // SIGKILL can come in the middle of a line.
    test.step(FIRST, 0, &script.replace("'\ncat", "\n{\"type\": '\ncat"));
    assert!(test.start().unwrap().is_budget_used);
    let (input, output, why) = first_count(&test);
    assert_eq!((input, output, why.len()), (1100, 1, 2), "{why:?}");
    assert!(why[0].contains("something unexpected"), "{why:?}");
    assert_eq!(why[1], broke_off);

    let mut test = Test::new("last_lines_uncounted", 1);
    test.settings.budget = 1000.0;
    let mut lines = next.clone();
    lines[3]["event"]["usage"]["new_tokens"] = json!(5);
    test.step(FIRST, 0, &says_at_its_stop(1000, &lines));
    let error = test.start().unwrap_err();
    assert!(error.contains("nobody can count the tokens"), "{error}");
    let (_, _, why) = first_count(&test);
    assert!(why[0].contains("new_tokens"), "{why:?}");
    assert_eq!(why[1], broke_off);
}

/// The end of a line can be missing until the process is killed. Then the line arrives after
/// everything else, and counts too.
#[test]
fn a_line_that_ends_with_its_process_counts() {
    let unfinished = |line: &Value| format!("printf '%s' '{line}'\nsleep 1000\n");
    // It must stop, does not listen, and its time runs out.
    let mut test = Test::new("unfinished_line", 1);
    test.settings.budget = 1000.0;
    test.settings.stop_time = Duration::from_secs(1);
    let messages = answer("a", 1000, 10);
    let mut before = vec![begun("session")];
    before.extend_from_slice(&messages[..3]);
    let script = ["trap '' INT\n", &print(&before), &unfinished(&messages[3])].concat();
    test.step(FIRST, 0, &script);
    assert!(test.start().unwrap().is_budget_used);
    assert_eq!(first_count(&test), (1000, 10, vec![]));

    // It has said its last message and does not end. Nothing had stopped it before.
    let mut test = Test::new("unfinished_line_wrong", 1);
    test.settings.stop_time = Duration::from_secs(1);
    let mut wrong = answer("b", 100, 10)[3].clone();
    wrong["event"]["usage"]["new_tokens"] = json!(5);
    test.step(FIRST, 0, &[finished("done"), unfinished(&wrong)].concat());
    let error = test.start().unwrap_err();
    assert!(error.contains("nobody can count the tokens"), "{error}");
}

/// A process can print lines that nobody can read without an end. The log names only a few.
#[test]
fn the_log_names_only_a_few_unreadable_lines() {
    let mut test = Test::new("unreadable_lines", 1);
    test.settings.attempts = 1;
    let lines = "at somewhere (file.js:1:1)\n".repeat(25);
    let script = format!(
        "{}cat <<END\n{lines}END\nhang\n",
        print(&[begun("session")])
    );
    test.step(FIRST, 0, &script);
    test.start().unwrap();
    let (_, _, why) = first_count(&test);
    assert_eq!(why.len(), 11, "{why:?}");
    assert_eq!(why[10], "15 more messages like these");
}

/// Claude Code only reaches its limit in dollars if our own count is wrong. Then nothing
/// else would stop the run.
#[test]
fn the_dollar_limit_of_claude_code_stops_everybody() {
    let mut test = Test::new("dollar_limit", 3);
    test.settings.open.group_size = 1;
    test.settings.agents = 2;
    test.settings.budget = 1000.0;
    test.settings.dollars_for_a_million = 10_000.0;
    let mut messages = vec![begun("session")];
    messages.extend(answer("a", 100, 10));
    messages.extend([result("a"), ended_as("error_max_budget_usd", 100, 10)]);
    let both = [FIRST, "round1-group2-agent1"];
    let wait = format!("wait_for {}.0 {}.0\n", both[0], both[1]);
    test.default_step(&[wait, print(&messages)].concat());
    let error = test.start().unwrap_err();
    for part in [
        "our count and Claude Code's differ",
        "the limit of 10.0000 dollars",
        "reports 12.3456 dollars",
        // How much the second agent has used until then differs.
        "of 1000 weighted tokens",
    ] {
        assert!(error.contains(part), "{part}: {error}");
    }
    let started = |test: &Test| {
        let mut agents = test.agents();
        agents.sort();
        agents
    };
    // The third group never started, and nobody got another agent.
    assert_eq!(started(&test), both);
    assert!(both.iter().all(|agent| test.seen(agent, 1, "id").is_none()));
    let stops = test.pick(|event| match event {
        RunnerEvent::Stopped { reason } => Some(reason),
        _ => None,
    });
    assert_eq!(stops, [error]);
    assert!(!test.folder.join("rules").exists());
    // Like after other errors for everybody, the same agents can go on.
    test.default_step(&finished("done"));
    test.resume().unwrap();
    assert!(test.failures().is_empty());
}

#[test]
fn the_dollar_limit_counts_after_another_stop_but_not_after_our_budget() {
    // The limit of the entries stops only one group, but a wrong count concerns everybody.
    let mut test = Test::new("dollar_limit_late", 1);
    test.settings.entry_limit = 100.0;
    test.settings.dollars_for_a_million = 10_000.0;
    let last = ended("interrupted", 100, 10).to_string();
    let limit = ended_as("error_max_budget_usd", 100, 10).to_string();
    let script = working(100, 10).replace(&last, &limit);
    assert!(script.contains("error_max_budget_usd"));
    test.step(FIRST, 0, &script);
    let error = test.start().unwrap_err();
    assert!(error.contains("only 1.5000 dollars"), "{error}");
    assert!(error.contains("150 of 1000000000 weighted"), "{error}");
    assert_eq!(test.agents(), [FIRST]);

    // Here both counts agree.
    let mut test = Test::new("dollar_limit_agrees", 1);
    test.settings.budget = 150.0;
    test.step(FIRST, 0, &script);
    assert!(test.start().unwrap().is_budget_used);
    assert_eq!(test.agents(), [FIRST]);
}

/// Otherwise, a new kind of error could start agents without an end.
#[test]
fn an_unknown_end_counts_as_an_attempt() {
    let unknown = ended_as("error_new", 0, 0);
    let mut status = unknown.clone();
    status["api_error_status"] = json!(429);
    let limit = limited(Some(seconds() + 1));
    for (name, messages) in [
        ("plain", vec![unknown.clone()]),
        ("status", vec![status]),
        ("limited", vec![limit, unknown]),
    ] {
        let test = Test::new(&format!("unknown_end_{name}"), 1);
        test.step(FIRST, 0, &print(&[vec![begun("s")], messages].concat()));
        test.start().unwrap();
        assert_eq!(test.failures(), ["error_new"], "{name}");
        assert!(test.seen(FIRST, 1, "id").is_none(), "{name}");
        assert_eq!(test.agents()[1], "round1-group1-agent2", "{name}");
    }
}

/// The start of a process that has begun an answer.
fn begun_writing() -> String {
    print(&[begun("session"), answer("writing", 0, 0).swap_remove(0)])
}

/// A part of an answer, with so many estimated tokens.
fn part(output: usize) -> String {
    print(&[json!({"type": "stream_event", "event": {
        "type": "content_block_delta",
        "delta": {"type": "text_delta", "text": "abc".repeat(output)},
    }})])
}

fn writing(output: usize) -> String {
    [&*begun_writing(), &part(output), "hang\n"].concat()
}

/// The output of each count in the log.
fn outputs(test: &Test) -> Vec<u64> {
    test.pick(|event| match event {
        RunnerEvent::Tokens { count, .. } => Some(count.total.output),
        _ => None,
    })
}

#[test]
fn the_log_does_not_get_a_line_for_each_part() {
    const PARTS: usize = 5000;
    let test = Test::new("many_parts", 1);
    let part = part(1);
    let line = part.lines().nth(1).unwrap();
    let parts = part.replace(line, &[line; PARTS].join("\n"));
    test.step(FIRST, 0, &[&*begun_writing(), &parts, "exit 1\n"].concat());
    let start = Instant::now();
    let outcome = test.start().unwrap();
    let seconds = start.elapsed().as_secs() as usize;
    // The two other agents have 10 each.
    assert_eq!(outcome.tokens.output, PARTS as u64 + 20);
    let outputs = outputs(&test);
    assert!(outputs.contains(&(PARTS as u64)), "{outputs:?}");
    // One for each second, and a few exact ones for each of the three agents.
    assert!(outputs.len() <= seconds + 15, "{outputs:?}");
}

#[test]
fn an_estimate_reaches_the_log_while_nobody_says_anything() {
    let test = Test::new("quiet_estimate", 1);
    test.step(FIRST, 0, &writing(20));
    let mut runner = in_another_process("quiet_estimate").spawn().unwrap();
    wait_until(|| outputs(&test).last() == Some(&20));
    assert!(is_running(&test.seen(FIRST, 0, "id").unwrap()));
    runner.kill().unwrap();
    runner.wait().unwrap();
    // The killed process, the one that continues it, and the second round.
    assert_eq!(test.resume().unwrap().tokens.output, 20 + 10 + 10);
}

#[test]
fn an_answer_counts_toward_the_budget_while_it_is_being_written() {
    let mut test = Test::new("live_estimate", 1);
    test.settings.budget = 100.0;
    test.settings.stuck_after = Duration::from_secs(2);
    // The final result corrects the estimate from 20 tokens to 7. The stop still stands.
    let script = format!("last='{}'\n{}", ended("interrupted", 0, 7), writing(20));
    test.step(FIRST, 0, &script);
    let outcome = test.start().unwrap();
    assert!(outcome.is_budget_used);
    assert_eq!(test.agents(), [FIRST]);
    assert_eq!(outcome.tokens.output, 7);
    // The first message of the answer already counts one token.
    assert_eq!(outputs(&test), [1, 20, 7]);
}

/// Claude Code reports the tokens for a summary only at the end, which would be too late.
#[test]
fn a_summary_counts_toward_the_limits_at_once() {
    type Change = fn(&mut Settings);
    let ways: [(&str, Change); 2] = [
        ("budget", |settings| settings.budget = 1000.0),
        ("limit", |settings| settings.entry_limit = 1000.0),
    ];
    for (name, change) in ways {
        let mut test = Test::new(&format!("summary_{name}"), 1);
        change(&mut test.settings);
        let mut messages = vec![begun("session")];
        messages.extend(answer("a", 100, 10));
        messages.extend([result("a"), shortened(800, 10)]);
        // The answer costs 150 and the summary 850. Without the estimate, nothing stops it here.
        let last = ended("interrupted", 300, 20);
        let script = format!("last='{last}'\n{}hang\n", print(&messages));
        test.step(FIRST, 0, &script);
        let outcome = test.start().unwrap();
        let first = test.pick(|event| match event {
            RunnerEvent::Tokens { agent, count } if agent == FIRST => Some(count),
            _ => None,
        });
        let totals: Vec<_> = first
            .iter()
            .map(|c| (c.total.input, c.total.output))
            .collect();
        assert_eq!(
            totals[..4],
            [(100, 1), (100, 10), (900, 20), (300, 20)],
            "{name}"
        );
        let estimated: Vec<_> = first.iter().map(|count| count.estimated.input).collect();
        assert_eq!(estimated[..4], [0, 0, 800, 0], "{name}");
        assert_eq!(first_count(&test), (300, 20, vec![]), "{name}");
        assert_eq!((outcome.wrong_ends, outcome.uncertain_ends), (0, 0));
        assert!(test.failures().is_empty(), "{name}");
        if name == "budget" {
            assert!(outcome.is_budget_used);
            assert_eq!(outcome.spent, 400.0);
            assert!(test.seen(FIRST, 1, "id").is_none());
            assert_eq!(test.agents(), [FIRST]);
            // The stop still stands, although the exact count is lower.
            assert_eq!(test.resume().unwrap(), outcome);
        } else {
            // The exact count is below the limit of the group, so the agent goes on.
            let arguments = test.arguments(FIRST, 1);
            assert!(arguments.contains(&"--resume".into()), "{arguments:?}");
        }
    }
}

/// If the process says nothing at its end, or nothing about helper requests, the estimate stays,
/// also when the run continues.
#[test]
fn the_estimate_for_a_summary_stays_without_an_end() {
    let mut error = ended_as("error_during_execution", 0, 0);
    error.as_object_mut().unwrap().remove("modelUsage");
    error["usage"] = json!({"input_tokens": 100, "output_tokens": 10});
    for (name, last) in [("nothing", String::new()), ("error", error.to_string())] {
        let mut test = Test::new(&format!("summary_end_{name}"), 1);
        test.settings.budget = 1000.0;
        let mut messages = vec![begun("session")];
        messages.extend(answer("a", 100, 10));
        messages.extend([result("a"), shortened(800, 10)]);
        let script = format!("last='{last}'\n{}hang\n", print(&messages));
        test.step(FIRST, 0, &script);
        let outcome = test.start().unwrap();
        assert!(outcome.is_budget_used, "{name}");
        let ends = (outcome.wrong_ends, outcome.uncertain_ends);
        assert_eq!((outcome.spent, ends), (1000.0, (0, 1)), "{name}");
        let why = "the tokens for a summary of the conversation are only an estimate";
        assert_eq!(first_count(&test), (900, 20, vec![why.into()]), "{name}");
        assert_eq!(test.resume().unwrap(), outcome, "{name}");
        // The session goes on with one more answer, and with the second round.
        let outcome = test.resume_with_budget(Some(1e6)).unwrap();
        assert_eq!(outcome.spent, 1000.0 + 2.0 * 150.0, "{name}");
    }
}

#[test]
fn all_unfinished_answers_count_together() {
    let mut test = Test::new("live_estimates", 2);
    test.settings.budget = 200.0;
    test.settings.agents = 2;
    test.settings.open.group_size = 1;
    test.settings.stuck_after = Duration::from_secs(2);
    let second = "round1-group2-agent1";
    for agent in [FIRST, second] {
        test.step(agent, 0, &writing(20));
    }
    let outcome = test.start().unwrap();
    assert!(outcome.is_budget_used);
    assert_eq!(outcome.tokens.output, 40);
    assert!(test.failures().is_empty());
    assert_eq!(test.agents().len(), 2);
    assert_eq!(test.resume().unwrap(), outcome);
}

/// Otherwise, a run would go on by itself each time that an estimate was too high.
#[test]
fn a_lower_final_count_does_not_continue_a_stopped_run() {
    let mut test = Test::new("corrected_estimate", 1);
    test.settings.budget = 100.0;
    let last = ended("interrupted", 0, 7);
    test.step(FIRST, 0, &format!("last='{last}'\n{}", writing(20)));
    let stopped = test.start().unwrap();
    assert!(stopped.is_budget_used);
    assert_eq!(stopped.spent, 35.0);
    for _ in 0..2 {
        assert_eq!(test.resume().unwrap(), stopped);
    }
    assert!(test.seen(FIRST, 1, "id").is_none());
    assert_eq!(test.agents(), [FIRST]);
}

/// Nobody works any more then, but the report still has to say it.
#[test]
fn the_last_answer_of_the_last_group_can_reach_the_budget() {
    let mut test = Test::new("last_answer", 1);
    test.settings.budget = 155.0;
    // Only the count at the end reaches it: 100 + 5 * 11, and not 100 + 5 * 10.
    let mut messages = vec![begun("session")];
    messages.extend(answer("a", 100, 10));
    messages.extend([result("a"), ended("done", 100, 11)]);
    test.step(FIRST, 0, &[submit("add"), print(&messages)].concat());
    let outcome = test.start().unwrap();
    assert_eq!(outcome.spent, 155.0);
    assert!(outcome.is_budget_used);
    assert_eq!(test.agents(), [FIRST]);
}

#[test]
fn only_an_explicit_larger_budget_continues_work() {
    let mut test = Test::new("raise_budget", 1);
    test.settings.budget = 100.0;
    test.settings.dollars_for_a_million = 10_000.0;
    test.step(FIRST, 0, &working(100, 10));
    let stopped = test.start().unwrap();
    assert!(stopped.is_budget_used);
    let notice = test.folder.join("rules/toymin/run/INCOMPLETE.txt");
    assert!(notice.exists());
    assert_eq!(test.resume().unwrap(), stopped);
    for value in [50.0, 100.0] {
        assert!(
            test.resume_with_budget(Some(value))
                .unwrap_err()
                .contains("greater than 100")
        );
    }
    test.settings.budget = 1000.0;
    assert!(test.resume().unwrap_err().contains("--raise-budget-to"));
    assert!(test.seen(FIRST, 1, "id").is_none());

    test.settings.budget = 100.0;
    let report = test.resume_with_budget(Some(1000.0)).unwrap();
    assert!(!report.is_budget_used);
    assert!(
        report
            .to_string()
            .contains("from 100 to 1000 weighted tokens")
    );
    assert_eq!(report.spent, 450.0);
    assert!(test.arguments(FIRST, 1).contains(&"--resume".into()));
    // The limit that Claude Code itself keeps is the budget of the whole run, also the new one.
    for (process, dollars) in [(0, "1.00"), (1, "10.00")] {
        let arguments = test.arguments(FIRST, process);
        let mut pairs = arguments.windows(2);
        assert!(pairs.any(|pair| pair == ["--max-budget-usd", dollars]));
    }
    assert!(test.folder.join("rules/toymin/run/INCOMPLETE.txt").exists());
    let budgets = test.pick(|event| match event {
        RunnerEvent::Began {
            settings: Some(settings),
            ..
        } => Some((settings.budget, settings.previous_budget)),
        _ => None,
    });
    assert_eq!(
        budgets,
        [(100.0, None), (100.0, None), (1000.0, Some(100.0))]
    );
    test.settings.budget = 1000.0;
    assert_eq!(test.resume().unwrap(), report);
    assert!(
        test.resume_with_budget(Some(2000.0))
            .unwrap_err()
            .contains("only a run stopped")
    );
}

#[test]
fn a_larger_budget_replaces_the_rules_of_the_stopped_run() {
    let mut test = Test::new("replaced_rules", 2);
    test.settings.budget = 100.0;
    test.step(FIRST, 0, &[submit("add"), working(100, 10)].concat());
    assert!(test.start().unwrap().is_budget_used);
    let rules = || fs::read_to_string(test.folder.join("rules/toymin/run/toymin.rules")).unwrap();
    assert!(rules().contains("ADD") && !rules().contains("SUB"));
    test.step(FIRST, 1, &[submit("sub"), finished("done")].concat());
    let outcome = test.resume_with_budget(Some(1000.0)).unwrap();
    assert!(!outcome.is_budget_used);
    assert!(rules().contains("ADD") && rules().contains("SUB"));
}

/// The first round costs 150, and nothing in the second one is as expensive as the budget.
#[test]
fn the_budget_is_for_all_rounds_together() {
    let mut test = Test::new("budget_of_rounds", 1);
    test.settings.budget = 250.0;
    test.step("round2-group1-agent1", 0, &working(100, 10));
    let start = Instant::now();
    let outcome = test.start().unwrap();
    assert!(outcome.is_budget_used && start.elapsed() < LONG);
    assert_eq!((outcome.spent, outcome.second.spent), (300.0, 150.0));
}

#[test]
fn the_limit_of_the_entries_stops_one_group() {
    let mut test = Test::new("entry_limit", 3);
    test.settings.open.group_size = 2;
    test.settings.entry_limit = 200.0;
    // Two entries may use 400 together, and one only 200.
    let mut messages = vec![begun("session")];
    messages.extend(answer("a", 300, 0));
    messages.push(ended("done", 300, 0));
    test.step(FIRST, 0, &print(&messages));
    test.step("round1-group2-agent1", 0, &working(200, 0));
    test.start().unwrap();
    let ends = test.ends();
    assert_eq!(ends[0], "the agent has nothing more to do");
    assert_eq!(ends[1], "the token limit of the entries is used up");
    // The runner stopped the agent at the limit, and did not wait until it was stuck.
    assert_eq!(test.failures(), [""; 0]);
    // The second round has a limit of its own.
    assert_eq!(test.agents().len(), 4);
}

#[test]
fn a_crashed_agent_gets_one_new_agent() {
    let test = Test::new("crash", 1);
    let mut messages = vec![begun("first-session")];
    messages.extend(answer("a", 100, 10));
    let crash = print(&messages) + "echo 'out of memory' >&2\nexit 3\n";
    test.step(FIRST, 0, &crash);
    let second = "round1-group1-agent2";
    test.step(second, 0, &crash.replace("first-session", "second-session"));
    let outcome = test.start().unwrap();
    assert_eq!(test.failures(), ["exit code 3: out of memory"; 2]);
    assert_eq!(test.ends()[0], "its agents failed too often");
    // Both crashed agents and the agent in the second round count.
    assert_eq!(outcome.spent, 3.0 * 150.0);
    assert_eq!(test.agents(), [FIRST, second, "round2-group1-agent1"]);
    assert!(test.seen(FIRST, 1, "id").is_none());
    let (mut first, mut second) = (test.arguments(FIRST, 0), test.arguments(second, 0));
    let config = first.iter().position(|arg| arg == "--mcp-config").unwrap() + 1;
    assert_ne!(first.remove(config), second.remove(config));
    assert_eq!(first, second);
    assert!(!second.contains(&"--resume".into()));
}

#[test]
fn an_answer_that_a_crash_cuts_off_counts() {
    let test = Test::new("cut_off", 1);
    let start = answer("a", 100, 0).swap_remove(0);
    let begin = print(&[begun("session"), start]);
    let crash = [&*begin, &part(20), "exit 1\n"].concat();
    test.step(FIRST, 0, &crash);
    // An estimate of 20 tokens of output, and two processes without problems.
    assert_eq!(
        test.start().unwrap().spent,
        100.0 + 5.0 * 20.0 + 2.0 * 150.0
    );
}

#[test]
fn impossible_numbers_at_the_end_are_reported_and_ignored() {
    let test = Test::new("wrong_ends", 1);
    let mut messages = vec![begun("session")];
    messages.extend(answer("a", 100, 10));
    messages.push(ended("done", 99, 1));
    test.default_step(&print(&messages));
    let outcome = test.start().unwrap();
    assert_eq!((outcome.wrong_ends, outcome.spent), (2, 2.0 * 150.0));
}

/// The input fits, so only the output shows that the last message is wrong.
#[test]
fn exact_output_stays_in_the_budget() {
    let mut test = Test::new("exact_output", 1);
    test.settings.budget = 20_000.0;
    let mut messages = vec![begun("session")];
    messages.extend(answer("a", 200, 5000));
    messages.push(ended("done", 200, 1));
    test.default_step(&print(&messages));
    let outcome = test.start().unwrap();
    assert!(outcome.is_budget_used);
    assert_eq!((outcome.spent, outcome.wrong_ends), (25_200.0, 1));
    assert_eq!(test.agents(), [FIRST]);
}

/// Without a number, the budget would not stop anything. So nobody goes on, also if the
/// process was already asked to stop.
#[test]
fn tokens_that_nobody_can_count_stop_everybody() {
    let unknown = json!({"new_tokens": 3000});
    let mut begins = answer("a", 100, 10);
    begins[0]["event"]["message"]["usage"] = unknown.clone();
    let mut part = answer("a", 100, 10);
    part[1]["message"]["usage"]["new_tokens"] = json!(3000);
    let mut delta = answer("a", 100, 10);
    delta[3]["event"]["usage"] = unknown;
    let mut end = answer("a", 100, 10);
    let mut last = ended("done", 100, 10);
    last.as_object_mut().unwrap().remove("modelUsage");
    end.push(last.clone());
    for (name, messages, expected) in [
        ("begins", begins, "`message_start` of the answer a"),
        ("part", part, "`assistant` of the answer a"),
        ("delta", delta, "`message_delta`"),
        ("end", end, "`modelUsage` is missing"),
    ] {
        let mut test = Test::new(&format!("uncounted_{name}"), 2);
        test.settings.open.group_size = 1;
        let messages = [vec![begun("session")], messages].concat();
        test.default_step(&(print(&messages) + "hang\n"));
        let error = test.start().unwrap_err();
        assert!(
            error.contains("nobody can count the tokens"),
            "{name}: {error}"
        );
        assert!(error.contains(expected), "{name}: {error}");
        assert_eq!(test.agents(), [FIRST], "{name}");
        assert!(!test.folder.join("rules").exists(), "{name}");
        test.default_step(&finished("done"));
        test.resume().unwrap();
    }

    // The budget stops this one, and then its last message has no tokens.
    let mut test = Test::new("uncounted_late", 2);
    test.settings.open.group_size = 1;
    test.settings.budget = 1.0;
    let text = working(100, 10).replace(
        &ended("interrupted", 100, 10).to_string(),
        &last.to_string(),
    );
    test.default_step(&text);
    let error = test.start().unwrap_err();
    assert!(error.contains("`modelUsage` is missing"), "{error}");
    assert!(!test.folder.join("rules").exists());
}

#[test]
fn a_session_that_cannot_be_continued_gets_a_new_agent() {
    let test = Test::new("lost", 1);
    test.step(FIRST, 0, &refused_for(1));
    test.step(FIRST, 1, "echo 'No conversation found' >&2\nexit 1\n");
    test.start().unwrap();
    let lost = test.pick(|event| match event {
        RunnerEvent::Lost { reason, .. } => Some(reason),
        _ => None,
    });
    assert_eq!(lost, ["exit code 1: No conversation found"]);
    let second = "round1-group1-agent2";
    assert_eq!(test.agents()[..2], [FIRST, second]);
    assert!(!test.arguments(second, 0).contains(&"--resume".into()));
    assert_eq!(test.ends()[0], "the agent has nothing more to do");
}

#[test]
fn a_stuck_agent_is_stopped_even_if_it_does_not_listen() {
    let mut test = Test::new("stuck", 1);
    test.settings.stuck_after = Duration::from_secs(2);
    test.settings.stop_time = Duration::from_secs(1);
    test.step(FIRST, 0, &working(100, 10));
    let second = "round1-group1-agent2";
    test.step(second, 0, "trap '' INT\nsleep 1000\n");
    test.start().unwrap();
    assert_eq!(test.failures(), ["no message for 2 seconds"; 2]);
    let ids = [FIRST, second].map(|agent| test.seen(agent, 0, "id").unwrap());
    let silences = test.pick(|event| match event {
        RunnerEvent::Silence {
            agent,
            milliseconds,
        } if agent.starts_with("round1-") => Some((agent, milliseconds)),
        _ => None,
    });
    assert_eq!(silences.len(), 2);
    assert!(
        silences.iter().all(|(_, time)| *time >= 2000),
        "{silences:?}"
    );
    assert!(ids.iter().all(|id| !is_running(id)));
    assert_eq!(test.ends()[0], "its agents failed too often");
}

/// It must neither pay for more answers nor change the rules, however long it may take to
/// stop.
#[test]
fn an_agent_that_goes_on_after_the_stop_is_killed() {
    let mut test = Test::new("goes_on", 2);
    assert_eq!(test.entries, ["`add`", "`sub`"]);
    test.settings.budget = 100.0;
    let first = answer("a", 100, 10);
    let script = [
        "trap 'touch \"$steps/stopped\"' INT\n",
        &print(&[begun("session")]),
        &submit("add"),
        &print(&first),
        "wait_for stopped\n",
        // This fails, so `call` would end the script.
        &format!("({})\n", submit("sub").trim_end()),
        "touch \"$steps/called\"\n",
        &print(&answer("b", 100, 10)),
        "sleep 1000\n",
    ];
    test.step(FIRST, 0, &script.concat());
    let start = Instant::now();
    let outcome = test.start().unwrap();
    // Its time to stop is much longer.
    assert!(start.elapsed() < LONG);
    assert!(outcome.is_budget_used);
    assert!(test.steps().join("called").exists());
    // The second answer costs its input, and what it said until it was killed.
    assert!(
        (250.0..=300.0).contains(&outcome.spent),
        "{}",
        outcome.spent
    );
    assert!(!is_running(&test.seen(FIRST, 0, "id").unwrap()));
    assert!(
        !test
            .resume_with_budget(Some(10_000.0))
            .unwrap()
            .is_budget_used
    );
    let rules = fs::read_to_string(test.folder.join("rules/toymin/run/toymin.rules")).unwrap();
    assert!(rules.contains("ADD") && !rules.contains("SUB"), "{rules}");
}

/// A child can hold the output open after the process has ended.
#[test]
fn children_of_an_agent_end_with_it() {
    for (name, start) in [("child", ""), ("child_leaves", "setsid ")] {
        let test = Test::new(name, 1);
        let child = format!("{start}sleep 1000 &\necho $! >\"$steps/child\"\n");
        test.step(FIRST, 0, &(child + &*finished("done")));
        let start = Instant::now();
        let outcome = test.start().unwrap();
        assert!(start.elapsed() < LONG, "{name}");
        assert_eq!((outcome.spent, test.failures()), (300.0, vec![]), "{name}");
        let child = fs::read_to_string(test.steps().join("child")).unwrap();
        if name == "child" {
            wait_until(|| !is_running(&child));
        } else {
            // Nobody can find it. It is one of this test, so it ends here.
            assert!(is_running(&child));
            let killed = Command::new("kill").arg(child.trim()).status();
            assert!(killed.unwrap().success());
        }
    }
}

#[test]
fn a_process_that_said_everything_is_not_stuck() {
    let mut test = Test::new("does_not_end", 1);
    test.settings.stop_time = Duration::from_secs(1);
    test.step(FIRST, 0, &(finished("done") + "sleep 1000\n"));
    let outcome = test.start().unwrap();
    assert_eq!(test.failures(), [""; 0]);
    assert_eq!(outcome.spent, 2.0 * 150.0);
    assert!(!is_running(&test.seen(FIRST, 0, "id").unwrap()));
}

#[test]
fn lines_that_nobody_can_read_are_a_failure() {
    let test = Test::new("broken_lines", 1);
    let broken = print(&[begun("session")]) + "echo '{\"type\": \"assis'\nhang\n";
    test.step(FIRST, 0, &broken);
    test.start().unwrap();
    assert_eq!(test.failures().len(), 1);
    assert!(test.failures()[0].contains("something unexpected"));
}

/// The call in the message can be as deep as a line of Claude Code may be.
#[test]
fn a_run_continues_after_a_deeply_nested_message() {
    let test = Test::new("nested", 1);
    let deep = (0..122).fold(json!("deep"), |inner, _| json!([inner]));
    let mut messages = vec![begun("session")];
    messages.extend(answer("a", 100, 10));
    messages[3]["message"]["content"][0]["input"] = json!({ "rules": deep });
    let written = messages[3].to_string();
    messages.push(ended("done", 100, 10));
    test.default_step(&print(&messages));
    test.start().unwrap();
    assert_eq!(test.failures(), [""; 0]);
    let logged = test.pick(|event| match event {
        RunnerEvent::Message { message, .. } => Some(message),
        _ => None,
    });
    assert!(logged.contains(&written));
    test.resume().unwrap();
}

#[test]
fn a_rate_limit_pauses_everybody_until_it_ends() {
    let mut test = Test::new("rate_limit", 2);
    test.settings.open.group_size = 1;
    let until = seconds() + 3;
    let limit = print(&[begun("session"), limited(Some(until)), refused(429)]);
    test.step(FIRST, 0, &limit);
    let outcome = test.start().unwrap();
    assert!(seconds() >= until);
    let pauses = test.pick(|event| match event {
        RunnerEvent::Paused { until, is_guess } => Some((until, is_guess)),
        _ => None,
    });
    assert_eq!(pauses, [(until * 1000, false)]);
    assert_eq!(test.failures(), [""; 0]);
    assert!(test.arguments(FIRST, 1).contains(&"--resume".into()));
    assert_eq!(outcome.spent, 4.0 * 150.0);
}

/// It says nothing after the limit, so only that shows why it ended.
#[test]
fn a_process_that_ends_after_a_limit_without_a_last_message_has_not_failed() {
    let mut test = Test::new("limit_then_end", 1);
    test.settings.attempts = 1;
    let limit = limited(Some(seconds() + 1));
    test.step(FIRST, 0, &(print(&[begun("session"), limit]) + "exit 1\n"));
    test.start().unwrap();
    assert_eq!(test.failures(), [""; 0]);
    assert_eq!(test.ends()[0], "the agent has nothing more to do");
    assert!(test.arguments(FIRST, 1).contains(&"--resume".into()));
}

#[test]
fn an_agent_that_waits_for_the_limit_by_itself_is_not_stuck() {
    let mut test = Test::new("waits_itself", 1);
    test.settings.stuck_after = Duration::from_secs(2);
    let mut messages = answer("a", 100, 10);
    messages.push(ended("done", 100, 10));
    // It says nothing for more than 3 seconds, and goes on as soon as the limit ends.
    let limit = limited(Some(12345)).to_string();
    let limit = limit.replace("12345", "'$until'");
    let script = [
        "until=$(($(date +%s) + 4))\n",
        &print(&[begun("session")]),
        &format!("echo '{limit}'\n"),
        "while [ \"$(date +%s)\" -lt \"$until\" ]; do sleep 0.05; done\n",
        &print(&messages),
    ];
    test.step(FIRST, 0, &script.concat());
    test.start().unwrap();
    assert_eq!(test.failures(), [""; 0]);
    assert!(test.seen(FIRST, 1, "id").is_none());
    let silence = test.pick(|event| match event {
        RunnerEvent::Silence {
            agent,
            milliseconds,
        } if agent == FIRST => Some(milliseconds),
        _ => None,
    });
    assert_eq!(silence.len(), 1);
    assert!(silence[0] < 2_000, "{silence:?}");
}

#[test]
fn only_one_agent_tries_again_if_nobody_knows_when_the_limit_ends() {
    let mut test = Test::new("guess", 3);
    test.settings.open.group_size = 1;
    test.settings.agents = 3;
    // All three are refused at the same time, long before anybody tries again.
    test.settings.retry_after = Duration::from_secs(3);
    let limit = print(&[begun("session"), limited(None)]) + "hang\n";
    let agents = [1, 2, 3].map(|group| format!("round1-group{group}-agent1"));
    for agent in &agents {
        let others = agents.each_ref().map(|agent| format!("{agent}.0"));
        let together = format!("wait_for {}\n{limit}", others.join(" "));
        test.step(agent, 0, &together);
        // Whoever tries first is refused once more.
        let mark = "mkdir \"$steps/refused\" 2>/dev/null";
        let again = format!("if {mark}; then\n{limit}fi\n{}", finished("done"));
        test.step(agent, 1, &again);
    }
    test.start().unwrap();
    assert_eq!(test.failures(), [""; 0]);
    let events = test.events();
    let guesses = events
        .iter()
        .filter(|event| matches!(event, RunnerEvent::Paused { is_guess: true, .. }));
    assert_eq!(guesses.count(), 2);
    // Between the last pause and the success, only one process started.
    let place = |wanted: fn(&RunnerEvent) -> bool| events.iter().rposition(wanted).unwrap();
    let paused = place(|event| matches!(event, RunnerEvent::Paused { .. }));
    let unpaused = place(|event| matches!(event, RunnerEvent::Unpaused));
    let sessions = events[paused..unpaused].iter();
    let sessions = sessions.filter(|event| matches!(event, RunnerEvent::Session { .. }));
    assert_eq!(sessions.count(), 1);
}

#[test]
fn a_limit_without_an_end_stops_the_run_which_can_continue() {
    let mut test = Test::new("give_up", 1);
    test.settings.give_up_after = Duration::from_secs(1);
    let limit = print(&[begun("session"), limited(None)]) + "hang\n";
    test.default_step(&limit);
    let error = test.start().unwrap_err();
    assert!(error.contains("rate limit"), "{error}");
    assert!(!test.folder.join("rules").exists());
    test.default_step(&finished("done"));
    assert!(!test.resume().unwrap().is_budget_used);
}

#[test]
fn errors_that_hit_everybody_stop_the_run() {
    let mut other_version = begun("session");
    other_version["claude_code_version"] = json!("1.2.4");
    let mut other_model = begun("session");
    other_model["model"] = json!("another-model");
    let mut other_tool = begun("session");
    other_tool["tools"] = json!(["mcp__vb__check", "Bash"]);
    let mut no_server = begun("session");
    no_server["mcp_servers"][0]["status"] = json!("failed");
    let mut no_tools = begun("session");
    no_tools["tools"] = json!([]);
    let credits = json!({"type": "rate_limit_event", "rate_limit_info": {
        "status": "rejected", "resetsAt": seconds() + 1, "errorCode": "credits_required"}});
    // Not refused, but the account pays or would pay when the limit comes.
    let paid = |field: &str, value: Value| {
        let info = json!({"status": "allowed", field: value});
        vec![
            begun("s"),
            json!({"type": "rate_limit_event", "rate_limit_info": info}),
        ]
    };
    let login = json!({"type": "assistant", "error": "authentication_failed",
                       "message": {"id": "m", "usage": {}, "content": []}});
    for (name, messages, expected) in [
        ("version", vec![other_version], "1.2.4"),
        ("model", vec![other_model], "another-model"),
        ("tool", vec![other_tool], "Bash"),
        ("server", vec![no_server], "cannot use our tools"),
        ("tools", vec![no_tools], "cannot use our tools"),
        ("credits", vec![begun("s"), credits], "never buys credits"),
        (
            "paid_1",
            paid("overageEnabled", json!(true)),
            "overageEnabled: true",
        ),
        (
            "paid_2",
            paid("overageInUse", json!(true)),
            "overageInUse: true",
        ),
        (
            "paid_3",
            paid("isUsingOverage", json!(true)),
            "isUsingOverage: true",
        ),
        (
            "paid_4",
            paid("overageStatus", json!("allowed")),
            "overageStatus: \"allowed\"",
        ),
        (
            "paid_5",
            paid("overageStatus", json!("new")),
            "overageStatus: \"new\"",
        ),
        ("login", vec![begun("s"), login], "authentication_failed"),
        ("status", vec![begun("s"), refused(401)], "error 401"),
        ("no_start", vec![], "does not start"),
    ] {
        let mut test = Test::new(&format!("everybody_{name}"), 2);
        test.settings.open.group_size = 1;
        let last = if name == "status" || name == "no_start" {
            ""
        } else {
            "hang\n"
        };
        test.default_step(&match messages.is_empty() {
            true => String::new(),
            false => print(&messages) + last,
        });
        let error = test.start().unwrap_err();
        assert!(error.contains(expected), "{name}: {error}");
        assert!(!error.contains("Bearer"));
        // The second group never started, and nothing is finished.
        assert_eq!(test.agents(), [FIRST], "{name}");
        assert_eq!(test.failures(), [""; 0], "{name}");
        assert!(!test.folder.join("rules").exists(), "{name}");
        test.default_step(&finished("done"));
        test.resume().unwrap();
    }
}

/// What an account without credits gets, according to the documentation.
#[test]
fn normal_messages_about_limits_do_not_stop_a_run() {
    let test = Test::new("normal_limits", 1);
    let mut messages = vec![begun("session")];
    for status in ["allowed", "allowed_warning"] {
        messages.push(json!({"type": "rate_limit_event", "rate_limit_info": {
            "status": status, "resetsAt": seconds() + 1000, "rateLimitType": "five_hour",
            "overageEnabled": false, "overageInUse": false, "isUsingOverage": false,
            "overageStatus": "rejected", "overageDisabledReason": "org_level_disabled"}}));
    }
    messages.extend(answer("a", 100, 10));
    messages.push(ended("done", 100, 10));
    test.default_step(&print(&messages));
    let outcome = test.start().unwrap();
    assert_eq!((outcome.spent, test.failures()), (300.0, vec![]));
}

/// The process failed, and only its own sum has what the last answer cost.
#[test]
fn tokens_of_a_failed_process_count() {
    let test = Test::new("failed_with_usage", 1);
    let mut messages = vec![begun("session")];
    messages.extend(answer("a", 100, 10));
    let mut end = refused(500);
    end["usage"] = json!({"input_tokens": 90_000, "output_tokens": 20});
    messages.push(end);
    test.step(FIRST, 0, &print(&messages));
    // Two processes without problems.
    assert_eq!(test.start().unwrap().spent, 90_100.0 + 2.0 * 150.0);
}

#[test]
fn another_version_or_model_cannot_continue_a_run() {
    let mut test = Test::new("other_version", 1);
    test.settings.version = "1.2.4".into();
    let error = test.start().unwrap_err();
    assert!(error.contains("is version 1.2.3 of Claude Code, and not 1.2.4"));
    assert_eq!(test.log(), "");
    test.settings = settings();
    test.default_step(&print(&[begun("session"), refused(401)]));
    test.start().unwrap_err();
    test.settings.model = "another-model".into();
    assert!(test.resume().unwrap_err().contains("cannot continue"));
    test.settings = settings();
    test.settings.cache = CacheTime::OneHour;
    assert!(test.resume().unwrap_err().contains("cannot continue"));
    test.settings = settings();
    test.settings.effort = Effort::Low;
    let error = test.resume().unwrap_err();
    assert!(error.contains("cannot continue"), "{error}");
    assert!(error.contains("xhigh") && error.contains("low"), "{error}");
    // None of these started an agent.
    assert!(test.seen(FIRST, 1, "id").is_none());
    test.settings = settings();
    test.default_step(&finished("done"));
    test.resume().unwrap();
}

/// A run of `vb run search` that has not ended. It stays one without agents.
#[test]
fn a_run_with_only_the_search_cannot_continue_with_agents() {
    let test = Test::new("only_the_search", 1);
    test.default_step(&finished("done"));
    let harness = || test.harness.clone();
    let run = harness::Run::start(model("toymin"), &test.folder, RUN, harness());
    drop(run.unwrap());
    let error = test.resume().unwrap_err();
    assert!(error.contains("one of `vb run search`"), "{error}");
    assert!(test.seen(FIRST, 0, "id").is_none());
    assert_eq!(test.events(), []);
    // The search can still go on, and refuses only runs with agents.
    let run = harness::Run::resume(
        model("toymin"),
        &test.folder,
        RUN,
        &test.folder.join("rules"),
        harness(),
    );
    assert_eq!(run.unwrap().runner_events().unwrap(), []);
}

/// The log says that it is a run with agents before anything can stop it.
#[test]
fn a_run_that_stops_before_its_first_agent_continues() {
    let mut test = Test::new("before_the_first_agent", 1);
    test.default_step(&finished("done"));
    // An unknown name does not even start a run.
    let entries = mem::replace(&mut test.entries, vec!["nothing".into()]);
    let error = test.start().unwrap_err();
    assert!(error.contains("no entry named nothing"), "{error}");
    assert_eq!(test.log(), "");
    test.entries = entries;
    test.start().unwrap();
    test.cut_before_first_round();
    assert!(matches!(&test.events()[..], [RunnerEvent::Began { .. }]));
    let run = harness::Run::resume(
        model("toymin"),
        &test.folder,
        RUN,
        &test.folder.join("rules"),
        test.harness.clone(),
    );
    let rules = test.folder.join("rules");
    let error = run
        .unwrap()
        .finish_search(LIMIT, &rules, &versions(model("toymin")))
        .unwrap_err();
    assert!(error.contains("this run has agents"), "{error}");
    test.resume().unwrap();

    // Also after the first round, when nobody has to name entries.
    test.entries = vec!["nothing".into()];
    let error = test.resume().unwrap_err();
    assert!(error.contains("no entry named nothing"), "{error}");
}

/// An answer that makes the conversation so long, whose tool then answers.
fn long(length: u64) -> String {
    let mut messages = vec![begun("session")];
    messages.extend(answer("a", length, 0));
    messages.push(result("a"));
    let last = ended("interrupted", length, 0);
    format!("last='{last}'\n{}hang\n", print(&messages))
}

#[test]
fn an_agent_with_a_long_conversation_leaves_a_note() {
    let mut test = Test::new("note", 1);
    test.settings.conversation = Some(Conversation {
        note_at: 800,
        end_at: 900,
    });
    let second = "round1-group1-agent2";
    test.step(FIRST, 0, &long(850));
    test.step(FIRST, 1, &finished("try a shift next"));
    // This one is too long for a note.
    test.step(second, 0, &long(900));
    test.start().unwrap();
    let notes = test.pick(|event| match event {
        RunnerEvent::Replaced { note, .. } => Some(note),
        _ => None,
    });
    assert_eq!(notes, [Some("try a shift next".into()), None]);
    let asked = test.arguments(FIRST, 1).join("\n");
    assert!(asked.contains(server::ask_for_note().trim_end()));
    assert!(asked.contains("--resume\nsession"));
    let start = test.arguments(second, 0).join("\n");
    assert!(start.contains("try a shift next"));
    let third = test.arguments("round1-group1-agent3", 0).join("\n");
    assert!(!third.contains("try a shift next"));
    assert_eq!(test.failures(), [""; 0]);
}

/// Q416.1 and Q500: also without a note, and also for the agent after the next one.
#[test]
fn an_agent_gets_the_checked_rules_of_those_before_it() {
    let mut test = Test::new("checked_rules", 2);
    test.settings.open.group_size = 1;
    test.settings.conversation = Some(Conversation {
        note_at: 800,
        end_at: 900,
    });
    let rule = "select mine\n  (add $a $b)\n  ADD rd=$dst ra=$a rb=$b";
    let check = json!({ "rules": rule });
    // Too long for a note.
    test.step(FIRST, 0, &format!("call check '{check}'\n{}", long(900)));
    let [second, third] = [2, 3].map(|number| format!("round1-group1-agent{number}"));
    test.step(&second, 0, &long(900));
    test.start().unwrap();
    let quoted = json!(rule).to_string();
    let has_it = |agent: &str| test.arguments(agent, 0).join("\n").contains(&quoted);
    assert_eq!([FIRST, &second, &third].map(has_it), [false, true, true]);
    // The other group starts later, and replaces nobody.
    assert!(!has_it("round1-group2-agent1"));
    assert_eq!(test.failures(), [""; 0]);
}

#[test]
fn a_long_conversation_only_stops_when_all_results_are_there() {
    let mut test = Test::new("two_calls", 1);
    test.settings.conversation = Some(Conversation {
        note_at: 800,
        end_at: 900,
    });
    let mut messages = vec![begun("session")];
    messages.extend(answer("a", 850, 0));
    let mut other = answer("a", 850, 0).swap_remove(2);
    other["message"]["content"][0]["id"] = json!("call-b");
    messages.extend([other, result("a")]);
    let rest = [
        json!({"type": "system", "subtype": "still_here"}),
        result("b"),
    ];
    let last = ended("interrupted", 850, 0);
    let script = format!(
        "last='{last}'\n{}sleep 1\n{}hang\n",
        print(&messages),
        print(&rest)
    );
    test.step(FIRST, 0, &script);
    test.start().unwrap();
    assert!(test.log().contains("still_here"));
    assert!(test.seen(FIRST, 1, "id").is_some());
}

#[test]
fn a_finished_agent_needs_no_note() {
    let mut test = Test::new("long_but_finished", 1);
    test.settings.conversation = Some(Conversation {
        note_at: 50,
        end_at: 60,
    });
    let mut messages = vec![begun("session")];
    messages.extend(answer("a", 100, 10));
    messages.push(ended("done", 100, 10));
    test.default_step(&print(&messages));
    test.start().unwrap();
    assert_eq!(test.agents().len(), 2);
    assert_eq!(test.ends(), ["the agent has nothing more to do"; 2]);
}

/// Whether the process with this ID still runs. One that ended, and that nobody asked
/// about yet, does not.
fn is_running(id: &str) -> bool {
    let state = fs::read_to_string(format!("/proc/{}/stat", id.trim()));
    state.is_ok_and(|state| !state.contains(") Z "))
}

/// A command that submits a right rule for this operation of toymin.
fn submit(operation: &str) -> String {
    submit_with(operation, &operation.to_uppercase())
}

/// The same with an instruction that may be a wrong one.
fn submit_with(operation: &str, instruction: &str) -> String {
    submit_text(&format!(
        "select {operation}\n  ({operation} $a $b)\n  {instruction} rd=$dst ra=$a rb=$b"
    ))
}

fn submit_text(rules: &str) -> String {
    format!("call submit_rule '{}'\n", json!({ "rules": rules }))
}

#[test]
fn agents_solve_their_entries_in_the_first_or_the_second_round() {
    let mut test = Test::new("solved", 3);
    assert_eq!(test.entries, ["`add`", "`sub`", "`and`"]);
    test.settings.open.group_size = 1;
    // One solves its entry at once, another one when it continues, and one not at all.
    test.step(FIRST, 0, &[submit("add"), finished("done")].concat());
    let second = "round1-group2-agent1";
    let crash = [&print(&[begun("session")]), &*submit("sub"), "exit 1\n"].concat();
    test.step(second, 0, &crash);
    test.step(
        "round2-group1-agent1",
        0,
        &[submit("and"), finished("done")].concat(),
    );
    let outcome = test.start().unwrap();
    let mut expected = test.agents();
    expected.sort();
    assert_eq!(
        expected,
        [
            FIRST,
            second,
            "round1-group3-agent1",
            "round2-group1-agent1"
        ]
    );
    // The entry was covered, so nobody continued the session.
    assert!(test.seen(second, 1, "id").is_none());
    assert_eq!(test.ends()[1], "all entries are covered");
    let second = outcome.second;
    assert_eq!((second.entries, second.solved, second.spent), (1, 1, 150.0));
    let solved = ["`add`", "`sub`", "`and`"];
    assert!(!outcome.missing.iter().any(|entry| {
        solved
            .iter()
            .any(|name| entry.contains(&format!("covers {name}:")))
    }));
    let rules = fs::read_to_string(test.folder.join("rules/toymin/run/toymin.rules")).unwrap();
    assert!(rules.contains("ADD") && rules.contains("SUB") && rules.contains("AND"));
}

#[test]
fn optional_entries_get_what_is_left() {
    let mut test = Test::new("optional", 2);
    test.settings.open.group_size = 1;
    test.settings.agents = 3;
    // An optional entry comes first here.
    let list = work_list();
    let optional = list
        .entries
        .iter()
        .find(|entry| !entry.is_required)
        .unwrap();
    test.entries.insert(0, optional.name.clone());
    test.start().unwrap();
    let events = test.events();
    let place = |wanted: &dyn Fn(&RunnerEvent) -> bool| events.iter().position(wanted).unwrap();
    for round in 0..2 {
        let start = place(
            &|event| matches!(event, RunnerEvent::Agent { round: r, group: 2, .. } if *r == round),
        );
        let ends = events[..start].iter().filter(
            |event| matches!(event, RunnerEvent::GroupEnded { round: r, .. } if *r == round),
        );
        assert_eq!(ends.count(), 2);
    }
    // If the budget is used up, optional entries get no agent.
    test.settings.budget = 250.0;
    fs::remove_dir_all(test.folder.join(RUN)).unwrap();
    assert!(test.start().unwrap().is_budget_used);
    assert!(!test.agents().contains(&"round1-group3-agent1".into()));
}

/// Nobody has to repeat `--entries` to continue a run after its first round has started.
#[test]
fn a_continued_run_still_gives_out_the_named_optional_entries() {
    let mut test = Test::new("still_named", 0);
    let list = work_list();
    let errors: Vec<_> = list.errors().map(|entry| &entry.name).collect();
    let is_free = |name: &&String| !errors.contains(name);
    let optional = list.entries.iter().filter(|entry| !entry.is_required);
    let optional = optional.map(|entry| &entry.name).find(is_free).unwrap();
    test.entries = vec![optional.clone()];
    // This error stops the run.
    test.step(FIRST, 0, &print(&[begun("session"), refused(401)]));
    drop(test.start());
    assert!(test.seen(FIRST, 1, "id").is_none());
    test.entries.clear();
    test.resume().unwrap();
    assert!(test.seen(FIRST, 1, "id").is_some());
}

/// The general loads and stores, one of a stack frame, and something else, with one group
/// for each and two agents.
fn with_frames(name: &str) -> Test {
    let mut test = Test::new(name, 1);
    let frame = "loading a register near `r13`".to_owned();
    test.entries.insert(0, frame);
    test.entries.push("`load32`".into());
    test.settings.agents = 2;
    test
}

const LOAD: &str = "select load\n  (load32 (add $a #c))\n  LW rd=$dst imm=c ra=$a";

/// In the practice run, two agents wrote rules for stack frames that the general rules of
/// another one covered at the same time.
#[test]
fn stack_frames_wait_for_the_general_loads_and_stores() {
    let test = with_frames("frames_wait");
    // The first agent goes on only when the second one has taken another group.
    let general = ["wait_for round1-group3-agent1.0\n", &submit_text(LOAD)].concat();
    test.step(FIRST, 0, &[general, finished("done")].concat());
    test.step(
        "round1-group3-agent1",
        0,
        &[submit("add"), finished("done")].concat(),
    );
    let outcome = test.start().unwrap();
    let mut agents = test.agents();
    agents.sort();
    assert_eq!(agents, [FIRST, "round1-group3-agent1"]);
    let mut ends = test.ends();
    ends.sort();
    let done = "the agent has nothing more to do";
    assert_eq!(ends, ["all entries are covered", done, done]);
    assert_eq!(outcome.second.entries, 0);
}

/// However the general group ends, the others do not wait for ever.
#[test]
fn stack_frames_go_on_without_the_general_loads_and_stores() {
    for (name, script) in [
        ("frames_nothing", finished("done")),
        (
            "frames_crash",
            format!("{}exit 1\n", print(&[begun("session")])),
        ),
    ] {
        let test = with_frames(name);
        test.step(FIRST, 0, &script);
        test.step("round1-group1-agent2", 0, &script);
        test.start().unwrap();
        let end = test.place(|event| {
            matches!(
                event,
                RunnerEvent::GroupEnded {
                    round: 0,
                    group: 0,
                    ..
                }
            )
        });
        let start = test.place(|event| {
            matches!(
                event,
                RunnerEvent::Agent {
                    round: 0,
                    group: 1,
                    ..
                }
            )
        });
        assert!(end.unwrap() < start.unwrap(), "{name}");
        // The same in the second round.
        let start = test.place(|event| {
            matches!(
                event,
                RunnerEvent::Agent {
                    round: 1,
                    group: 1,
                    ..
                }
            )
        });
        assert!(start.is_some(), "{name}");
    }
    // An agent that waits also stops, and the run goes on later.
    let mut test = with_frames("frames_budget");
    test.settings.budget = 1000.0;
    let expensive = ["wait_for round1-group3-agent1.0\n", &*working(100, 200)].concat();
    test.step(FIRST, 0, &expensive);
    let start = Instant::now();
    assert!(test.start().unwrap().is_budget_used);
    assert!(start.elapsed() < LONG);
    assert!(!test.agents().contains(&"round1-group2-agent1".into()));
    test.default_step(&finished("done"));
    let raised = test.resume_with_budget(Some(1e9)).unwrap();
    assert!(!raised.is_budget_used);
    assert!(test.agents().contains(&"round1-group2-agent1".into()));
}

/// The groups of the first round with an optional entry that got an agent, and why all of
/// them ended.
fn optional_groups(test: &Test) -> (Vec<usize>, Vec<String>) {
    let list = work_list();
    let rounds = test.pick(|event| match event {
        RunnerEvent::Round {
            round: 0, groups, ..
        } => Some(groups),
        _ => None,
    });
    let is_optional = |group: &usize| {
        let mut entries = list.entries.iter().filter(|entry| !entry.is_required);
        entries.any(|entry| rounds[0][*group].contains(&entry.name))
    };
    let agents = test.pick(|event| match event {
        RunnerEvent::Agent {
            round: 0, group, ..
        } => Some(group),
        _ => None,
    });
    let ends = test.pick(|event| match event {
        RunnerEvent::GroupEnded {
            round: 0,
            group,
            reason,
        } => is_optional(&group).then_some(reason),
        _ => None,
    });
    (agents.into_iter().filter(is_optional).collect(), ends)
}

/// Without rules, the comparisons of toymin are errors, because the branches that they
/// become have none. When the branches are covered, nobody needs to work on them.
#[test]
fn optional_entries_need_an_agent_only_while_they_are_errors() {
    let model = model("toymin");
    let list = harness::work_list(model, &rules::RuleSet::parse(model, "").unwrap(), &[]).unwrap();
    let errors: Vec<_> = list.errors().collect();
    let (required, broken): (Vec<_>, Vec<_>) =
        errors.into_iter().partition(|entry| entry.is_required);
    assert_eq!(broken.len(), 10);
    let test = Test::new("no_errors", 0);
    let file = fs::read_to_string(hand_written::rule_file("toymin")).unwrap();
    let known = rules::RuleSet::split(model, &file).unwrap();
    let groups = harness::groups(required, test.settings.open.group_size);
    for (index, group) in groups.iter().enumerate() {
        let is_own = |rule: &rules::Rule| {
            // These two need rules of a later group.
            let mut entries = list.entries.iter().filter(|entry| entry.is_for(rule));
            !["load8s", "load16s"].contains(&&*rule.name)
                && entries.any(|entry| group.contains(&entry.name))
        };
        let own = known.iter().filter(|(_, rule)| is_own(rule));
        let own: Vec<_> = own.map(|(text, _)| &**text).collect();
        let script = [submit_text(&own.join("\n\n")), finished("done")].concat();
        test.step(&format!("round1-group{}-agent1", index + 1), 0, &script);
    }
    test.start().unwrap();
    let why = "all entries are covered, or optional and no error any more";
    assert_eq!(optional_groups(&test), (vec![], vec![why.to_owned()]));
    let second = test.pick(|event| match event {
        RunnerEvent::Round {
            round: 1, groups, ..
        } => Some(groups.concat()),
        _ => None,
    });
    let is_broken = |name: &String| broken.iter().any(|entry| entry.name == *name);
    assert!(!second.concat().iter().any(is_broken), "{second:?}");

    // If they are still errors, an agent must repair them, also with the setting.
    for only_required in [false, true] {
        let mut test = Test::new("still_errors", 0);
        test.settings.only_required = only_required;
        test.start().unwrap();
        let why = "the agent has nothing more to do";
        assert_eq!(
            optional_groups(&test),
            (vec![groups.len()], vec![why.to_owned()])
        );
    }
}

#[test]
fn the_setting_only_required_is_in_the_log_and_the_report() {
    let mut test = Test::new("only_required", 1);
    let report = "Setting: only required entries.";
    assert!(!test.start().unwrap().to_string().contains(report));
    // The report is about the whole run, so the setting stays the same.
    test.settings.only_required = true;
    let error = test.resume().unwrap_err();
    assert!(error.contains("cannot continue"), "{error}");
    fs::remove_dir_all(test.folder.join(RUN)).unwrap();
    assert!(test.start().unwrap().to_string().contains(report));
    let logged = test.pick(|event| match event {
        RunnerEvent::Began { settings, .. } => settings,
        _ => None,
    });
    assert_eq!(logged[0].options["only_required"], true);
    assert!(test.resume().unwrap().to_string().contains(report));
}

/// What `in_another_process` starts.
#[test]
#[ignore = "another test starts it"]
fn runner_in_another_process() {
    match env::var("VB_TEST_RUNNER").as_deref() {
        Ok(WHOLE) => drop(with_whole_run(Test::at(WHOLE, 3)).start()),
        Ok(name @ optimizing::INTERRUPTED) => optimizing::in_this_process(name),
        Ok(name @ places::IN_ANOTHER_PROCESS) => places::wait_for_ever(name),
        Ok(name @ (places::KILLED | places::TWICE)) => places::three_that_wait(name),
        Ok(name) => {
            let mut test = Test::at(name, 1);
            let program = test.folder.join("claude.sh");
            if program.exists() {
                test.settings.program = program;
            }
            test.settings.search =
                [search_first::INTERRUPTED, search_first::CONTRADICTED].contains(&name);
            if name.starts_with(LONG_PROOF) {
                test.harness = harness::Settings::new(10 * LONG);
            }
            let outcome = match test.log().is_empty() {
                true => test.start(),
                false => test.resume(),
            };
            drop(outcome.unwrap());
        }
        Err(_) => {}
    }
}

/// A runner for the test in this folder. A test can kill it or change its environment.
fn in_another_process(name: &str) -> Command {
    let mut runner = Command::new(env::current_exe().unwrap());
    runner.args(["--exact", "runner_in_another_process", "--ignored"]);
    runner.env("VB_TEST_RUNNER", name);
    runner
}

#[test]
fn no_secret_reaches_an_agent_or_the_log() {
    let mut test = Test::new("secrets", 1);
    test.script_usage(&format!("env >\"$0.environment\"\n{FREE_USAGE}"));
    let print = "env >\"$seen/environment\"\n";
    test.step(FIRST, 0, &[print, &*finished("done")].concat());
    let mut runner = in_another_process("secrets");
    for name in ["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN", "HTTPS_PROXY"] {
        runner.env(name, format!("secret-{name}"));
    }
    let output = runner.output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let environment = test.seen(FIRST, 0, "environment").unwrap();
    let usage = fs::read_to_string(test.folder.join("claude.sh.environment")).unwrap();
    for environment in [environment, usage] {
        assert!(environment.contains("CLAUDE_CODE_PROMPT_CACHE_TTL=5m"));
        assert!(!environment.contains("ANTHROPIC"), "{environment}");
        // Both processes may need the proxy, but the log only says there is one.
        assert!(environment.contains("secret-HTTPS_PROXY"));
    }
    let log = test.log();
    assert!(log.contains("HTTPS_PROXY") && !log.contains("secret-"));
}

const FREE_USAGE: &str = "echo 'You are currently using your subscription to power your Claude Code usage'\n        echo 'Current session: 3% used'\n        echo 'Current week (all models): 56% used'\n";

#[test]
fn unreadable_or_paid_usage_prevents_start() {
    let mut test = Test::new("usage", 1);
    for (script, seen) in [
        (
            format!("{FREE_USAGE}echo 'Extra usage is on'\n"),
            "Extra usage is on",
        ),
        (
            format!("{FREE_USAGE}echo 'Paid credits available'\n"),
            "Paid credits available",
        ),
        (
            format!("{FREE_USAGE}echo 'Overage is on'\n"),
            "Overage is on",
        ),
        (
            format!("{FREE_USAGE}echo 'An unknown status'\n"),
            "this line is not known: \"An unknown status\"",
        ),
        (
            "echo 'You are currently using your subscription to power your Claude Code usage'\n"
                .into(),
            "your subscription",
        ),
        (
            "echo 'Current session: 3% used'\n".into(),
            "Current session",
        ),
        (format!("{FREE_USAGE}exit 2\n"), "exit code 2"),
        (
            format!("{FREE_USAGE}echo 'Login required' >&2\n"),
            "Login required",
        ),
    ] {
        test.script_usage(&script);
        let error = test.start().unwrap_err();
        assert!(error.contains(seen), "{error}");
        assert!(error.contains("Switch off extra usage"), "{error}");
        assert!(test.log().is_empty());
        assert!(test.seen(FIRST, 0, "id").is_none());
    }
}

#[test]
fn paid_usage_prevents_continuation() {
    let mut test = Test::new("usage_resume", 1);
    // A previous invocation may have stopped just after it opened the harness.
    drop(harness::Run::start(model("toymin"), &test.folder, RUN, test.harness.clone()).unwrap());
    let before = test.log();
    test.script_usage(&format!("{FREE_USAGE}echo 'Extra usage is on'\n"));
    assert!(test.resume().unwrap_err().contains("Extra usage is on"));
    assert_eq!(test.log(), before);
    assert!(test.seen(FIRST, 0, "id").is_none());
}

/// No agent works then, and only the pause keeps the runner.
#[test]
fn ctrl_c_ends_a_pause_for_a_limit() {
    let test = Test::new("interrupt_pause", 1);
    test.step(FIRST, 0, &refused_for(30).replace("hang", "exit 1"));
    let mut runner = in_another_process("interrupt_pause").spawn().unwrap();
    let is_paused = |event: &RunnerEvent| matches!(event, RunnerEvent::Paused { .. });
    wait_until(|| test.events().iter().any(is_paused) && !is_running_as(&test, FIRST, 0));
    // Time to begin to wait after the agent has ended.
    thread::sleep(Duration::from_millis(500));
    interrupt(&runner);
    assert!(!status_of_stopped(&mut runner).success());
    assert!(test.log().contains("stopped by Ctrl-C"));
}

#[test]
fn ctrl_c_asks_agents_to_stop_and_a_second_kills_them() {
    for (name, force) in [("interrupt", false), ("interrupt_twice", true)] {
        let test = Test::new(name, 1);
        let script = format!(
            r#"trap 'touch "$steps/heard"' INT
{}
wait_for heard release
{}"#,
            print(&[begun("session")]),
            print(&[ended("interrupted", 0, 7)]),
        );
        test.step(FIRST, 0, &script);
        let mut runner = in_another_process(name).spawn().unwrap();
        wait_until(|| {
            test.events()
                .iter()
                .any(|event| matches!(event, RunnerEvent::Session { .. }))
        });
        interrupt(&runner);
        let heard = test.steps().join("heard");
        let deadline = Instant::now() + Duration::from_secs(5);
        while !heard.exists() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
        if !heard.exists() {
            runner.kill().unwrap();
            runner.wait().unwrap();
            panic!("the agent did not hear the first Ctrl-C");
        }
        let agent = test.seen(FIRST, 0, "id").unwrap();
        assert!(is_running(&agent));
        if force {
            interrupt(&runner);
        } else {
            fs::write(test.steps().join("release"), "").unwrap();
        }
        let status = status_of_stopped(&mut runner);
        assert!(!status.success());
        assert!(!is_running(&agent));
        assert!(test.log().contains("stopped by Ctrl-C"));
        let outcome = test.resume().unwrap();
        assert_eq!(outcome.tokens.output, if force { 20 } else { 27 });
    }
}

/// Tests whose names begin with this have a proof that nobody waits for.
const LONG_PROOF: &str = "long_proof";

/// The second Ctrl-C comes while the agent still works, or when only the proof is left.
#[test]
fn a_second_ctrl_c_ends_the_runner_during_a_proof() {
    for agent_has_ended in [false, true] {
        let name = format!("{LONG_PROOF}_{agent_has_ended}");
        let test = Test::new(&name, 1);
        let mut messages = vec![begun("session")];
        messages.extend(answer("a", 100, 10));
        let call = submit_text(SLOW);
        // The shell waits for no other program, so it hears the signal at once.
        let script = format!("{}{{ {call}}} &\nhang\n", print(&messages));
        let script = match agent_has_ended {
            true => script,
            false => ["trap '' INT\n", &*script].concat(),
        };
        test.step(FIRST, 0, &script);
        let mut runner = in_another_process(&name);
        // Otherwise, the test program keeps the message and never prints it.
        runner.arg("--nocapture");
        let runner = runner.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut runner = runner.spawn().unwrap();
        let is_called = || {
            let lines = test.lines();
            let mut events = lines.iter().map(|line| &line.event);
            events.any(|event| matches!(event, Event::Called { .. }))
        };
        wait_until(|| is_called() && outputs(&test).last() == Some(&10));
        let agent = test.seen(FIRST, 0, "id").unwrap();
        interrupt(&runner);
        if agent_has_ended {
            wait_until(|| !is_running(&agent) && test.log().contains("stopped by Ctrl-C"));
        }
        // Two signals at the same time would count as one.
        thread::sleep(Duration::from_millis(500));
        let waits = runner.try_wait().unwrap().is_none();
        assert!(waits, "it waits for the agent or the proof");
        assert_eq!(is_running(&agent), !agent_has_ended);
        let start = Instant::now();
        interrupt(&runner);
        let output = runner.wait_with_output().unwrap();
        assert!(start.elapsed() < Duration::from_secs(20));
        assert_eq!(output.status.code(), Some(130), "{output:?}");
        let text = String::from_utf8_lossy(&output.stderr);
        assert!(text.contains("second Ctrl-C"), "{text}");
        assert!(!is_running(&agent));
        assert!(!test.folder.join(RUN).join("agents").exists());
        let answered = |line: &Line| matches!(line.event, Event::Answered { .. });
        assert!(!test.lines().iter().any(answered));
        assert!(test.log().contains("stopped by Ctrl-C"));
        assert_eq!(outputs(&test).last(), Some(&10));

        // The proof is lost, and the run goes on: the session, and the second round.
        assert_eq!(test.resume().unwrap().spent, 3.0 * 150.0);
        assert!(test.arguments(FIRST, 1).contains(&"--resume".into()));
    }
}

/// Starts a runner that finds a contradiction while a slow proof runs, and sends Ctrl-C twice
/// when `waits_for_proof`. The contradiction must be the last thing that it says.
fn check_contradiction_at_second_ctrl_c(
    test: &Test,
    name: &str,
    waits_for_proof: impl Fn() -> bool,
) {
    let mut runner = in_another_process(name);
    // Otherwise, the test program keeps the message and never prints it.
    runner.arg("--nocapture");
    let runner = runner.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut runner = runner.spawn().unwrap();
    wait_until(|| test.log().contains("SERIOUS MISTAKE") && waits_for_proof());
    for _ in 0..2 {
        // Two signals at the same time would count as one.
        thread::sleep(Duration::from_millis(500));
        let waits = runner.try_wait().unwrap().is_none();
        assert!(waits, "it waits for the slow proof");
        interrupt(&runner);
    }
    let start = Instant::now();
    let output = runner.wait_with_output().unwrap();
    assert!(start.elapsed() < Duration::from_secs(20));
    assert_eq!(output.status.code(), Some(130), "{output:?}");
    let text = String::from_utf8_lossy(&output.stderr);
    let message = "stopped by a second Ctrl-C. SERIOUS MISTAKE";
    assert!(text.contains(message), "{text}");
    assert!(!text.contains("Use --continue"), "{text}");
    let error = test.resume().unwrap_err();
    assert!(error.starts_with("SERIOUS MISTAKE"), "{error}");
}

/// The agents have ended because of the contradiction, and only the proof is left.
#[test]
fn a_second_ctrl_c_during_the_proof_of_an_agent_does_not_hide_a_contradiction() {
    let name = format!("{LONG_PROOF}_contradicted");
    let mut test = Test::new(&name, 1);
    test.harness = harness::Settings::new(10 * LONG);
    let add = json!({ "rules": "select add\n  (add $a $b)\n  ADD rd=$dst ra=$a rb=$b" });
    let check = format!("call check '{add}'\n");
    let stops = print(&[begun("session"), refused(401)]);
    test.step(FIRST, 0, &[&*check, &*stops].concat());
    test.start().unwrap_err();
    // As if the prover had said before that the rule is wrong.
    let (proved, wrong) = (r#""answer":"proved""#, r#""answer":"wrong""#);
    let log = test.log();
    assert_eq!(log.matches(proved).count(), 1, "{log}");
    let path = test.folder.join(RUN).join("log.jsonl");
    fs::write(path, log.replace(proved, wrong)).unwrap();

    // The slow proof must have begun before the run stops, and nothing in the log says it. The
    // runner hears of the contradiction with the next message.
    let slow = submit_text(SLOW);
    test.default_step(&format!(
        "{}{{ {slow}}} &\nsleep 3\n({})\n{}hang\n",
        print(&[begun("session")]),
        check.trim_end(),
        print(&answer("b", 100, 10))
    ));
    let agents = test.folder.join(RUN).join("agents");
    check_contradiction_at_second_ctrl_c(&test, &name, || !agents.exists());
    let submitted = |line: &Line| match &line.event {
        Event::Called { call, .. } => json!(call).to_string().contains("rewrite slow"),
        _ => false,
    };
    assert!(test.lines().iter().any(submitted));
}

#[test]
fn ctrl_c_ends_the_wait_for_the_usage() {
    let mut test = Test::new("interrupt_usage", 1);
    test.script_usage("echo $$ >\"$0.id\"\nsleep 1000\n");
    let mut runner = in_another_process("interrupt_usage");
    let runner = runner.stdout(Stdio::piped()).stderr(Stdio::piped());
    let runner = runner.spawn().unwrap();
    let id = || fs::read_to_string(test.folder.join("claude.sh.id")).unwrap_or_default();
    wait_until(|| id().ends_with('\n'));
    let start = Instant::now();
    interrupt(&runner);
    let output = runner.wait_with_output().unwrap();
    // Much less than the time limit of the answer.
    assert!(start.elapsed() < Duration::from_secs(20));
    assert!(!output.status.success());
    let text = [output.stdout, output.stderr].concat();
    let text = String::from_utf8_lossy(&text);
    assert!(text.contains("stopped by Ctrl-C"), "{text}");
    assert!(!is_running(id().trim()));
    assert_eq!(test.log(), "");
}

#[test]
fn no_run_starts_without_setpriv() {
    let test = Test::new("no_setpriv", 1);
    let mut runner = in_another_process("no_setpriv");
    let output = runner.env("PATH", "/missing").output().unwrap();
    assert!(!output.status.success());
    let text = [output.stdout, output.stderr].concat();
    let text = String::from_utf8_lossy(&text);
    assert!(text.contains("cannot start `setpriv`"), "{text}");
    assert!(text.contains("util-linux"), "{text}");
    assert_eq!(test.log(), "");
}

#[test]
fn a_killed_runner_takes_its_agents_with_it() {
    let test = Test::new("killed", 1);
    test.step(FIRST, 0, &working(100, 10));
    let mut runner = in_another_process("killed").spawn().unwrap();
    // The exact output is the last thing that the agent says.
    wait_until(|| outputs(&test).last() == Some(&10));
    let agent = test.seen(FIRST, 0, "id").unwrap();
    assert!(is_running(&agent));
    let configuration = test.folder.join(RUN).join(format!("agents/{FIRST}.json"));
    let old_key = fs::read_to_string(&configuration).unwrap();
    // On Unix, this is SIGKILL.
    runner.kill().unwrap();
    runner.wait().unwrap();
    wait_until(|| !is_running(&agent));

    let keep = "cp \"$configuration\" \"$seen/configuration\"\n";
    test.step(FIRST, 1, &[keep, &*finished("done")].concat());
    let outcome = test.resume().unwrap();
    // The first process, the one that continues it, and the second round.
    assert_eq!(outcome.spent, 3.0 * 150.0);
    assert!(test.arguments(FIRST, 1).contains(&"--resume".into()));
    assert_eq!(test.failures(), [""; 0]);
    let new_key = test.seen(FIRST, 1, "configuration").unwrap();
    assert!(new_key.contains("Bearer") && new_key != old_key);
    assert!(!configuration.exists());
}

/// A script that starts the runner in the background makes it ignore SIGINT.
#[test]
fn a_runner_that_ignores_interrupts_can_still_interrupt_its_agents() {
    let test = Test::new("ignores", 1);
    let hears = "trap 'touch \"$seen/heard\"' INT\nkill -INT $$\n";
    test.step(FIRST, 0, &[hears, &*finished("done")].concat());
    let runner = in_another_process("ignores");
    // A shell cannot trap a signal that was ignored when it started, so this shows both.
    let mut shell = Command::new("sh");
    shell.args([
        "-c",
        "trap '' INT; grep SigIgn /proc/$$/status; exec \"$@\"",
        "sh",
    ]);
    shell.arg(runner.get_program()).args(runner.get_args());
    shell.envs(
        runner
            .get_envs()
            .filter_map(|(name, value)| Some((name, value?))),
    );
    let output = shell.output().unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(output.status.success(), "{text}");
    let ignored = text
        .lines()
        .next()
        .unwrap()
        .strip_prefix("SigIgn:")
        .unwrap();
    let ignored = u64::from_str_radix(ignored.trim(), 16).unwrap();
    assert_ne!(
        ignored & 2,
        0,
        "the runner must ignore signal 2 at its start"
    );
    assert!(test.seen(FIRST, 0, "heard").is_some());
}

#[test]
fn a_continued_runner_still_waits_for_the_limit() {
    let test = Test::new("killed_in_pause", 1);
    test.step(FIRST, 0, &refused_for(5));
    let mut runner = in_another_process("killed_in_pause").spawn().unwrap();
    let until = || {
        let pauses = test.pick(|event| match event {
            RunnerEvent::Paused { until, .. } => Some(until),
            _ => None,
        });
        pauses.first().copied()
    };
    wait_until(|| until().is_some() && !is_running_as(&test, FIRST, 0));
    runner.kill().unwrap();
    runner.wait().unwrap();
    test.resume().unwrap();
    let lines = test.lines();
    let sessions = lines
        .iter()
        .filter(|line| matches!(line.event, Event::Runner(RunnerEvent::Session { .. })));
    // The one that was refused, the one that continues it, and the second round.
    let times: Vec<_> = sessions.map(|line| line.milliseconds).collect();
    assert_eq!(times.len(), 3);
    assert!(times[1] >= until().unwrap());
}

fn is_running_as(test: &Test, agent: &str, process: usize) -> bool {
    test.seen(agent, process, "id")
        .is_none_or(|id| is_running(&id))
}

/// Starts the ignored tests, with a harmless program instead of the real Claude Code.
#[test]
fn the_tests_with_a_real_llm_need_permission() {
    let folder = folder("permission");
    fs::create_dir_all(&folder).unwrap();
    let claude = folder.join("claude");
    fs::write(&claude, "#!/bin/sh\n: >\"$0.called\"\n").unwrap();
    fs::set_permissions(&claude, fs::Permissions::from_mode(0o755)).unwrap();
    for value in [None, Some(""), Some("no"), Some("1")] {
        let mut tests = Command::new(env::current_exe().unwrap());
        tests.arg("--ignored").env_remove("VB_REAL_LLM");
        // Nothing else can be found, above all not the real one.
        tests
            .env("PATH", &folder)
            .env("VB_RUNS", folder.join("runs"));
        tests.envs(value.map(|value| ("VB_REAL_LLM", value)));
        let output = tests.output().unwrap();
        let text = String::from_utf8_lossy(&output.stdout);
        assert!(text.contains("2 passed; 2 failed"), "{value:?}: {text}");
        assert_eq!(text.matches("The designer must allow each run").count(), 2);
    }
    // With permission, but with a program that an update could change. It is ours here.
    let link = folder.join("link");
    let _ = fs::remove_file(&link);
    std::os::unix::fs::symlink(&claude, &link).unwrap();
    for program in [None, Some("claude".into()), Some(link)] {
        let mut tests = Command::new(env::current_exe().unwrap());
        tests.arg("--ignored").env("VB_REAL_LLM", "yes");
        tests
            .env("PATH", &folder)
            .env("VB_RUNS", folder.join("runs"))
            .env_remove("VB_CLAUDE");
        tests.envs(program.map(|program: PathBuf| ("VB_CLAUDE", program)));
        let output = tests.output().unwrap();
        let text = String::from_utf8_lossy(&output.stdout);
        assert_eq!(
            text.matches("VB_CLAUDE must be the full path").count(),
            2,
            "{text}"
        );
    }
    assert!(!folder.join("claude.called").exists() && !folder.join("runs").exists());
}

const WHOLE: &str = "whole";
const SECOND: &str = "round1-group2-agent1";
const THIRD: &str = "round1-group3-agent1";

/// Right, but no solver of ours finds it out in time.
const SLOW: &str = "rewrite slow
  (add (mul (and $a $b) (or $a $b)) (mul (and $a (xor $b -1)) (and $b (xor $a -1))))
  (mul $a $b)";

fn with_whole_run(mut test: Test) -> Test {
    test.settings.open.group_size = 1;
    test.settings.agents = 3;
    test.settings.budget = 2000.0;
    test.harness = harness::Settings::new(Duration::from_secs(10));
    test
}

/// Everything that can happen in one run, from the start to the report: right and wrong
/// rules, a proof that takes too long, an agent that crashes, a rate limit, a runner that
/// is killed, and a budget that is used up.
#[test]
fn a_whole_run() {
    let test = with_whole_run(Test::new(WHOLE, 3));
    let begin = print(&[begun("session")]);
    // The first agent learns from its mistakes.
    let first = [
        &submit_with("add", "SUB"),
        &submit_text(SLOW),
        &submit("add"),
    ];
    let first = first.map(String::as_str).concat();
    test.step(FIRST, 0, &[&*first, &finished("done")].concat());
    // A new agent takes over after the crash. It waits for a rate limit and continues.
    let mut answered = vec![begun("session")];
    answered.extend(answer("a", 100, 10));
    let crash = [&print(&answered), &*submit_with("sub", "ADD"), "exit 1\n"].concat();
    test.step(SECOND, 0, &crash);
    let replacement = "round1-group2-agent2";
    test.step(replacement, 0, &refused_for(2));
    test.step(
        replacement,
        1,
        &[&*submit("sub"), &working(100, 10)].concat(),
    );
    // The third one only works.
    test.step(THIRD, 0, &working(100, 10));

    let mut runner = in_another_process(WHOLE).spawn().unwrap();
    // All of them have said everything. The output comes last.
    let has_output = |name: &str, answers: u64| {
        test.events().iter().any(|event| match event {
            RunnerEvent::Tokens { agent, count } => {
                agent == name && count.total.output == 10 * answers
            }
            _ => false,
        })
    };
    wait_until(|| test.ends().len() == 1 && has_output(replacement, 1) && has_output(THIRD, 1));
    let ids = [(replacement, 1), (THIRD, 0)];
    let ids = ids.map(|(agent, process)| test.seen(agent, process, "id").unwrap());
    runner.kill().unwrap();
    runner.wait().unwrap();
    wait_until(|| !ids.iter().any(|id| is_running(id)));
    let before = test.log();

    // The next answer uses up the budget, and the agent is stopped before it does more.
    let late = [&print(&answer("b", 1500, 0)), "hang\n", &submit("and")].concat();
    test.step(THIRD, 1, &[&*begin, &late].concat());
    let outcome = test.resume().unwrap();
    // Nothing that was in the log is lost.
    assert!(test.log().starts_with(&before));
    assert!(outcome.is_budget_used);
    assert_eq!(outcome.spent, 4.0 * 150.0 + 1500.0);
    let report = outcome.to_string();
    for part in [
        "budget is used up",
        "no rule covers `and`",
        "Weighted tokens: 2100.",
    ] {
        assert!(report.contains(part), "{part} is missing in {report}");
    }
    for name in ["`add`", "`sub`"] {
        assert!(
            !report.contains(&format!("no rule covers {name}")),
            "{report}"
        );
    }
    // What is proved is written, and also says what is missing.
    let rules = test.folder.join("rules/toymin/run");
    let notice = fs::read_to_string(rules.join("INCOMPLETE.txt")).unwrap();
    assert!(notice.contains("no rule covers `and`"), "{notice}");
    let text = fs::read_to_string(rules.join("toymin.rules")).unwrap();
    assert_eq!(text.matches("select ").count(), 2, "{text}");

    // The agents continued as they should.
    assert!(test.failures().iter().eq(["exit code 1"]));
    for (agent, processes) in [(FIRST, 1), (SECOND, 1), (replacement, 2), (THIRD, 2)] {
        assert!(test.seen(agent, processes, "id").is_none());
        for process in 0..processes {
            let is_continued = test.arguments(agent, process).contains(&"--resume".into());
            assert_eq!(is_continued, process > 0, "{agent} {process}");
        }
    }
    let mut ends = test.ends();
    ends.sort();
    assert_eq!(
        ends,
        [
            "all entries are covered",
            "the agent has nothing more to do"
        ]
    );

    // The log has every call with its answer, the reasons of the refusals, and how long
    // the pause was.
    let mut calls = vec![];
    let mut answers = vec![];
    let mut reasons = vec![];
    let mut pause = None;
    for line in test.lines() {
        match line.event {
            Event::Called { .. } => calls.push(line.number),
            Event::Answered { call, refused, .. } => {
                answers.push(call);
                reasons.extend(refused);
            }
            Event::Runner(RunnerEvent::Paused { until, .. }) => pause = Some(until),
            Event::Runner(RunnerEvent::Unpaused) => {
                assert!(line.milliseconds >= pause.take().unwrap());
            }
            _ => {}
        }
    }
    answers.sort();
    assert_eq!((calls.len(), &calls), (5, &answers));
    reasons.sort();
    assert_eq!(reasons, [Reason::Wrong, Reason::Wrong, Reason::Unknown]);
    assert!(!test.log().contains("Bearer"));
    assert!(!test.folder.join(RUN).join("agents").exists());

    // The same budget gives the same report. Raising it lets the unfinished group end.
    assert_eq!(test.resume().unwrap(), outcome);
    assert!(test.seen(THIRD, 2, "id").is_none());
    let finished = test.resume_with_budget(Some(1e9)).unwrap();
    assert!(!finished.is_budget_used);
    assert!(rules.join("INCOMPLETE.txt").exists());
    let rules = fs::read_to_string(rules.join("toymin.rules")).unwrap();
    assert_eq!(rules.matches("select ").count(), 2, "{rules}");
    assert!(rules.contains("ADD rd=") && rules.contains("SUB rd=") && !rules.contains("slow"));
}

/// A small run with the real Claude Code and Haiku 5.5, with so many weighted tokens.
/// 100,000 are 1 cent. Nobody may start one unless the designer said so, also not
/// together with other ignored tests.
///
/// It is beside the logs of all other runs, and nothing deletes it, because it cost money.
///
/// `VB_CLAUDE` is the full path of the program with the version of this test, such as
/// `~/.local/share/claude/versions/VERSION`. `claude` is a link, which an update changes.
fn real(name: &str, entries: usize, budget: f64) -> Test {
    let allowed = env::var("VB_REAL_LLM").is_ok_and(|value| value == "yes");
    assert!(
        allowed,
        "this test calls a real LLM. The designer must allow each run: see docs/harnesses.md"
    );
    let open = Open { group_size: 1 };
    let program = env::var_os("VB_CLAUDE").map(PathBuf::from);
    let program = program.filter(|path| path.is_absolute() && !path.is_symlink());
    let settings = Settings::new(
        program.expect("VB_CLAUDE must be the full path of Claude Code, and not of a link"),
        "2.1.358",
        "claude-haiku-5-5",
        env::var("VB_EFFORT")
            .expect("the designer must choose VB_EFFORT")
            .parse()
            .unwrap(),
        budget,
        budget,
        open,
    );
    Test {
        folder: harness::default_folder().unwrap().join(name),
        settings: Settings {
            agents: 1,
            attempts: 1,
            // These runs are about the runner, and their logs are from before the search.
            search: false,
            // It pauses for a limit with a time. Otherwise, nobody wants to wait here.
            retry_after: LONG,
            give_up_after: LONG,
            ..settings.unwrap()
        },
        ..Test::at(name, entries)
    }
}

/// Starts the run, or continues it if it was stopped. A finished one only says again how
/// it ended, and costs nothing.
fn go_on(test: &Test) -> Outcome {
    println!("the log is in {}", test.folder.join(RUN).display());
    let outcome = match test.log().is_empty() {
        true => test.start(),
        false => test.resume(),
    };
    outcome.unwrap()
}

/// What must hold for each small run. The runner itself stops with an error if Claude Code
/// has another version, model or tool than ours.
fn check_real(test: &Test, outcome: &Outcome) {
    println!("{outcome}");
    assert_eq!(test.failures(), [""; 0]);
    assert!(test.log().contains("\"called\""), "no tool was called");
    // The last messages agree with the answers.
    assert_eq!(outcome.wrong_ends, 0);
    assert!(outcome.tokens.cache_write_5_minutes > 0);
    assert_eq!(outcome.tokens.cache_write_1_hour, 0);
    // Whether the thinking arrives, if there was any.
    let messages = test.pick(|event| match event {
        RunnerEvent::Message { message, .. } => {
            Some(serde_json::from_str::<Value>(&message).unwrap())
        }
        _ => None,
    });
    let parts = messages
        .iter()
        .filter_map(|message| message["message"]["content"].as_array());
    let texts = parts.flatten().filter_map(|part| part["thinking"].as_str());
    let characters: usize = texts.map(str::len).sum();
    let counts = messages
        .iter()
        .filter(|message| message["type"] == "result");
    let counts = counts.map(|end| &end["usage"]["output_tokens_details"]["thinking_tokens"]);
    let tokens: u64 = counts.filter_map(Value::as_u64).sum();
    println!("thinking: {tokens} tokens, and {characters} characters arrived");
    assert!(tokens == 0 || characters > 0, "the thinking was left out");
}

/// Costs about 3 cents at most, and one answer more. In a test with questions, one long
/// answer of Haiku cost almost 1 cent, so less could end before the first rule.
#[test]
#[ignore = "calls a real LLM, only if the designer allowed it"]
fn a_small_run_with_haiku() {
    let test = real("small-test-1", 2, 300_000.0);
    let outcome = go_on(&test);
    check_real(&test, &outcome);
    // One more answer can begin before the budget is checked again.
    assert!(outcome.spent < 1.5 * test.settings.budget);
    let rules = test.folder.join("rules/toymin/run/toymin.rules");
    println!("{}", fs::read_to_string(rules).unwrap());
}

/// The first agent was interrupted, went on in its session and left a note. After SIGINT,
/// it says how many tokens it used, unless its next answer began first: then the runner
/// kills it, so that it does not pay for that answer.
fn check_note_after_interrupt(test: &Test) -> Result<(), String> {
    #[derive(Debug, PartialEq)]
    enum Step {
        Start,
        /// An answer begins. The log has it as more input.
        Answer,
        /// The last message, with the tokens.
        End,
        Lost,
        Replaced {
            has_note: bool,
        },
    }
    let mut input = 0;
    let steps = test.pick(|event| match event {
        RunnerEvent::Session { agent, .. } if agent == FIRST => Some(Step::Start),
        RunnerEvent::Tokens { agent, count } if agent == FIRST => {
            let old = input;
            let Tokens {
                output: _,
                input: new,
                cache_read,
                cache_write_5_minutes,
                cache_write_1_hour,
            } = count.total;
            input = new + cache_read + cache_write_5_minutes + cache_write_1_hour;
            (input > old).then_some(Step::Answer)
        }
        RunnerEvent::Compared { agent, .. } if agent == FIRST => Some(Step::End),
        RunnerEvent::Lost { agent, .. } if agent == FIRST => Some(Step::Lost),
        RunnerEvent::Replaced { agent, note } if agent == FIRST => {
            println!("note: {note:?}");
            Some(Step::Replaced {
                has_note: note.is_some(),
            })
        }
        _ => None,
    });
    let processes: Vec<_> = steps.split(|step| *step == Step::Start).collect();
    let [[], first, second] = processes[..] else {
        return Err(format!("not two processes: {steps:?}"));
    };
    let is_right = match first {
        [Step::Answer, Step::End] => true,
        [Step::Answer, Step::Answer] => {
            println!("the next answer began before SIGINT, so the last message is missing");
            true
        }
        _ => false,
    };
    let left_a_note = matches!(
        second,
        [
            Step::Answer,
            ..,
            Step::End,
            Step::Replaced { has_note: true }
        ]
    );
    match is_right && left_a_note {
        true => Ok(()),
        false => Err(format!("not interrupted and continued: {steps:?}")),
    }
}

#[test]
fn an_interrupted_agent_can_have_begun_its_next_answer() {
    let mut next = answer("b", 200, 10);
    next.truncate(1);
    // The signal arrives, but only after the request for the next answer.
    let begins = long(100);
    let begins = [
        "trap 'touch \"$steps/stopped\"' INT\n",
        begins.strip_suffix("hang\n").unwrap(),
        "wait_for stopped\n",
        &print(&next),
        "hang\n",
    ];
    let silent = long(100).replace(&ended("interrupted", 100, 0).to_string(), "");
    for (name, first, is_right) in [
        ("in_time", long(100), true),
        ("begins", begins.concat(), true),
        ("silent", silent, false),
    ] {
        let mut test = Test::new(&format!("interrupted_{name}"), 1);
        // Every agent is replaced after its note, until the budget ends the run.
        test.settings.budget = 1000.0;
        test.settings.conversation = Some(Conversation {
            note_at: 1,
            end_at: 90_000,
        });
        test.step(FIRST, 0, &first);
        test.step(FIRST, 1, &finished("a note"));
        test.start().unwrap();
        let result = check_note_after_interrupt(&test);
        assert_eq!(result.is_ok(), is_right, "{name}: {result:?}");
    }
}

/// Every agent is stopped after its first calls, writes a note, and is replaced, until the
/// budget stops the run. Costs about 2 cents at most, and one answer more.
#[test]
#[ignore = "calls a real LLM, only if the designer allowed it"]
fn haiku_continues_after_it_was_stopped() {
    let mut test = real("small-test-2", 1, 200_000.0);
    test.settings.conversation = Some(Conversation {
        note_at: 1,
        end_at: 90_000,
    });
    let outcome = go_on(&test);
    check_real(&test, &outcome);
    if let Err(error) = check_note_after_interrupt(&test) {
        panic!("{error}");
    }
}
