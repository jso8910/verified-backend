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
    path::{Path, PathBuf},
    time::Duration,
};

use harness::{
    Run,
    log::{RunnerEvent, Tokens},
};
use model::TargetModel;
use rules::work_list::{Entry, State};
use server::serve;

mod progress;
mod swarm;

pub mod messages;
pub mod process;
pub mod tokens;

use process::{CacheTime, Files};
use progress::{Began, Progress};
use swarm::{Stop, Swarm};
use tokens::Weights;

/// All values depend on the model or on measurements, so none has a default here.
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
    /// How many agents work at once.
    pub agents: usize,
    /// The highest number of entries in a group.
    pub group_size: usize,
    /// If there is none, Claude Code shortens long conversations by itself.
    pub conversation: Option<Conversation>,
    /// An agent without a message and without a running call for this time is stuck.
    pub stuck_after: Duration,
    /// After so many crashed or stuck processes, the entries of a group are unsolved.
    pub attempts: usize,
    /// After a rate limit without a time, one agent tries again after this time.
    pub retry_after: Duration,
    /// And after this time without success, the run stops. It can be continued.
    pub give_up_after: Duration,
    /// How long a process may take to end by itself before it is killed.
    pub stop_time: Duration,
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
    /// The entries that agents gave up, with the reason.
    pub given_up: Vec<(String, String)>,
    pub tokens: Tokens,
    /// The tokens with their weights.
    pub spent: f64,
    pub second: SecondAttempts,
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

    fn finish(&self, mut run: Run<'a>) -> Result<Outcome, String> {
        let weights = &self.settings.weights;
        let is_budget_used = loop {
            let progress = Progress::new(&run.runner_events()?);
            let before = weights.of(progress.tokens(|_| true));
            // The rules may be fixed already.
            if progress.is_finishing {
                break before >= self.settings.budget;
            }
            match self.work(&run)? {
                Ok(()) => break false,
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
        run.record_runner(RunnerEvent::Finishing)?;
        let missing = run.finish(self.rules)?;
        let progress = Progress::new(&run.runner_events()?);
        let list = run.work_list()?;
        let second = progress.rounds.get(1).map(|groups| groups.concat());
        let second = second.unwrap_or_default();
        let solved = list.entries.iter();
        let solved = solved.filter(|e| e.state == State::Covered && second.contains(&e.name));
        let tokens = progress.tokens(|_| true);
        Ok(Outcome {
            is_budget_used,
            missing,
            given_up: run.given_up()?,
            tokens,
            spent: weights.of(tokens),
            second: SecondAttempts {
                entries: second.len(),
                solved: solved.count(),
                spent: weights.of(progress.tokens(|(round, _)| round == 1)),
            },
            waits: progress.waits.count,
            spent_with_one_hour: weights.of(progress.tokens_with_one_hour()),
        })
    }

    /// Lets the agents work. All of them and all of their calls have ended afterwards.
    fn work(&self, run: &Run) -> Result<Result<(), Stop>, String> {
        let entries = match &self.entries {
            Some(entries) => entries.clone(),
            None => {
                let list = run.work_list()?;
                let is_missing = |e: &&Entry| e.is_required && e.state != State::Covered;
                let entries = list.entries.iter().filter(is_missing);
                entries.map(|entry| entry.name.clone()).collect()
            }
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
