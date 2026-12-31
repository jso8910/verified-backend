//! A complete practice of `vb run optimization` with the scripted client, so without an LLM: one
//! round with two agents, Ctrl-C after a change was accepted, `--continue`, the final report,
//! and `--continue` once more. The runner is in another process, because of Ctrl-C.
use std::{
    env,
    path::PathBuf,
    process::{Child, Command},
    thread,
    time::Duration,
};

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

/// Programs compare with constants, and the hand-written rules put each one into a register.
const RULES: &str = "\
select ltu_constant
  (ltu $a #c)
  SLTIU rd=$dst ra=$a imm=c

select lts_constant
  (lts $a #c)
  SLTI rd=$dst ra=$a imm=c";

/// What another process does with the folder of all runs.
fn work(logs: &Path, more: &str, is_real: bool) -> Result<String, String> {
    let options = format!(
        "--claude {CLIENT} --claude-version {VERSION} --model {MODEL} --effort xhigh \
         --budget 100000 --report-reserve 1000 --round-budget 100 --area-limit 5000 \
         --orchestrator-limit 10000 --rounds 1 --agents 2 --agents-per-round 2 --message-at 80 \
         --attempts 2 --stuck-seconds 7200 --stop-seconds 20 --seconds 60 {more}"
    );
    let options = Options::parse(PLACE, &options.split_whitespace().collect::<Vec<_>>())?;
    let model = common::model("toymin");
    let finished = logs.join("rules");
    let folders = (logs, &*finished);
    let interrupts = Interrupts::listen()?;
    interrupts.end_at_second(|| {
        options.settings.check_client(&interrupts)?;
        if is_real {
            let visible = visible_programs(Path::new(VISIBLE))?;
            let number = measured::compiler::machine_number(model.abi.elf.machine);
            return options.work(model, number, folders, &visible, &interrupts);
        }
        let own = logs.join(format!("process-{}", process::id()));
        fs::create_dir(&own).unwrap();
        let (stand_in, measuring) = measured::measuring(model, &own);
        let faster = measured::program(measured::RUNS - 1, measured::OTHERS, 0);
        stand_in.write("with/ltu_constant", faster);
        let builtins = stand_in.compiler.source.join(BUILTINS);
        fs::create_dir_all(&builtins).unwrap();
        fs::write(builtins.join("a.c"), "1").unwrap();
        options.let_agents_work(model, folders, &measuring, &interrupts)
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
    let (name, text) = match work(&logs, &more, env::var_os(IS_REAL).is_some()) {
        Ok(report) => ("report", report),
        Err(error) => ("error", error),
    };
    fs::write(logs.join(name), text).unwrap();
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

fn practice(name: &str, is_real: bool) {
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
            &ends,
        ],
    );

    let mut runner = practice.start("");
    // Building the real compiler and measuring all programs take long.
    while !practice.steps().join("accepted").exists() {
        assert_eq!(runner.try_wait().unwrap(), None, "it has ended too early");
        thread::sleep(Duration::from_millis(50));
    }
    interrupt(&runner);
    assert!(status_of_stopped(&mut runner).success());
    let error = practice.text("error", "report");
    assert_eq!(error, "stopped by Ctrl-C. Use --continue to resume the run");
    let is_agent = |event: &Event| matches!(event, Event::Runner(RunnerEvent::Agent { .. }));
    assert_eq!(practice.count(is_agent), 3);

    practice.step(&orchestrator, 1, &[WAIT_FOR_ALL, &end_run()]);
    practice.step(&improves, 1, &[&ends]);
    practice.step(&reports, 0, &[&write_report()]);
    let report = practice.continues();
    println!("{report}");
    for expected in [
        "The orchestrator has ended it, and the final report is written.",
        "changed files.",
        "Accepted (1):",
        "submission 1 of round1-group2-agent1",
        "Reports below that complain about areas: 1.",
        "There is nothing to do for shifts.",
        "the last note",
        "the report",
    ] {
        assert!(report.contains(expected), "{expected} is missing");
    }
    let is_change = |event: &Event| matches!(event, Event::Changed(_));
    let is_report = |event: &Event| {
        matches!(
            event,
            Event::Optimization(OptimizationEvent::ReportWritten { .. })
        )
    };
    assert_eq!(
        (practice.count(is_agent), practice.count(is_change)),
        (4, 1)
    );

    // Nobody starts again after the end.
    let again = practice.continues();
    assert!(again.contains("the final report is written"), "{again}");
    assert_eq!(
        (practice.count(is_agent), practice.count(is_report)),
        (4, 1)
    );
}

#[test]
fn a_practice_from_the_start_to_the_final_report() {
    practice("practice", false);
}

/// The same with the real compiler, simulator and Clang, and the visible half of the benchmark.
#[test]
#[ignore = "builds LLVM, on the server: cargo test -p cli --bin vb -- --ignored a_real_practice"]
fn a_real_practice() {
    practice("practice-real", true);
}
