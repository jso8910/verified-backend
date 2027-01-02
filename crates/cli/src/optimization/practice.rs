//! A complete practice of `vb run optimization` with the scripted client, so without an LLM:
//! Ctrl-C while the tool tries the rules of the start, `--continue`, one
//! round with two agents, Ctrl-C after a change was accepted, `--continue`, the final report,
//! and `--continue` once more. The runner is in another process, because of Ctrl-C. Another
//! practice has checks that never end.
use std::{
    env,
    path::PathBuf,
    process::{Child, Command, ExitStatus},
    thread,
    time::{Duration, Instant},
};

use anyhow::Error;
use harness::log::{Event, OptimizationEvent, RunnerEvent};
use serde_json::json;

use super::*;

#[allow(dead_code, reason = "the tests of the server need more of it")]
#[path = "../../../server/tests/common/mod.rs"]
mod client;
#[allow(dead_code, reason = "the tests of the runner need more of it")]
#[path = "../../../runner/tests/swarm/scripted.rs"]
mod scripted;
use scripted::*;

const PLACE: &str = "run/practice";
const FOLDER: &str = "VB_TEST_PRACTICE";
const MORE: &str = "VB_TEST_MORE";
const IS_REAL: &str = "VB_TEST_IS_REAL";

/// The rule of the start that the tool removes.
const BAD: &str = "lts";
/// If the folder of all runs has this file, the stand-in of the next process gets it.
const HOLD: &str = "hold-without-eq";

/// Programs compare with constants, and the hand-written rules put each one into a register.
const RULES: &str = "\
select ltu_constant
  (ltu $a #c)
  SLTIU rd=$dst ra=$a imm=c

select lts_constant
  (lts $a #c)
  SLTI rd=$dst ra=$a imm=c";

/// The solver gets a new question for each step from a large constant to a small one. Nobody has
/// seen the end of a check with these three.
const SLOW: &str = "\
rewrite mul_even
  (mul $a #c)
  if (c > 1) && ((c & 1) == 0)
  (shl (mul $a #(c >> 1)) 1)

rewrite mul_odd
  (mul $a #c)
  if c > 1 && (c & 1) == 1
  (add (mul $a #(c - 1)) $a)

rewrite mul_negative
  (mul $a #c)
  if (c < -1) && (c > -2147483648)
  (sub (value 0) (mul $a #(0 - c)))";

/// What another process does with the folder of all runs.
fn work<'m>(
    (model, calculations): (&'m TargetModel<'m>, &Arc<Calculations<'m>>),
    (logs, more, is_real): (&Path, &str, bool),
) -> Result<String, String> {
    let options = format!(
        "--claude {CLIENT} --claude-version {VERSION} --model {MODEL} --effort xhigh \
         --budget 100000 --report-reserve 1000 --round-budget 100 --area-limit 5000 \
         --orchestrator-limit 10000 --rounds 1 --agents 2 --agents-per-round 2 --message-at 80 \
         --attempts 2 --stuck-seconds 7200 --stop-seconds 20 --seconds 60 {more}"
    );
    let options = Options::parse(PLACE, &options.split_whitespace().collect::<Vec<_>>())?;
    let finished = logs.join("rules");
    let folders = (logs, &*finished);
    let interrupts = Interrupts::listen()?;
    if let Some(report) = options.end_again(model, folders)? {
        return Ok(report);
    }
    interrupts.end_at_second(|| {
        options.settings.check_client(&interrupts)?;
        if is_real {
            let visible = visible_programs(Path::new(VISIBLE))?;
            let number = measured::compiler::machine_number(model.abi.elf.machine);
            let model = (model, calculations);
            return options.work(model, number, folders, &visible, &interrupts);
        }
        let own = logs.join(format!("process-{}", process::id()));
        fs::create_dir(&own).unwrap();
        let (stand_in, measuring) = measured::measuring(model, &own);
        let faster = measured::program(measured::RUNS - 1, measured::OTHERS, 0);
        stand_in.write("with/ltu_constant", faster);
        let slower = measured::program(measured::RUNS + 1, measured::OTHERS, 0);
        stand_in.write(&format!("with/{BAD}"), slower);
        if fs::remove_file(logs.join(HOLD)).is_ok() {
            stand_in.write(HOLD, "");
        }
        let builtins = stand_in.compiler.source.join(BUILTINS);
        fs::create_dir_all(&builtins).unwrap();
        fs::write(builtins.join("a.c"), "1").unwrap();
        options.let_agents_work((model, calculations), folders, &measuring, &interrupts)
    })
}

#[test]
#[ignore = "another test starts it"]
fn practice_in_another_process() {
    let Ok(logs) = env::var(FOLDER) else {
        return;
    };
    let logs = PathBuf::from(logs);
    let more = env::var(MORE).unwrap();
    let is_real = env::var_os(IS_REAL).is_some();
    // As `main`, which writes the report or the error.
    let ended = with_calculations(common::model("toymin"), |model, calculations| {
        let result = work((model, calculations), (&logs, &more, is_real));
        let (name, text) = match &result {
            Ok(report) => ("report", report),
            Err(error) => ("error", error),
        };
        fs::write(logs.join(name), text).unwrap();
        result.map(drop).map_err(Error::msg)
    });
    // Only with a calculation that still goes on, the process has ended before this.
    drop(ended);
}

struct Practice {
    logs: PathBuf,
    is_real: bool,
}

impl Practice {
    fn steps(&self) -> PathBuf {
        self.logs.join(base::RUN).join("steps")
    }

    /// What the process with this number of this agent does.
    fn step(&self, agent: &str, process: usize, script: &[&str]) {
        let file = self.steps().join(format!("{agent}.{process}.sh"));
        fs::write(file, script.concat()).unwrap();
    }

    fn start(&self, more: &str) -> Child {
        let mut command = Command::new(env::current_exe().unwrap());
        let (_, module) = module_path!().split_once("::").unwrap();
        let test = format!("{module}::practice_in_another_process");
        command.args(["--exact", &test, "--ignored", "--nocapture"]);
        command.env(FOLDER, &self.logs).env(MORE, more);
        if self.is_real {
            command.env(IS_REAL, "1");
        }
        command.spawn().unwrap()
    }

    /// The text that the process has written into this file, and not into the other one.
    fn text(&self, name: &str, other: &str) -> String {
        let other = fs::read_to_string(self.logs.join(other));
        assert!(other.is_err(), "{other:?}");
        let file = self.logs.join(name);
        let text = fs::read_to_string(&file).unwrap();
        fs::remove_file(file).unwrap();
        text
    }

    fn continues(&self) -> String {
        assert!(self.start("--continue").wait().unwrap().success());
        self.text("report", "error")
    }

    fn count(&self, is_it: impl Fn(&Event) -> bool) -> usize {
        let lines = lines_in(&self.logs.join(PLACE)).unwrap();
        lines.iter().filter(|line| is_it(&line.event)).count()
    }
}

/// Waits until the process has ended by itself.
fn status(runner: &mut Child) -> ExitStatus {
    let start = Instant::now();
    loop {
        if let Some(status) = runner.try_wait().unwrap() {
            return status;
        }
        if start.elapsed() > 2 * LONG {
            runner.kill().unwrap();
            panic!("it does not end");
        }
        thread::sleep(Duration::from_millis(50));
    }
}

/// Q579: an optimization that stands still goes on, and no calculation that was given up keeps
/// the process from its end.
#[test]
fn checks_that_never_end_do_not_stop_an_optimization() {
    let logs = base::base("practice-slow");
    let practice = Practice {
        logs,
        is_real: false,
    };
    prepare(&practice.steps());
    let [orchestrator, agent, reports] =
        [1, 2, 3].map(|group| format!("round1-group{group}-agent1"));
    let waits = print(&[begun("session")]);
    let areas = start_agent("products", &["(mul _ _)", "(mul _ #_)"]);
    practice.step(&orchestrator, 0, &[&waits, &areas, WAIT_FOR_ALL]);
    let note = json!({ "name": "idea", "text": "Shifts and sums." });
    let submit = |rules: &str| {
        let change = json!({ "rules": rules, "replaces": [], "note": "idea" });
        format!("call submit_change '{change}'\n")
    };
    let write = format!("{waits}call write_notes '{note}'\n");
    practice.step(&agent, 0, &[&write, &submit(SLOW)]);

    // No limit that matters here, and a log from before there was one. Only the start says that
    // the tool removes no rules.
    let mut runner = practice.start("--check-seconds 5000 --keep-start-rules");
    let is_submission = |event: &Event| {
        matches!(
            event,
            Event::Optimization(OptimizationEvent::Submitted { .. })
        )
    };
    let log = practice.logs.join(PLACE).join("log.jsonl");
    while !log.exists() || practice.count(is_submission) == 0 {
        assert_eq!(runner.try_wait().unwrap(), None, "it has ended too early");
        thread::sleep(Duration::from_millis(50));
    }
    interrupt(&runner);
    thread::sleep(Duration::from_secs(1));
    interrupt(&runner);
    assert_eq!(status(&mut runner).code(), Some(130));
    let text = fs::read_to_string(&log).unwrap();
    let limit = |seconds: u64| format!(",\"check_limit\":{{\"nanos\":0,\"secs\":{seconds}}}");
    assert!(text.contains(&limit(5000)), "{text}");
    fs::write(&log, text.replace(&limit(5000), "")).unwrap();

    // The check starts again by itself, and now it ends. Ctrl-C comes while its calculation
    // still goes on.
    let hears = r#"
until grep -qF 'the check took too long' "$seen/work_list" 2>/dev/null; do
    call work_list '{"submission": 1}'
    sleep 0.2
done
touch "$steps/refused"
hang
"#;
    practice.step(&orchestrator, 1, &[&waits, WAIT_FOR_ALL]);
    practice.step(&agent, 1, &[&waits, hears]);
    let mut runner = practice.start("--continue --check-seconds 5");
    while !practice.steps().join("refused").exists() {
        assert_eq!(runner.try_wait().unwrap(), None, "it has ended too early");
        thread::sleep(Duration::from_millis(50));
    }
    interrupt(&runner);
    assert_eq!(status(&mut runner).code(), Some(1));
    let error = practice.text("error", "report");
    assert_eq!(error, "stopped by Ctrl-C. Use --continue to resume the run");

    // With too many of them, the run stops by itself.
    let renamed = |number: usize| submit(&SLOW.replace("mul_", &format!("mul{number}_")));
    practice.step(&orchestrator, 2, &[&waits, WAIT_FOR_ALL]);
    let all: String = (0..4).map(renamed).collect();
    practice.step(&agent, 2, &[&waits, &all, "hang\n"]);
    let mut runner = practice.start("--continue --check-seconds 2");
    assert_eq!(status(&mut runner).code(), Some(1));
    let error = practice.text("error", "report");
    assert!(error.starts_with("4 checks took too long"), "{error}");

    // The report is complete, although a calculation goes on at the end.
    practice.step(&orchestrator, 3, &[&waits, WAIT_FOR_ALL, &end_run()]);
    practice.step(&agent, 3, &[&waits, &submit(SLOW), &finished("done")]);
    practice.step(&reports, 0, &[&write_report()]);
    let mut runner = practice.start("--continue --check-seconds 3");
    assert_eq!(status(&mut runner).code(), Some(0));
    let report = practice.text("report", "error");
    assert!(report.contains("the final report is written"), "{report}");
    let text = fs::read_to_string(&log).unwrap();
    for (seconds, count) in [(5000, 0), (5, 1), (2, 1), (3, 1)] {
        assert_eq!(text.matches(&limit(seconds)).count(), count, "{seconds}");
    }
    assert_eq!(
        practice.count(|event| matches!(event, Event::Changed(_))),
        0
    );
    for wrong in ["tool_failed", "contradiction"] {
        assert!(!text.contains(wrong), "{wrong}");
    }
}

fn practice(name: &str, is_real: bool, shows_shares: bool) {
    let logs = base::base(name);
    let practice = Practice { logs, is_real };
    prepare(&practice.steps());
    let [orchestrator, improves, looks, reports] =
        [1, 2, 3, 4].map(|group| format!("round1-group{group}-agent1"));
    let waits = print(&[begun("session")]);
    practice.step(
        &orchestrator,
        0,
        &[
            &waits,
            &start_agent("comparisons", &["(ltu _ _)", "(lts _ _)"]),
            &start_agent("shifts", &["(shl _ _)", "(shl _ #_)"]),
            WAIT_FOR_ALL,
        ],
    );
    let note = json!({ "name": "idea", "text": "Compare with constants at once." });
    let change = json!({ "rules": RULES, "replaces": [], "note": "idea" });
    let accept = r#"
until grep -qF '"is_accepted":true' "$seen/accept" 2>/dev/null; do
    call work_list '{}'
    if grep -qF '"state":"measured"' "$seen/work_list"; then
        call accept '{"submission": 1}'
    fi
    sleep 0.2
done
touch "$steps/accepted"
hang
"#;
    practice.step(
        &improves,
        0,
        &[
            &waits,
            &format!("call write_notes '{note}'\ncall submit_change '{change}'\n"),
            accept,
        ],
    );
    let report = json!({ "kind": "areas", "text": "There is nothing to do for shifts." });
    let ends = finished("done");
    practice.step(
        &looks,
        0,
        &[
            &format!("call list_rules '{{}}'\ncall report_problem '{report}'\n"),
            match shows_shares {
                true => "call time_shares '{}'\n",
                false => "",
            },
            &ends,
        ],
    );

    let is_agent = |event: &Event| matches!(event, Event::Runner(RunnerEvent::Agent { .. }));
    let is_change = |event: &Event| matches!(event, Event::Changed(_));
    let is_tried = |event: &Event| {
        matches!(
            event,
            Event::Optimization(OptimizationEvent::TriedWithout(_))
        )
    };
    let mut more = match shows_shares {
        true => SHARES,
        false => "",
    };
    if !is_real {
        fs::write(practice.logs.join(HOLD), "").unwrap();
        let mut runner = practice.start(more);
        let own = practice.logs.join(format!("process-{}", runner.id()));
        let stand_in = own.join("stand-in");
        while !stand_in.join("measuring").exists() {
            assert_eq!(runner.try_wait().unwrap(), None, "it has ended too early");
            thread::sleep(Duration::from_millis(50));
        }
        interrupt(&runner);
        fs::remove_file(stand_in.join(HOLD)).unwrap();
        // The measurements that run now still end.
        assert!(status(&mut runner).success());
        let error = practice.text("error", "report");
        assert_eq!(error, "stopped by Ctrl-C. Use --continue to resume the run");
        assert_eq!(practice.count(is_agent), 0);
        more = "--continue";
    }
    let mut runner = practice.start(more);
    // Building the real compiler and measuring all programs take long.
    while !practice.steps().join("accepted").exists() {
        assert_eq!(runner.try_wait().unwrap(), None, "it has ended too early");
        thread::sleep(Duration::from_millis(50));
    }
    interrupt(&runner);
    assert!(status_of_stopped(&mut runner).success());
    let error = practice.text("error", "report");
    assert_eq!(error, "stopped by Ctrl-C. Use --continue to resume the run");
    assert_eq!(practice.count(is_agent), 3);
    let changes = practice.count(is_change);
    if !is_real {
        // All three, and the other two again after the first change. Ctrl-C loses none of them.
        assert_eq!((practice.count(is_tried), changes), (5, 2));
    }

    practice.step(&orchestrator, 1, &[WAIT_FOR_ALL, &end_run()]);
    practice.step(&improves, 1, &[&ends]);
    practice.step(&reports, 0, &[&write_report()]);
    // After Ctrl-C, there are no files, and only an agent can go on.
    let scope = cli::unseen::PUBLIC;
    let files = harness::files_of(&practice.logs.join("rules"), "toymin", PLACE);
    let final_rules = |more: &[&str]| -> Checked<String> {
        let mut command = FinalRules::parse(PLACE, more).map_err(Error::msg)?;
        let isa = command.read_log(&scope, &practice.logs)?;
        assert_eq!(isa, "toymin");
        let folders = (&*practice.logs, &*practice.logs.join("rules"));
        command
            .write(common::model("toymin"), folders)
            .map_err(Error::msg)
    };
    assert!(!files.exists());
    let error = final_rules(&[]).unwrap_err().to_string();
    assert!(error.contains("--continue"), "{error}");
    assert!(!files.exists());
    no_agent_starts_after_a_contradiction(&practice);
    assert_eq!(practice.count(is_agent), 3);
    assert!(!files.exists());
    let report = practice.continues();
    println!("{report}");
    for expected in [
        "The orchestrator has ended it, and the final report is written.",
        "changed files.",
        "Its rules are in rules/toymin/run.practice, with their proofs.",
        "Accepted (1):",
        "submission 1 of round1-group2-agent1",
        "Reports below that complain about areas: 1.",
        "There is nothing to do for shifts.",
        "the last note",
        "the report",
    ] {
        assert!(report.contains(expected), "{expected} is missing");
    }
    let is_report = |event: &Event| {
        matches!(
            event,
            Event::Optimization(OptimizationEvent::ReportWritten { .. })
        )
    };
    assert_eq!(
        (practice.count(is_agent), practice.count(is_change)),
        (4, changes)
    );

    // The first start alone decides, because only that one had the option.
    let about = match shows_shares {
        true => "Agents and the orchestrator had `time_shares`",
        false => "Nobody had `time_shares`",
    };
    assert!(report.contains(about), "{report}");
    for line in lines_in(&practice.logs.join(PLACE)).unwrap() {
        if let Event::Runner(RunnerEvent::Agent {
            agent,
            system,
            tools,
            ..
        }) = line.event
        {
            let hears = shows_shares && agent != reports;
            for text in [system, tools] {
                for tool in ["time_shares", "pattern_cycles"] {
                    assert_eq!(text.contains(tool), hears, "{agent}: {tool}");
                }
            }
        }
    }

    // Nobody starts again after the end.
    let again = practice.continues();
    assert!(again.contains("the final report is written"), "{again}");
    assert_eq!(
        (practice.count(is_agent), practice.count(is_report)),
        (4, 1)
    );
    // Each start adds a line to the log, so only the time can be another one.
    let without_time = |report: &str| -> Vec<String> {
        let lines = report.lines().filter(|line| !line.starts_with("Time from"));
        lines.map(str::to_owned).collect()
    };
    assert_eq!(without_time(&again), without_time(&report));
    let mut raised = practice.start("--continue --raise-budget-to 200000");
    assert!(raised.wait().unwrap().success());
    let error = practice.text("error", "report");
    assert!(
        error.contains("only a run stopped by its budget"),
        "{error}"
    );
    check_files(&practice, &files);

    // The same files without an LLM, also if the tools of a measurement are others now, and
    // although the log is from before an optimization wrote its rules.
    let log = practice.logs.join(PLACE).join("log.jsonl");
    let whole = fs::read_to_string(&log).unwrap();
    let old: String = whole
        .split_inclusive('\n')
        .take_while(|line| !line.contains("\"event\":{\"proved_again\""))
        .collect();
    assert!(old.len() < whole.len() && old.contains("report_written"));
    let (first, others) = old.split_once('\n').unwrap();
    let mut first: serde_json::Value = serde_json::from_str(first).unwrap();
    let versions = first["event"]["optimizes"]["versions"].as_object_mut();
    for version in versions.unwrap().values_mut() {
        *version = "another".into();
    }
    // The limit of a later start counts.
    first["event"]["optimizes"]["proof_seconds"] = json!(7.0);
    let old = format!("{first}\n{others}");
    let names = ["toymin.rules", "toymin.proofs"];
    let read = || names.map(|name| fs::read_to_string(files.join(name)).unwrap());
    let before = read();
    fs::remove_dir_all(&files).unwrap();

    // If its budget was used up, it writes them too, but stays open.
    let number = old.lines().count();
    let event = json!({ "runner": "budget_stopped" });
    let used = json!({ "number": number, "milliseconds": 0, "event": event });
    fs::write(&log, format!("{old}{used}\n")).unwrap();
    for _ in 0..2 {
        let text = final_rules(&[]).unwrap();
        assert!(text.contains("with their proofs."), "{text}");
        assert_eq!(read(), before);
        let is_end = |event: &Event| matches!(event, Event::Ending | Event::Finished);
        assert_eq!(practice.count(is_end), 0);
    }
    fs::remove_dir_all(&files).unwrap();

    // As for `vb breakdown`, an error quotes nothing of such a log.
    fs::write(&log, format!("{}\n{old}", cli::unseen::WARNING_NAMES[0])).unwrap();
    assert!(cli::unseen::is_protected(&final_rules(&[]).unwrap_err()));

    fs::write(&log, old).unwrap();
    let mut command = FinalRules::parse(PLACE, &[]).unwrap();
    command.read_log(&scope, &practice.logs).unwrap();
    assert_eq!(command.settings.proof_limit, Duration::from_secs(60));
    let breakdown = |finished: &Path| {
        let (text, problem) =
            cli::breakdown::breakdown_with(&scope, &practice.logs, PLACE, None, finished).unwrap();
        (text, problem)
    };
    let finished = practice.logs.join("rules");
    let (text, problem) = breakdown(&finished);
    assert!(text.contains("has written no files yet"), "{text}");
    assert_eq!(problem, None);
    {
        let _lock = harness::log::Log::open(&practice.logs.join(PLACE)).unwrap();
        assert!(final_rules(&[]).is_err());
    }
    let again = final_rules(&["--seconds", "60"]).unwrap();
    assert!(again.contains("the final report is written"), "{again}");
    assert_eq!(read(), before);
    check_files(&practice, &files);
    assert_eq!(practice.count(|event| matches!(event, Event::Finished)), 1);
    // For a log that is finished, it only looks whether the files are there.
    final_rules(&[]).unwrap();
    assert_eq!(read(), before);

    // A contradiction that is found later makes them useless.
    let proofs = files.join(names[1]);
    fs::write(
        &proofs,
        before[1].replacen(" proved ", " wrong contradicted ", 1),
    )
    .unwrap();
    generate_from(&files).unwrap_err();
    fs::write(
        &proofs,
        before[1].replacen("llm:run/practice", "hand-written", 1),
    )
    .unwrap();
    generate_from(&files).unwrap_err();
    let (text, problem) = breakdown(&finished);
    assert!(
        text.contains("does not match") || text.contains("do not match"),
        "{text}"
    );
    assert!(problem.unwrap().contains("does not count"));

    // Nobody hears why if another log of the chain is protected.
    let of_run = practice.logs.join(base::RUN).join("log.jsonl");
    let text = fs::read_to_string(&of_run).unwrap();
    fs::write(&of_run, format!("{text}{}\n", programs::unseen::MARK)).unwrap();
    let error = cli::breakdown::breakdown_with(&scope, &practice.logs, PLACE, None, &finished);
    assert!(cli::unseen::is_protected(&error.map(drop).unwrap_err()));
}

/// Q605: another optimization has found the accepted rule contradicted, with other names.
/// Afterwards, its folder is gone.
fn no_agent_starts_after_a_contradiction(practice: &Practice) {
    let rule = "select other\n  (ltu $x #k)\n  SLTIU rd=$dst ra=$x imm=k";
    let why = json!({ "contradicted": [{ "rule": rule, "reason": "two answers" }] });
    let other = practice.logs.join(base::RUN).join("other");
    let mut log = harness::log::Log::open(&other).unwrap().0;
    log.append(serde_json::from_value(why).unwrap()).unwrap();
    drop(log);
    let own = practice.logs.join(PLACE).join("log.jsonl");
    let before = fs::read_to_string(&own).unwrap();
    assert!(practice.start("--continue").wait().unwrap().success());
    let error = practice.text("error", "report");
    for part in ["run/practice does not go on", "two answers"] {
        assert!(error.contains(part), "{error}");
    }
    assert_eq!(fs::read_to_string(&own).unwrap(), before);
    fs::remove_dir_all(other).unwrap();
}

/// `vb generate` without any `--allow`.
fn generate_from(files: &Path) -> Checked<()> {
    let source = cli::rule_files::RuleSource {
        directory: files,
        allowed: proofs::Allowed::default(),
        only_required: false,
        ask: None,
    };
    let (rules, _) = source.read(&cli::unseen::PUBLIC, common::model("toymin"))?;
    assert!(rules.rules.iter().any(|rule| rule.name == "ltu_constant"));
    Ok(())
}

/// Each rule of the files is proved, and its origin is that of the log.
fn check_files(practice: &Practice, files: &Path) {
    generate_from(files).unwrap();
    let finished = practice.logs.join("rules");
    let scope = cli::unseen::PUBLIC;
    let (text, problem) =
        cli::breakdown::breakdown_with(&scope, &practice.logs, PLACE, None, &finished).unwrap();
    assert!(
        text.contains("The origins were compared with the log"),
        "{text}"
    );
    assert_eq!(problem, None);
    let proofs = fs::read_to_string(files.join("toymin.proofs")).unwrap();
    for (origin, count) in [(" llm:run/practice\n", 2), (" hand-written\n", 0)] {
        assert_eq!(proofs.matches(origin).count(), count, "{origin}");
    }
}

#[test]
fn a_practice_from_the_start_to_the_final_report() {
    practice("practice", false, false);
}

#[test]
fn a_practice_with_the_shares_of_the_rules() {
    practice("practice-shares", false, true);
}

/// The same with the real compiler, simulator and Clang, and the visible half of the benchmark.
#[test]
#[ignore = "builds LLVM, on the server: cargo test -p cli --bin vb -- --ignored a_real_practice"]
fn a_real_practice() {
    practice("practice-real", true, false);
}

#[test]
#[ignore = "as `a_real_practice`, whose name fits both"]
fn a_real_practice_with_the_shares_of_the_rules() {
    practice("practice-real-shares", true, true);
}
