//! Starts the agents of a run, which are processes of Claude Code. Counts their tokens,
//! keeps the budget, and stops and continues them. It contains no text for an LLM.
//!
//! - [`Job`] starts or continues a run, until its work is done or its budget is used up.
//! - `swarm` decides what each agent does next.
//! - `process` starts and stops one process, and [`messages`] reads what it prints.
//! - [`tokens`] counts, and `progress` is everything that the log says about the agents.
//!
//! `docs/harnesses.md` describes the design.
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    time::Duration,
};

use harness::{
    Run,
    log::{RunnerEvent, Tokens},
};
use model::TargetModel;
use rules::work_list::{State, WorkList};
use server::serve;

pub mod models;
mod progress;
mod report;
mod swarm;

pub mod messages;
pub mod process;
pub mod tokens;

use process::{CacheTime, Files};
use progress::{Began, Progress};
use swarm::{Stop, Swarm};
use tokens::Weights;

/// [`Settings::new`] has the values that are decided.
#[derive(Clone, Debug)]
pub struct Settings {
    /// The program of Claude Code, and the only version that it may have.
    pub program: PathBuf,
    pub version: String,
    /// The full name.
    pub model: String,
    pub weights: Weights,
    /// 5 minutes, unless measurements show that an hour is cheaper.
    pub cache: CacheTime,
    /// Weighted tokens for the whole run.
    pub budget: f64,
    /// Weighted tokens for each entry. A group has the limits of its entries together.
    pub entry_limit: f64,
    /// A second limit for each process, which Claude Code itself keeps
    /// (`--max-budget-usd`). It still works if the runner counts wrongly. Which value is
    /// right for a real run is not decided.
    pub process_dollars: Option<f64>,
    /// How many agents work at once.
    pub agents: usize,
    /// If there is none, Claude Code shortens long conversations by itself.
    pub conversation: Option<Conversation>,
    /// After a rate limit without a time, one agent tries again after this time.
    pub retry_after: Duration,
    /// And after this time without success, the run stops. It can be continued.
    pub give_up_after: Duration,
    pub open: Open,
}

/// The settings that the designer has not decided yet, so they have no value here.
#[derive(Clone, Debug)]
pub struct Open {
    /// The highest number of entries in a group.
    pub group_size: usize,
    /// An agent without a message and without a running call for this time is stuck.
    pub stuck_after: Duration,
    /// After so many crashed or stuck processes, the entries of a group are unsolved.
    pub attempts: usize,
    /// How long a process may take to end by itself before it is killed.
    pub stop_time: Duration,
}

impl Settings {
    /// "The runner" and "Harnesses for the LLM" in `docs/decisions.md` have the reasons.
    /// The error is for a model whose costs nobody has written down.
    pub fn new(
        program: PathBuf,
        version: &str,
        model: &str,
        budget: f64,
        entry_limit: f64,
        open: Open,
    ) -> Result<Self, String> {
        let known = models::find(model)?;
        Ok(Self {
            program,
            version: version.into(),
            model: model.into(),
            weights: known.weights,
            cache: CacheTime::FiveMinutes,
            budget,
            entry_limit,
            process_dollars: None,
            agents: 4,
            conversation: known.conversation,
            retry_after: Duration::from_secs(15 * 60),
            give_up_after: Duration::from_secs(6 * 60 * 60),
            open,
        })
    }
}

/// When another agent continues, in tokens that the LLM reads.
#[derive(Clone, Copy, Debug)]
pub struct Conversation {
    /// The agent writes a note for the next one.
    pub note_at: u64,
    /// There is no room for a note.
    pub end_at: u64,
}

/// A run and everything that it needs.
pub struct Job<'a> {
    pub model: &'a TargetModel<'a>,
    /// The folder with the logs of all runs.
    pub logs: &'a Path,
    pub name: &'a str,
    /// The folder with the rules of all finished runs.
    pub rules: &'a Path,
    pub harness: harness::Settings,
    pub settings: Settings,
    /// Which entries agents work on. Without them, all that are required and open. An
    /// optional entry needs an instruction that the search found, and there is no search
    /// yet.
    pub entries: Option<Vec<String>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    /// Otherwise, agents worked on all groups.
    pub is_budget_used: bool,
    /// Why the compiler would fail with these rules.
    pub missing: Vec<String>,
    /// The open entries that agents gave up, with the reason.
    pub given_up: Vec<(String, String)>,
    pub tokens: Tokens,
    /// The tokens with their weights.
    pub spent: f64,
    pub second: SecondAttempts,
    /// How many processes ended with tokens that cannot be right. Only their answers count.
    pub wrong_ends: usize,
    /// How often an agent sent nothing to the LLM for more than 5 minutes.
    pub waits: usize,
    /// What the run would have cost if the cache had always lasted for 1 hour.
    pub spent_with_one_hour: f64,
}

/// The entries that the first agents did not solve.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SecondAttempts {
    pub entries: usize,
    /// Those that a rule covers now.
    pub solved: usize,
    pub spent: f64,
}

/// The names of the entries that a rule covers.
fn covered(list: &WorkList) -> BTreeSet<&str> {
    let covered = list.entries.iter().filter(|e| e.state == State::Covered);
    covered.map(|entry| &*entry.name).collect()
}

impl<'a> Job<'a> {
    /// Starts a run, and returns when it is finished. After an error, it can be continued.
    pub fn start(&self) -> Result<Outcome, String> {
        self.check_version(None)?;
        let run = Run::start(self.model, self.logs, self.name, self.harness.clone())?;
        self.finish(run)
    }

    /// Continues a run that was stopped or killed.
    pub fn resume(&self) -> Result<Outcome, String> {
        let run = self.resume_run()?;
        let progress = Progress::new(&run.runner_events()?);
        self.check_version(progress.began)?;
        self.finish(run)
    }

    fn resume_run(&self) -> Result<Run<'a>, String> {
        Run::resume(self.model, self.logs, self.name, self.harness.clone())
    }

    /// Results of different versions or models cannot be compared.
    fn check_version(&self, before: Option<Began>) -> Result<(), String> {
        let Settings {
            program,
            version,
            model,
            cache,
            ..
        } = &self.settings;
        process::check_setpriv()?;
        let installed = process::version(program)?;
        if installed != *version {
            return Err(format!(
                "{} is version {installed} of Claude Code, and not {version}",
                program.display()
            ));
        }
        let now = Began {
            version: version.clone(),
            model: model.clone(),
            cache: cache.name().into(),
        };
        match before {
            Some(before) if before != now => Err(format!(
                "the run started with {before:?}, and cannot continue with {now:?}"
            )),
            _ => Ok(()),
        }
    }

    fn finish(&self, run: Run<'a>) -> Result<Outcome, String> {
        self.finish_with(run, |run| self.work(run))
    }

    /// `work` is another one only in a test.
    fn finish_with(
        &self,
        mut run: Run<'a>,
        work: impl Fn(&Run) -> Result<Result<(), Stop>, String>,
    ) -> Result<Outcome, String> {
        let weights = &self.settings.weights;
        let is_budget_used = loop {
            let progress = Progress::new(&run.runner_events()?);
            let before = weights.of(progress.tokens(|_| true));
            // The rules may be fixed already. A larger budget does not change that.
            if let Some(is_budget_used) = progress.finishing {
                break is_budget_used;
            }
            match work(&run)? {
                Ok(()) => break false,
                // Whether such a run may go on later with a larger budget is not decided.
                // Now it ends here, so it cannot.
                Err(Stop::BudgetUsed) => break true,
                Err(Stop::Everyone(reason)) => return Err(reason),
                Err(Stop::Run(reason)) => {
                    // A tool crashed, for example. The log is still right, and has all
                    // tokens. It must be closed before it is opened again.
                    drop(run);
                    run = self.resume_run()?;
                    // Otherwise, it could go on like this forever.
                    let progress = Progress::new(&run.runner_events()?);
                    if weights.of(progress.tokens(|_| true)) <= before {
                        return Err(reason);
                    }
                }
            }
        };
        run.record_runner(RunnerEvent::Finishing { is_budget_used })?;
        let missing = run.finish(self.rules)?;
        let progress = Progress::new(&run.runner_events()?);
        let list = run.work_list()?;
        let second = progress.rounds.get(1).map(|groups| groups.concat());
        let second = second.unwrap_or_default();
        let covered = covered(&list);
        let solved = second.iter().filter(|name| covered.contains(&***name));
        let mut given_up = run.given_up()?;
        given_up.retain(|(name, _)| !covered.contains(&**name));
        let tokens = progress.tokens(|_| true);
        Ok(Outcome {
            is_budget_used,
            missing,
            given_up,
            tokens,
            spent: weights.of(tokens),
            second: SecondAttempts {
                entries: second.len(),
                solved: solved.count(),
                spent: weights.of(progress.tokens(|(round, _)| round == 1)),
            },
            wrong_ends: progress.wrong_ends,
            waits: progress.waits.count,
            spent_with_one_hour: weights.of(progress.tokens_with_one_hour()),
        })
    }

    /// Lets the agents work. All of them and all of their calls have ended afterwards.
    fn work(&self, run: &Run) -> Result<Result<(), Stop>, String> {
        let list = run.work_list()?;
        let entries: Vec<_> = match &self.entries {
            Some(entries) => {
                // Otherwise, nobody would work on it, and the run would end all the same.
                let is_known = |name: &&String| list.entries.iter().any(|e| e.name == **name);
                if let Some(name) = entries.iter().find(|name| !is_known(name)) {
                    return Err(format!("the work list has no entry named {name}"));
                }
                entries.clone()
            }
            None => list.errors().map(|entry| entry.name.clone()).collect(),
        };
        // Agents run in another folder, so relative paths would be wrong for them.
        let folder = self.logs.join(self.name).canonicalize();
        let folder = folder.map_err(|error| format!("{}: {error}", self.logs.display()))?;
        let files = Files::new(&folder)?;
        serve(run, |server| {
            Ok(Swarm::new(run, server, &self.settings, &files)?.work(&entries))
        })?
    }
}

/// Only a part of it is needed here.
#[cfg(test)]
#[path = "../../server/tests/common/mod.rs"]
#[allow(dead_code)]
mod client;
#[cfg(test)]
#[path = "../../harness/tests/common/mod.rs"]
#[allow(dead_code)]
mod common;

#[cfg(test)]
mod tests {
    use std::{
        cell::Cell,
        fs,
        sync::{Mutex, MutexGuard, PoisonError},
        thread,
    };

    use harness::{log::Count, tools::Description};
    use serde_json::{Value, json};
    use server::serve_tools;

    use super::{
        client::Client,
        common::{folder, model},
        *,
    };

    const LONG: Duration = Duration::from_secs(60);

    /// Tests that start a process or continue a run take turns. A new process has the open
    /// files of this one until its program starts, so the log of another test could look
    /// as if somebody still used it.
    pub fn take_turns() -> MutexGuard<'static, ()> {
        static TURN: Mutex<()> = Mutex::new(());
        TURN.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A job for toymin in a new folder. The program does not exist.
    fn with_job<T>(name: &str, act: impl FnOnce(&Job) -> T) -> T {
        let _turn = take_turns();
        let logs = folder("units").join(name);
        let each = 1.0;
        act(&Job {
            model: model("toymin"),
            logs: &logs,
            name: "run",
            rules: &logs.join("rules"),
            harness: harness::Settings::new(LONG),
            settings: Settings {
                program: "/missing/claude".into(),
                version: "1".into(),
                model: "a-model".into(),
                weights: Weights {
                    input: each,
                    output: each,
                    cache_read: each,
                    cache_write_5_minutes: each,
                    cache_write_1_hour: each,
                },
                cache: CacheTime::FiveMinutes,
                budget: 100.0,
                entry_limit: 10.0,
                process_dollars: None,
                agents: 1,
                conversation: None,
                retry_after: LONG,
                give_up_after: LONG,
                open: Open {
                    group_size: 1,
                    stuck_after: LONG,
                    attempts: 2,
                    stop_time: LONG,
                },
            },
            entries: None,
        })
    }

    fn new_run<'a>(job: &Job<'a>) -> Run<'a> {
        Run::start(job.model, job.logs, job.name, job.harness.clone()).unwrap()
    }

    /// As if an agent had used so many tokens.
    fn use_tokens(run: &Run, output: u64) {
        let agent = "a".to_owned();
        let total = Tokens {
            output,
            ..Tokens::default()
        };
        let events = [
            RunnerEvent::Agent {
                agent: agent.clone(),
                round: 0,
                group: 0,
                system: String::new(),
                first_message: String::new(),
                tools: String::new(),
            },
            RunnerEvent::Tokens {
                agent,
                count: Count {
                    total,
                    ..Count::default()
                },
            },
        ];
        for event in events {
            run.record_runner(event).unwrap();
        }
    }

    #[test]
    fn a_run_with_an_error_continues_from_its_log_while_there_is_progress() {
        let crashed = || Ok(Err(Stop::Run("a tool crashed".into())));
        with_job("continues", |job| {
            let times = Cell::new(0);
            let outcome = job.finish_with(new_run(job), |run| {
                times.set(times.get() + 1);
                use_tokens(run, times.get());
                match times.get() {
                    3 => Ok(Ok(())),
                    _ => crashed(),
                }
            });
            assert_eq!((times.get(), outcome.unwrap().tokens.output), (3, 3));
        });
        with_job("no_progress", |job| {
            let times = Cell::new(0);
            let outcome = job.finish_with(new_run(job), |_| {
                times.set(times.get() + 1);
                crashed()
            });
            assert_eq!(outcome.unwrap_err(), "a tool crashed");
            assert_eq!(times.get(), 1);
            assert!(!job.rules.exists());
        });
    }

    /// Not even if its agents used tokens in the meantime.
    #[test]
    fn a_run_with_a_contradiction_does_not_continue() {
        with_job("contradiction", |job| {
            let times = Cell::new(0);
            let outcome = job.finish_with(new_run(job), |run| {
                times.set(times.get() + 1);
                use_tokens(run, times.get());
                let path = job.logs.join(job.name).join("log.jsonl");
                let mut log = fs::read_to_string(&path).unwrap();
                let why = json!({ "reason": "both answers", "rule": "select x" });
                let line = json!({
                    "number": log.lines().count(),
                    "milliseconds": 0,
                    "event": { "contradicted": why },
                });
                log += &format!("{line}\n");
                fs::write(path, log).unwrap();
                Ok(Err(Stop::Run("both answers".into())))
            });
            assert_eq!(outcome.unwrap_err(), "both answers");
            assert_eq!(times.get(), 1);
            assert!(!job.rules.exists());
            assert_eq!(job.resume_run().err().unwrap(), "both answers");
        });
    }

    #[test]
    fn a_panic_in_the_thread_of_one_agent_stops_the_others() {
        with_job("panic", |job| {
            let run = new_run(job);
            let files = Files::new(&job.logs.join(job.name)).unwrap();
            let result = serve(&run, |server| {
                let swarm = Swarm::new(&run, server, &job.settings, &files).unwrap();
                swarm.crash_in_a_thread()
            });
            let Err(Stop::Everyone(reason)) = result.unwrap() else {
                panic!("the others go on")
            };
            assert_eq!(reason, "the runner crashed");
        });
    }

    /// The call is one of the test itself, so its length does not depend on how fast this
    /// computer is. The agent is silent only while the call runs.
    #[test]
    fn a_long_call_of_a_tool_is_not_stuck() {
        const AGENT: &str = "round1-group1-agent1";
        let agent = format!(
            r#"echo '{}'
            until=$(($(date +%s) + 60))
            while [ ! -e "$steps/ending" ]; do
                [ "$(date +%s)" -lt "$until" ] || exit 1
                [ -e "$steps/started" ] || echo '{{"type": "alive"}}'
                sleep 0.05
            done
            echo '{}'
            "#,
            json!({
                "type": "system", "subtype": "init", "session_id": "s", "model": "a-model",
                "claude_code_version": "1", "tools": ["mcp__vb__wait"],
                "mcp_servers": [{"name": "vb", "status": "connected"}],
            }),
            json!({
                "type": "result", "subtype": "success", "is_error": false, "result": "",
                "modelUsage": {"a-model": {"inputTokens": 0, "outputTokens": 0}},
            }),
        );
        with_job("long_call", |job| {
            let run = new_run(job);
            let steps = job.logs.join("steps");
            fs::create_dir_all(&steps).unwrap();
            fs::write(steps.join("default.sh"), agent).unwrap();
            let settings = Settings {
                program: concat!(env!("CARGO_MANIFEST_DIR"), "/tests/claude.sh").into(),
                open: Open {
                    stuck_after: Duration::from_secs(2),
                    ..job.settings.open.clone()
                },
                ..job.settings.clone()
            };
            let files = Files::new(&job.logs.join(job.name).canonicalize().unwrap()).unwrap();
            let tool = Description {
                name: "wait",
                description: "Waits.",
                arguments: json!({"type": "object"}),
            };
            let wait = |_: &str, _: &str, _: &Value| {
                fs::write(steps.join("started"), "").unwrap();
                thread::sleep(settings.open.stuck_after + Duration::from_secs(1));
                fs::write(steps.join("ending"), "").unwrap();
                Ok("done".into())
            };
            let entry = run.work_list().unwrap().entries[0].name.clone();
            let result = serve_tools(vec![tool], wait, |server| {
                let swarm = Swarm::new(&run, server, &settings, &files).unwrap();
                thread::scope(|scope| {
                    let work = scope.spawn(|| swarm.work(&[entry]));
                    // The key is complete when the agent has started.
                    while !steps.join(format!("{AGENT}.0")).exists() && !work.is_finished() {
                        thread::sleep(Duration::from_millis(10));
                    }
                    let configuration = fs::read_to_string(files.configuration(AGENT)).unwrap();
                    let answer = Client::new(&configuration).call("wait", json!({}));
                    // If the call did not work, the agent does not wait for it.
                    fs::write(steps.join("ending"), "").unwrap();
                    (answer, work.join().unwrap())
                })
            });
            let (answer, result) = result.unwrap();
            assert_eq!(answer.unwrap(), "done");
            assert_eq!(result, Ok(()));
            let events = run.runner_events().unwrap();
            let failed = |event: &&RunnerEvent| matches!(event, RunnerEvent::Failed { .. });
            assert_eq!(events.iter().find(failed), None);
        });
    }

    #[test]
    fn a_missing_program_starts_no_run() {
        with_job("missing", |job| {
            assert!(job.start().unwrap_err().contains("/missing/claude"));
            assert!(!job.logs.exists());
        });
    }
}
