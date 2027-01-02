//! Starts the agents of a run, which are processes of Claude Code. Counts their tokens,
//! keeps the budget, and stops and continues them. It contains no text for an LLM.
//!
//! - [`Job`] starts or continues a run, until its work is done or its budget is used up.
//! - [`optimize`] lets an orchestrator and its agents work on an optimization.
//! - [`Swarm`] decides what each agent does next, and [`Round`] gets new places while agents
//!   work.
//! - `process` starts and stops one process, and [`messages`] reads what it prints.
//! - `usage` knows the answer of Claude Code about the limits of the account.
//! - [`tokens`] counts, and `progress` is everything that the log says about the agents.
//!
//! `docs/harnesses.md` describes the design.
use std::{
    collections::BTreeSet,
    io::{PipeReader, Read, pipe},
    path::{Path, PathBuf},
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use harness::{
    Compiler, Contradictions, Run, SearchSummary,
    log::{RunnerEvent, RunnerSettings, Tokens},
};
use model::TargetModel;
use proofs::Versions;
use rules::{
    RuleSet,
    work_list::{State, WorkList},
};
use serde_json::json;
use server::{Server, serve};

pub mod breakdown;
pub mod models;
mod optimize;
mod progress;
pub mod report;
mod swarm;
mod usage;

pub mod messages;
pub mod process;
pub mod tokens;

pub use optimize::{Ended, Optimizing, how_ended, optimize, optimize_until_end, try_start_rules};

pub use process::Effort;
use process::{CacheTime, Files};
pub use progress::Place;
use progress::{Began, Progress};
pub use swarm::{BeforeLimit, Kind, Left, Limits, NotAdded, Record, Round, Stop, Swarm, Work};
use tokens::Weights;

/// The folder for the files of all finished runs, inside of the repository.
pub const RULES: &str = "rules";

/// [`Settings::new`] has the values that are decided.
#[derive(Clone, Debug)]
pub struct Settings {
    /// The program of Claude Code, and the only version that it may have.
    pub program: PathBuf,
    pub version: String,
    /// The full name.
    pub model: String,
    pub effort: Effort,
    pub weights: Weights,
    /// 5 minutes, unless measurements show that an hour is cheaper.
    pub cache: CacheTime,
    /// Weighted tokens for the whole run.
    pub budget: f64,
    /// Weighted tokens for each entry. A group has the limits of its entries together.
    pub entry_limit: f64,
    /// The price of a million weighted tokens. Each process gets the budget of the whole run
    /// in dollars, as a second limit that Claude Code itself keeps (`--max-budget-usd`). It
    /// still works if the runner counts wrongly.
    pub dollars_for_a_million: f64,
    /// How many agents work at once.
    pub agents: usize,
    /// If there is none, Claude Code shortens long conversations by itself.
    pub conversation: Option<Conversation>,
    /// After a rate limit without a time, one agent tries again after this time.
    pub retry_after: Duration,
    /// And after this time without success, the run stops. It can be continued.
    pub give_up_after: Duration,
    /// An agent without a message or a running tool for this long is stuck.
    pub stuck_after: Duration,
    /// The number of failed attempts allowed for each group in a round.
    pub attempts: usize,
    /// How long an interrupted process has to stop by itself.
    pub stop_time: Duration,
    /// What the program was built from, for the log. `None` if nobody knows it.
    pub commit: Option<Commit>,
    /// Agents do not get the optional entries that they would get because of the search. An
    /// optional entry that is an error is given out all the same, because the compiler would
    /// fail.
    pub only_required: bool,
    /// Whether the run searches for rules without an LLM before any agent starts.
    pub search: bool,
    pub open: Open,
}

/// A git commit of the tool.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Commit {
    pub hash: String,
    /// Whether a source file was not as in the commit.
    pub is_changed: bool,
}

impl std::fmt::Display for Commit {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let files = if self.is_changed { "with" } else { "without" };
        write!(f, "{}, {files} changed files", self.hash)
    }
}

/// The settings that the designer has not decided yet, so they have no value here.
#[derive(Clone, Debug)]
pub struct Open {
    /// The highest number of entries in a group.
    pub group_size: usize,
}

/// How the tokens of a run are divided, in weighted tokens. These are settings of the run, and
/// none has a default.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Budget {
    /// For all agents together, with the reserve.
    pub whole: f64,
    /// Only the agent that writes the final report may use this part.
    pub reserve: f64,
    /// A new round starts only if so much is left without the reserve.
    pub for_a_round: f64,
}

impl Budget {
    fn is_divided(&self) -> bool {
        self.reserve != 0.0 || self.for_a_round != 0.0
    }
}

/// A run without a final report, such as one of the selection harness, keeps nothing back.
impl From<f64> for Budget {
    fn from(whole: f64) -> Self {
        Self {
            whole,
            reserve: 0.0,
            for_a_round: 0.0,
        }
    }
}

impl Settings {
    /// "The runner" and "Harnesses for the LLM" in `docs/decisions.md` have the reasons.
    /// The error is for a model whose costs nobody has written down.
    pub fn new(
        program: PathBuf,
        version: &str,
        model: &str,
        effort: Effort,
        budget: f64,
        entry_limit: f64,
        open: Open,
    ) -> Result<Self, String> {
        let known = models::find(model)?;
        Ok(Self {
            program,
            version: version.into(),
            model: model.into(),
            effort,
            weights: known.weights,
            cache: CacheTime::FiveMinutes,
            budget,
            entry_limit,
            dollars_for_a_million: known.dollars_for_a_million,
            agents: 4,
            conversation: known.conversation,
            retry_after: Duration::from_secs(15 * 60),
            give_up_after: Duration::from_secs(6 * 60 * 60),
            stuck_after: Duration::from_secs(5 * 60),
            attempts: 2,
            stop_time: Duration::from_secs(60),
            commit: None,
            only_required: false,
            search: true,
            open,
        })
    }

    /// Whether the right version of Claude Code is installed, and the account pays for it as a
    /// run needs it. Nothing starts before.
    pub fn check_client(&self, interrupts: &Interrupts) -> Result<(), String> {
        self.check_installed()?;
        self.check_usage(interrupts)
    }

    fn check_installed(&self) -> Result<(), String> {
        let Settings {
            program,
            version,
            cache,
            ..
        } = self;
        process::check_setpriv()?;
        let installed = process::version(program, *cache)?;
        if installed != *version {
            return Err(format!(
                "{} is version {installed} of Claude Code, and not {version}",
                program.display()
            ));
        }
        Ok(())
    }

    fn check_usage(&self, interrupts: &Interrupts) -> Result<(), String> {
        let Settings { program, cache, .. } = self;
        process::check_usage(program, *cache, process::USAGE_TIME, || {
            interrupts.count() > 0
        })
    }

    /// Whether a run with these events can continue with these settings. One without
    /// [`RunnerEvent::Began`] can.
    pub fn check_compatibility(&self, events: &[RunnerEvent]) -> Result<(), String> {
        let began = Progress::new(events).began;
        began.map_or(Ok(()), |began| self.check_began(&began))
    }

    /// Results of different versions, models or effort levels cannot be compared. An old log
    /// without the effort could have any.
    fn check_began(&self, before: &Began) -> Result<(), String> {
        let Settings {
            version,
            model,
            cache,
            effort,
            only_required,
            search,
            ..
        } = self;
        let now = Began {
            version: version.clone(),
            model: model.clone(),
            cache: cache.name().into(),
            effort: Some(effort.name().into()),
            only_required: *only_required,
            search: *search,
        };
        // The report says which value the run had, so it must be the same for all of it.
        match before == &now {
            true => Ok(()),
            false => Err(format!(
                "the run started with {before:?}, and cannot continue with {now:?}"
            )),
        }
    }

    /// The optional entries that agents get because of the search.
    fn optional(&self, run: &Run) -> Result<BTreeSet<String>, String> {
        match self.only_required {
            true => Ok(BTreeSet::new()),
            false => run.optional_for_agents(),
        }
    }

    fn snapshot(
        &self,
        budget: f64,
        previous_budget: Option<f64>,
        harness: &harness::Settings,
        entries: &Option<Vec<String>>,
    ) -> RunnerEvent {
        RunnerEvent::Began {
            version: self.version.clone(),
            model: self.model.clone(),
            cache: self.cache.name().into(),
            variables: process::environment(self.cache)
                .into_keys()
                .map(|name| name.to_string_lossy().into_owned())
                .collect(),
            settings: Some(RunnerSettings {
                budget,
                previous_budget,
                options: json!({
                    "effort": self.effort,
                    "weights": self.weights,
                    "entry_limit": self.entry_limit,
                    "dollars_for_a_million": self.dollars_for_a_million,
                    "agents": self.agents,
                    "conversation": self.conversation,
                    "retry_after": self.retry_after,
                    "give_up_after": self.give_up_after,
                    "group_size": self.open.group_size,
                    "stuck_after": self.stuck_after,
                    "attempts": self.attempts,
                    "stop_time": self.stop_time,
                    "only_required": self.only_required,
                    "search": self.search,
                    "harness": harness,
                    "entries": entries,
                    // The hash of the tool covers what the search depends on, and not the
                    // harness.
                    "versions": search::Versions::current(),
                    "commit": self.commit,
                }),
            }),
        }
    }
}

/// When another agent continues, in tokens that the LLM reads.
#[derive(Clone, Copy, Debug, serde::Serialize)]
pub struct Conversation {
    /// The agent writes a note for the next one.
    pub note_at: u64,
    /// There is no room for a note.
    pub end_at: u64,
}

/// What a shell reports for a program that SIGINT ended.
const INTERRUPTED: i32 = 130;
const INTERRUPTED_RUN: &str = "stopped by Ctrl-C. Use --continue to resume the run";

/// The last sentence of a reason to stop that is not for good. It is wrong after a contradiction.
pub(crate) const CONTINUE: &str = ". Use --continue to resume the run";

/// Lets agents work on a run. All of them have ended when `act` returns, but their calls can
/// still run until the server ends. `folder` is the one of the run.
pub fn with_agents<R: Record, T>(
    run: &R,
    server: &Server,
    settings: &Settings,
    budget: impl Into<Budget>,
    interrupts: &Interrupts,
    folder: &Path,
    act: impl FnOnce(&Swarm<R>) -> T,
) -> Result<T, String> {
    // Agents run in another folder, so relative paths would be wrong for them.
    let folder = folder.canonicalize();
    let folder = folder.map_err(|error| format!("the folder of the run: {error}"))?;
    let files = Files::new(&folder)?;
    let swarm = Swarm::new(run, server, settings, budget, interrupts, &files)?;
    swarm.divide_budget()?;
    interrupts.watch(run);
    interrupts.agents_work.store(true, Ordering::SeqCst);
    let _done = SetAtEnd(&interrupts.agents_work, false);
    let result = act(&swarm);
    files.remove();
    Ok(result)
}

/// A nonblocking pipe counts each SIGINT the system delivers, including two between polls.
#[derive(Default)]
pub struct Interrupts {
    received: Option<Mutex<(PipeReader, usize)>>,
    handler: Option<signal_hook::SigId>,
    /// Then the log does not have all of their tokens yet.
    agents_work: AtomicBool,
    /// Of the run that is open now.
    contradictions: Mutex<Contradictions>,
}

impl Interrupts {
    pub fn listen() -> Result<Self, String> {
        use nix::fcntl::{FcntlArg, OFlag, fcntl};

        let error = |why| format!("cannot catch Ctrl-C: {why}");
        let (reader, writer) = pipe().map_err(error)?;
        fcntl(&reader, FcntlArg::F_SETFL(OFlag::O_NONBLOCK)).map_err(|why| error(why.into()))?;
        let handler = signal_hook::low_level::pipe::register(signal_hook::consts::SIGINT, writer)
            .map_err(error)?;
        prover::leave_interrupts_to_the_program();
        Ok(Self {
            received: Some(Mutex::new((reader, 0))),
            handler: Some(handler),
            agents_work: AtomicBool::new(false),
            contradictions: Mutex::default(),
        })
    }

    /// On the second Ctrl-C, ends this program in the middle of `act`, for example during a
    /// proof. If agents work, they are killed first, and their tokens go into the log. The
    /// solver is a library, so it ends with the program.
    ///
    /// The run can go on, as after SIGKILL: the log is complete after each line. Only after a
    /// contradiction, nobody may continue. Another proof can still run then, so this is the
    /// last moment to say it.
    pub fn end_at_second<T>(&self, act: impl FnOnce() -> T) -> T {
        let is_done = AtomicBool::new(false);
        thread::scope(|scope| {
            scope.spawn(|| {
                while !is_done.load(Ordering::SeqCst) {
                    // In this order, because no agent starts after the first Ctrl-C.
                    if self.count() >= 2 && !self.agents_work.load(Ordering::SeqCst) {
                        eprintln!("{}", self.reason_at_second());
                        // Destructors would wait for the proof.
                        end_program(INTERRUPTED);
                    }
                    thread::sleep(swarm::TICK);
                }
            });
            let _done = SetAtEnd(&is_done, true);
            act()
        })
    }

    /// From now on, a second Ctrl-C tells the contradictions of this run.
    fn watch(&self, run: &impl Record) {
        let watched = self.contradictions.lock();
        *watched.unwrap_or_else(PoisonError::into_inner) = run.contradictions();
    }

    /// What [`Self::end_at_second`] prints. It waits for no proof.
    fn reason_at_second(&self) -> String {
        let found = self.contradictions.lock();
        let found = found.unwrap_or_else(PoisonError::into_inner).text();
        let next = found.unwrap_or_else(|| "Use --continue to resume the run".into());
        format!("stopped by a second Ctrl-C. {next}")
    }

    fn count(&self) -> usize {
        let Some(received) = &self.received else {
            return 0;
        };
        let mut received = received.lock().unwrap_or_else(PoisonError::into_inner);
        let (reader, count) = &mut *received;
        let mut bytes = [0; 2];
        if *count < 2
            && let Ok(read) = reader.read(&mut bytes)
        {
            *count += read;
        }
        *count
    }
}

/// Ends this program without any destructors, also those of the libraries. For a thread that
/// nobody can end, such as one with a question to the solver. Everything must be written before.
pub fn end_program(code: i32) -> ! {
    signal_hook::low_level::exit(code)
}

/// The weighted tokens of all agents until now.
fn spent(run: &impl Record, weights: &Weights) -> Result<f64, String> {
    let progress = Progress::new(&run.runner_events()?);
    Ok(weights.of(progress.tokens(|_| true)))
}

/// How the work of a run ended, or an error if its prover contradicted itself. Ctrl-C can come
/// first, and a proof that still runs finds it then. The result would be worthless, and a hint
/// to continue wrong.
fn unless_contradicted(
    run: &impl Record,
    ended: Result<Result<(), Stop>, String>,
) -> Result<Result<(), Stop>, String> {
    match run.contradiction() {
        Some(contradiction) => Err(with_other_reason(contradiction, ended)),
        None => ended,
    }
}

/// After a contradiction, Ctrl-C and a used budget do not matter any more, but an error does.
fn with_other_reason(contradiction: String, ended: Result<Result<(), Stop>, String>) -> String {
    let other = match ended {
        Ok(Ok(()) | Err(Stop::BudgetUsed | Stop::Interrupted)) => return contradiction,
        Ok(Err(stop)) => stop.reason(),
        Err(reason) => reason,
    };
    let other = other.strip_suffix(CONTINUE).unwrap_or(&other);
    match contradiction.contains(other) {
        true => contradiction,
        false => format!("{contradiction}. Also, the work stopped for another reason: {other}"),
    }
}

/// After [`Stop::Run`]: a tool crashed, for example. The log stays right and has all tokens, so
/// the run can go on from it, but only if agents have worked since `before`. Otherwise the same
/// would happen for ever.
fn open_again<R: Record>(
    run: R,
    reason: String,
    before: f64,
    weights: &Weights,
    resume: impl FnOnce() -> Result<R, String>,
) -> Result<R, String> {
    // Somebody must look at it first.
    if run.wrong_program().is_some() {
        return Err(reason);
    }
    // Its log must be closed before it is opened again.
    drop(run);
    let run = resume()?;
    match spent(&run, weights)? > before {
        true => Ok(run),
        false => Err(reason),
    }
}

/// Sets this value at the end of its scope, also after a panic.
struct SetAtEnd<'a>(&'a AtomicBool, bool);

impl Drop for SetAtEnd<'_> {
    fn drop(&mut self) {
        self.0.store(self.1, Ordering::SeqCst);
    }
}

impl Drop for Interrupts {
    fn drop(&mut self) {
        if let Some(handler) = self.handler {
            signal_hook::low_level::unregister(handler);
        }
    }
}

/// A run and everything that it needs.
pub struct Job<'a> {
    pub model: &'a TargetModel<'a>,
    /// The folder with the logs of all runs.
    pub logs: &'a Path,
    pub name: &'a str,
    /// The folder with the rules of all finished runs.
    pub rules: &'a Path,
    /// What the proofs of the rules depend on.
    pub versions: Versions,
    pub harness: harness::Settings,
    pub settings: Settings,
    /// Which entries agents work on, unless rules cover them already. Without them, all for
    /// which the compiler would fail, and some optional ones because of the search.
    pub entries: Option<Vec<String>>,
    /// Without it, `compile` only says that there is none.
    pub compiler: Option<Compiler>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub only_required: bool,
    /// `None` in a run without the search.
    pub search: Option<SearchSummary>,
    /// The named entries that no agent got, because the search had covered them.
    pub named_but_covered: Vec<String>,
    /// How many entries agents got in the first round.
    pub given_out: usize,
    /// Otherwise, agents worked on all groups.
    pub is_budget_used: bool,
    pub budget_raises: Vec<(f64, f64)>,
    /// Why the compiler would fail with these rules.
    pub missing: Vec<String>,
    /// The open entries that agents gave up, with the reason.
    pub given_up: Vec<(String, String)>,
    pub tokens: Tokens,
    /// The tokens with their weights.
    pub spent: f64,
    pub second: SecondAttempts,
    /// How many processes ended with tokens that cannot be right. Only their answers count, and
    /// the estimates for summaries.
    pub wrong_ends: usize,
    /// After how many processes the count of their agent was not exact.
    pub uncertain_ends: usize,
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
    /// Starts a run, and returns when it is finished or its budget is used up.
    pub fn start(&self) -> Result<Outcome, String> {
        let interrupts = Interrupts::listen()?;
        interrupts.end_at_second(|| {
            self.settings.check_client(&interrupts)?;
            if self.entries.is_some() {
                // Before the search, which can take long. Rules change no names.
                self.check_names(&WorkList::new(
                    self.model,
                    &RuleSet::parse(self.model, "")?,
                )?)?;
            }
            let run = Run::start(self.model, self.logs, self.name, self.harness.clone())?;
            let run = self.with_compiler(run);
            let budget = self.settings.budget;
            // Before everything else, because only this says that it is a run with agents.
            self.record_start(&run, budget, None)?;
            self.search(&run, &interrupts)?;
            let entries = self.entries(&run)?;
            self.finish(run, budget, &entries, &interrupts)
        })
    }

    /// Continues a run that was stopped or killed.
    pub fn resume(&self) -> Result<Outcome, String> {
        self.resume_with_budget(None)
    }

    /// A larger budget must be given explicitly by the designer.
    pub fn resume_with_budget(&self, raise_to: Option<f64>) -> Result<Outcome, String> {
        let interrupts = Interrupts::listen()?;
        interrupts.end_at_second(|| {
            self.settings.check_client(&interrupts)?;
            let run = self.resume_run()?;
            let progress = Progress::new(&run.runner_events()?);
            // Agents would change what a run of `vb run search` measures.
            let began = progress.began.as_ref().ok_or_else(|| {
                format!(
                    "no agents have started in the run {}. It can be one of `vb run search`, so \
                     it cannot continue with agents. Start another run",
                    self.name
                )
            })?;
            self.settings.check_began(began)?;
            self.check_same_names(&progress)?;
            let (budget, previous) = progress.budget_for_resume(self.settings.budget, raise_to)?;
            self.search(&run, &interrupts)?;
            let entries = self.entries(&run)?;
            self.record_start(&run, budget, previous)?;
            self.finish(run, budget, &entries, &interrupts)
        })
    }

    /// Adds the rules that the search finds, unless the run has them already. No agent works
    /// and no server runs yet, so nobody waits for it.
    fn search(&self, run: &Run, interrupts: &Interrupts) -> Result<(), String> {
        interrupts.watch(run);
        if !self.settings.search || run.search_summary()?.is_some() {
            return Ok(());
        }
        run.search(self.harness.proof_limit)?;
        if interrupts.count() > 0 {
            return Err(INTERRUPTED_RUN.into());
        }
        // The search can take long, so the first answer may be wrong now.
        self.settings.check_usage(interrupts)
    }

    fn resume_run(&self) -> Result<Run<'a>, String> {
        let run = Run::resume(
            self.model,
            self.logs,
            self.name,
            self.rules,
            self.harness.clone(),
        )?;
        Ok(self.with_compiler(run))
    }

    fn with_compiler(&self, run: Run<'a>) -> Run<'a> {
        match &self.compiler {
            Some(compiler) => run.with_compiler(compiler.clone()),
            None => run,
        }
    }

    /// Otherwise, nobody would work on it, and the run would end all the same.
    fn check_names(&self, list: &WorkList) -> Result<(), String> {
        let is_known = |name: &&String| list.entries.iter().any(|e| e.name == **name);
        let mut names = self.entries.iter().flatten();
        match names.find(|name| !is_known(name)) {
            Some(name) => Err(format!("the work list has no entry named {name}")),
            None => Ok(()),
        }
    }

    /// Before the first round, only the start of the run says for which entries it is. Later,
    /// the round says it, and nobody has to name them again. A run that has finished gives
    /// nothing out any more, also if it never had a round.
    fn check_same_names(&self, progress: &Progress) -> Result<(), String> {
        let names: BTreeSet<String> = self.entries.iter().flatten().cloned().collect();
        if progress.finishing.is_some() || !progress.rounds.is_empty() || progress.named == names {
            return Ok(());
        }
        let show = |names: &BTreeSet<String>| match names.is_empty() {
            true => "no --entries".into(),
            false => {
                let names: Vec<_> = names.iter().map(|name| &**name).collect();
                format!("--entries {}", names.join(", "))
            }
        };
        Err(format!(
            "the run started with {}, and cannot continue with {} before its first agents",
            show(&progress.named),
            show(&names)
        ))
    }

    /// Writes [`RunnerEvent::Began`].
    fn record_start(
        &self,
        run: &Run,
        budget: f64,
        previous_budget: Option<f64>,
    ) -> Result<(), String> {
        let began = self
            .settings
            .snapshot(budget, previous_budget, &self.harness, &self.entries);
        run.record_runner(began).map(|_| ())
    }

    fn finish(
        &self,
        run: Run<'a>,
        budget: f64,
        entries: &[String],
        interrupts: &Interrupts,
    ) -> Result<Outcome, String> {
        self.finish_with(run, |run, is_retry| {
            if is_retry {
                self.settings.check_usage(interrupts)?;
                self.record_start(run, budget, None)?;
            }
            run.prepare_compiler()?;
            self.work(run, budget, entries, interrupts)
        })
    }

    /// `work` is another one only in a test.
    fn finish_with(
        &self,
        mut run: Run<'a>,
        work: impl Fn(&Run, bool) -> Result<Result<(), Stop>, String>,
    ) -> Result<Outcome, String> {
        let weights = &self.settings.weights;
        let mut is_retry = false;
        let (is_budget_used, missing) = loop {
            let before = spent(&run, weights)?;
            let progress = Progress::new(&run.runner_events()?);
            if let Some(is_budget_used) = progress.finishing {
                break (is_budget_used, run.finish(self.rules, &self.versions)?);
            }
            if progress.budget_stopped {
                break (true, run.write_unfinished(self.rules, &self.versions)?);
            }
            match unless_contradicted(&run, work(&run, is_retry))? {
                Ok(()) => {
                    run.record_runner(RunnerEvent::Finishing {
                        is_budget_used: false,
                    })?;
                    break (false, run.finish(self.rules, &self.versions)?);
                }
                Err(Stop::BudgetUsed) => {
                    break (true, run.write_unfinished(self.rules, &self.versions)?);
                }
                Err(Stop::Run(reason)) => {
                    run = open_again(run, reason, before, weights, || self.resume_run())?;
                    is_retry = true;
                }
                Err(stop) => return Err(stop.reason()),
            }
        };
        let progress = Progress::new(&run.runner_events()?);
        let list = run.work_list()?;
        let covered = covered(&list);
        let mut given_up = run.given_up()?;
        given_up.retain(|(name, _)| !covered.contains(&**name));
        let tokens = progress.tokens(|_| true);
        let search = run.search_summary()?;
        let by_search = search.iter().flat_map(|search| &search.covered);
        let named = by_search.filter(|name| progress.named.contains(*name));
        let first = progress.rounds.first().into_iter().flatten();
        Ok(Outcome {
            only_required: self.settings.only_required,
            named_but_covered: named.cloned().collect(),
            given_out: first.map(Vec::len).sum(),
            search,
            is_budget_used,
            budget_raises: progress.budget_raises.clone(),
            missing,
            given_up,
            tokens,
            spent: weights.of(tokens),
            second: progress.second_attempts(weights, |name| covered.contains(name)),
            wrong_ends: progress.wrong_ends,
            uncertain_ends: progress.uncertain_ends,
            waits: progress.waits.count,
            spent_with_one_hour: weights.of(progress.tokens_with_one_hour()),
        })
    }

    /// The entries for the first round. A covered one goes to nobody.
    fn entries(&self, run: &Run) -> Result<Vec<String>, String> {
        let list = run.work_list()?;
        match &self.entries {
            Some(entries) => {
                self.check_names(&list)?;
                let covered = covered(&list);
                let open = entries.iter().filter(|name| !covered.contains(&***name));
                Ok(open.cloned().collect())
            }
            None => {
                let optional = self.settings.optional(run)?;
                let entries = list.entries.iter();
                let entries = entries.filter(|e| e.is_error() || optional.contains(&e.name));
                Ok(entries.map(|entry| entry.name.clone()).collect())
            }
        }
    }

    /// All agents and their calls have ended afterwards.
    fn work(
        &self,
        run: &Run,
        budget: f64,
        entries: &[String],
        interrupts: &Interrupts,
    ) -> Result<Result<(), Stop>, String> {
        let folder = self.logs.join(self.name);
        serve(run, |server| {
            with_agents(
                run,
                server,
                &self.settings,
                budget,
                interrupts,
                &folder,
                |swarm| swarm.work(entries),
            )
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
#[path = "../../harness/tests/common/compiler.rs"]
#[allow(dead_code, reason = "the tests of `harness` need more of it")]
mod compiler;

#[cfg(test)]
mod tests {
    use std::{
        cell::Cell,
        fs,
        sync::{Mutex, MutexGuard, PoisonError},
        thread,
    };

    use harness::log::Event;
    use harness::{log::Count, tools::Description};
    use serde_json::{Value, json};
    use server::serve_tools;

    use super::{
        client::Client,
        common::{folder, model, versions},
        compiler::{PROGRAM, StandIn, rv32im},
        *,
    };

    const LONG: Duration = Duration::from_secs(60);

    /// Tests that start a process take turns. A new process has the open files of this one
    /// until its program starts. If one of them is a program that another test writes, that
    /// test cannot start it at that moment ("Text file busy").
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
            versions: versions(model("toymin")),
            harness: harness::Settings::new(LONG),
            settings: Settings {
                program: "/missing/claude".into(),
                version: "1".into(),
                model: "a-model".into(),
                effort: Effort::Medium,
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
                dollars_for_a_million: 0.1,
                agents: 1,
                conversation: None,
                retry_after: LONG,
                give_up_after: LONG,
                stuck_after: LONG,
                attempts: 2,
                stop_time: LONG,
                commit: None,
                only_required: false,
                search: false,
                open: Open { group_size: 1 },
            },
            entries: None,
            compiler: None,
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
            let outcome = job.finish_with(new_run(job), |run, _| {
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
            let outcome = job.finish_with(new_run(job), |_, _| {
                times.set(times.get() + 1);
                crashed()
            });
            assert_eq!(outcome.unwrap_err(), "a tool crashed");
            assert_eq!(times.get(), 1);
            assert!(!job.rules.exists());
        });
    }

    /// The same for an optimization, whose loop is another one.
    #[test]
    fn an_optimization_with_an_error_continues_too() {
        for (name, tokens_until, times_expected, expected) in [
            ("until_end", 9, 3, Ok(Err(Stop::BudgetUsed))),
            ("until_no_progress", 1, 2, Err("a tool crashed".to_owned())),
        ] {
            with_job(name, |job| {
                let times = Cell::new(0);
                let ended = optimize::until_end(
                    new_run(job),
                    || job.resume_run(),
                    &job.settings.weights,
                    |run, is_retry| {
                        assert_eq!(is_retry, times.get() > 0);
                        times.set(times.get() + 1);
                        if times.get() <= tokens_until {
                            use_tokens(run, times.get());
                        }
                        Ok(Err(match times.get() {
                            3 => Stop::BudgetUsed,
                            _ => Stop::Run("a tool crashed".into()),
                        }))
                    },
                );
                assert_eq!(ended.map(|(_, ended)| ended), expected);
                assert_eq!(times.get(), times_expected);
            });
        }
    }

    /// Its harness has found a contradiction, and its own log cannot be written.
    struct Contradicted<'a>(Run<'a>);

    impl Record for Contradicted<'_> {
        fn record_runner(&self, _: RunnerEvent) -> Result<u64, String> {
            Err("the disk is full".into())
        }

        fn runner_events(&self) -> Result<Vec<RunnerEvent>, String> {
            self.0.runner_events()
        }

        fn wrong_program(&self) -> Option<String> {
            None
        }

        fn contradictions(&self) -> Contradictions {
            let all = Contradictions::default();
            all.add(
                "both answers".into(),
                vec!["the log does not say this".into()],
            );
            all
        }
    }

    /// Whatever stopped it first. The log cannot say it, so only the error is left, and it must
    /// not say that `--continue` goes on.
    #[test]
    fn a_contradiction_is_in_the_error_after_every_end() {
        let alone = "both answers. Also, the log does not say this";
        let and_full = format!("{alone}. Also, the work stopped for another reason: it is full");
        for (ended, expected) in [
            (Ok(Err(Stop::Interrupted)), alone),
            (Ok(Err(Stop::BudgetUsed)), alone),
            (Ok(Ok(())), alone),
            (Ok(Err(Stop::Run("both answers".into()))), alone),
            (Ok(Err(Stop::Run("it is full".into()))), &and_full),
            (Ok(Err(Stop::Everyone("it is full".into()))), &and_full),
            (Ok(Err(Stop::TooLittleLeft("it is full".into()))), &and_full),
            (Err("it is full".to_owned()), &and_full),
            (
                Ok(Err(Stop::Everyone(format!("it is full{CONTINUE}")))),
                &and_full,
            ),
        ] {
            with_job("contradiction_after_an_end", |job| {
                let _ = fs::remove_dir_all(job.logs);
                let run = Contradicted(new_run(job));
                let resume = || panic!("it must not continue");
                let weights = &job.settings.weights;
                let result = optimize::until_end(run, resume, weights, |_, _| ended.clone());
                assert_eq!(result.err().unwrap(), expected, "{ended:?}");
            });
        }
    }

    /// As for every harness: agents have worked, and a proof still runs.
    #[test]
    fn a_second_ctrl_c_tells_a_contradiction_instead_of_how_to_continue() {
        with_job("contradiction_at_second", |job| {
            let run = new_run(job);
            let interrupts = Interrupts::default();
            let budget = job.settings.budget;
            let folder = job.logs.join(job.name);
            let hint = "stopped by a second Ctrl-C. Use --continue to resume the run";
            let during = serve(&run, |server| {
                let work = |_: &Swarm<Run>| interrupts.reason_at_second();
                with_agents(
                    &run,
                    server,
                    &job.settings,
                    budget,
                    &interrupts,
                    &folder,
                    work,
                )
            });
            assert_eq!(during.unwrap().unwrap(), hint);
            // It is found after the agents have ended.
            run.contradictions()
                .add("both answers".into(), vec!["it is not written".into()]);
            assert_eq!(
                interrupts.reason_at_second(),
                "stopped by a second Ctrl-C. both answers. Also, it is not written"
            );
        });
    }

    /// The report of an earlier start has ended already.
    #[test]
    fn a_report_that_has_ended_does_not_hide_an_error() {
        with_job("ended_report", |job| {
            let run = new_run(job);
            let round = RunnerEvent::Round {
                round: 0,
                groups: vec![],
                optional: BTreeSet::new(),
            };
            let place = RunnerEvent::Place {
                round: 0,
                group: 0,
                limit: 1.0,
                text: "report".into(),
                is_outside: false,
                is_report: true,
            };
            let ended = RunnerEvent::GroupEnded {
                round: 0,
                group: 0,
                reason: "it is done".into(),
            };
            for event in [round, place, ended] {
                run.record_runner(event).unwrap();
            }
            let files = Files::new(&job.logs.join(job.name)).unwrap();
            let interrupts = Interrupts::default();
            let budget = Budget {
                whole: 100.0,
                reserve: 10.0,
                for_a_round: 10.0,
            };
            serve(&run, |server| {
                let swarm = Swarm::new(&run, server, &job.settings, budget, &interrupts, &files);
                let swarm = swarm.unwrap();
                assert_eq!(swarm.write_report(&swarm, "report"), Ok(()));
                let error = Stop::Run("both answers".into());
                swarm.stop(error.clone());
                assert_eq!(swarm.write_report(&swarm, "report"), Err(error));
            })
            .unwrap();
        });
    }

    /// Not even if its agents used tokens in the meantime.
    #[test]
    fn a_run_with_a_contradiction_does_not_continue() {
        with_job("contradiction", |job| {
            let times = Cell::new(0);
            let outcome = job.finish_with(new_run(job), |run, _| {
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

    /// A proof that still runs after Ctrl-C, or after another end of the work, can find it.
    #[test]
    fn no_end_hides_a_contradiction_that_comes_later() {
        let rule = json!({ "rules": "select add\n  (add $a $b)\n  ADD rd=$dst ra=$a rb=$b" });
        let check = |run: &Run| run.call_json("a", "check", &rule);
        for ended in [
            Err(Stop::Interrupted),
            Err(Stop::BudgetUsed),
            Ok(()),
            Err(Stop::Everyone("the limit of the account".into())),
        ] {
            with_job("contradiction_after_ctrl_c", |job| {
                let _ = fs::remove_dir_all(job.logs);
                let run = new_run(job);
                run.assign("a", &[]).unwrap();
                check(&run).unwrap();
                drop(run);
                // As if the prover had said before that the rule is wrong.
                let path = job.logs.join(job.name).join("log.jsonl");
                let log = fs::read_to_string(&path).unwrap();
                let (proved, wrong) = (r#""answer":"proved""#, r#""answer":"wrong""#);
                assert_eq!(log.matches(proved).count(), 1, "{log}");
                fs::write(path, log.replace(proved, wrong)).unwrap();

                let outcome = job.finish_with(job.resume_run().unwrap(), |run, _| {
                    check(run).unwrap_err();
                    Ok(ended.clone())
                });
                let error = outcome.unwrap_err();
                assert!(error.starts_with("SERIOUS MISTAKE"), "{ended:?}: {error}");
                assert!(!error.contains("Use --continue"), "{error}");
                let has_other = error.contains("the limit of the account");
                assert_eq!(
                    has_other,
                    matches!(ended, Err(Stop::Everyone(_))),
                    "{error}"
                );
                assert!(!job.rules.exists());
            });
        }
    }

    /// The tool has a mistake, so a person must look at it before the run goes on.
    #[test]
    fn a_run_with_a_wrong_program_does_not_continue_by_itself() {
        with_job("wrong-program", |job| {
            let model = rv32im();
            let stand_in = StandIn::new(model, &job.logs.join("stand-in"));
            stand_in.write("output", "another output");
            let job = Job {
                model,
                harness: job.harness.clone(),
                settings: job.settings.clone(),
                versions: job.versions.clone(),
                entries: None,
                compiler: Some(stand_in.compiler),
                ..*job
            };
            let times = Cell::new(0);
            let run = job.with_compiler(new_run(&job));
            let outcome = job.finish_with(run, |run, _| {
                times.set(times.get() + 1);
                // Otherwise, nothing would have changed, and no run continues then.
                use_tokens(run, times.get());
                let files = Files::new(&job.logs.join(job.name)).unwrap();
                let interrupts = Interrupts::default();
                let (settings, budget) = (&job.settings, job.settings.budget);
                let error = serve(run, |server| {
                    let swarm = Swarm::new(run, server, settings, budget, &interrupts, &files);
                    let swarm = swarm.unwrap();
                    assert!(swarm.check().is_ok());
                    let arguments = json!({ "program": PROGRAM, "wait": true });
                    let error = run.call_json("a", "compile", &arguments).unwrap_err();
                    assert_eq!(run.work_list().unwrap_err(), error);
                    // Every agent asks this again and again, and stops then.
                    let is_stopped = |result| matches!(result, Err(Stop::Run(why)) if why == error);
                    assert!(is_stopped(swarm.check()));
                    // The log gets the last tokens and the reason.
                    use_tokens(run, times.get() + 1);
                    assert!(is_stopped(swarm.work(&[])));
                    error
                })
                .unwrap();
                Ok(Err(Stop::Run(error)))
            });
            let error = outcome.unwrap_err();
            assert!(error.contains(PROGRAM), "{error}");
            assert_eq!(times.get(), 1);
            assert!(!job.rules.exists());

            let log = fs::read(job.logs.join(job.name).join("log.jsonl")).unwrap();
            let options = breakdown::Options {
                name: job.name,
                hand_written: None,
                may_show: &|_| true,
                origins: &breakdown::Origins::Same,
            };
            let lines = harness::log::parse(&log).unwrap();
            let Event::Runner(RunnerEvent::Stopped { reason }) = &lines.last().unwrap().event
            else {
                panic!("the log does not say that the run stopped")
            };
            assert_eq!(reason, &error);
            let text = breakdown::breakdown(model, &lines, false, &options).unwrap();
            assert!(text.contains("so the run stopped: crc32 at -O2"), "{text}");
            assert!(
                text.contains("- `compile` or a measurement failed 1 times"),
                "{text}"
            );
            // A person can continue it.
            assert!(job.resume_run().unwrap().work_list().is_ok());
        });
    }

    #[test]
    fn a_panic_in_the_thread_of_one_agent_stops_the_others() {
        with_job("panic", |job| {
            let run = new_run(job);
            let files = Files::new(&job.logs.join(job.name)).unwrap();
            let result = serve(&run, |server| {
                let interrupts = Interrupts::default();
                let swarm = Swarm::new(
                    &run,
                    server,
                    &job.settings,
                    job.settings.budget,
                    &interrupts,
                    &files,
                )
                .unwrap();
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
                stuck_after: Duration::from_secs(2),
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
                thread::sleep(settings.stuck_after + Duration::from_secs(1));
                fs::write(steps.join("ending"), "").unwrap();
                Ok("done".into())
            };
            let entry = run.work_list().unwrap().entries[0].name.clone();
            let result = serve_tools(vec![tool], wait, |server| {
                let interrupts = Interrupts::default();
                let swarm = Swarm::new(
                    &run,
                    server,
                    &settings,
                    settings.budget,
                    &interrupts,
                    &files,
                )
                .unwrap();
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

    /// The runner asks for Ctrl-C before each line that it reads. So it waits with at most one
    /// of them while this test holds the number of signals, until all lines are printed.
    #[test]
    fn a_second_ctrl_c_loses_no_printed_tokens() {
        let usage = |output| json!({"input_tokens": 100, "output_tokens": output});
        let event = |event| json!({"type": "stream_event", "event": event});
        let start = json!({"id": "a", "usage": usage(1)});
        let begun = json!({
            "type": "system", "subtype": "init", "session_id": "s", "model": "a-model",
            "claude_code_version": "1", "tools": ["mcp__vb__work_list"],
            "mcp_servers": [{"name": "vb", "status": "connected"}],
        });
        let lines = [
            event(json!({"type": "message_start", "message": start})),
            event(json!({"type": "message_delta", "usage": {"output_tokens": 10}})),
        ];
        let lines = lines.map(|line| format!("echo '{line}'\n")).concat();
        let wait_until = |is_true: &dyn Fn() -> bool| {
            let start = std::time::Instant::now();
            while !is_true() {
                assert!(start.elapsed() < LONG);
                thread::sleep(Duration::from_millis(10));
            }
        };
        with_job("second_ctrl_c", |job| {
            let run = new_run(job);
            let steps = job.logs.join("steps");
            fs::create_dir_all(&steps).unwrap();
            let script =
                format!("echo '{begun}'\nwait_for go\n{lines}touch \"$steps/printed\"\nhang\n");
            fs::write(steps.join("default.sh"), script).unwrap();
            let settings = Settings {
                program: concat!(env!("CARGO_MANIFEST_DIR"), "/tests/claude.sh").into(),
                budget: 1e6,
                entry_limit: 1e6,
                ..job.settings.clone()
            };
            let mut interrupts = Interrupts::default();
            interrupts.received = Some(Mutex::new((pipe().unwrap().0, 0)));
            let files = Files::new(&job.logs.join(job.name).canonicalize().unwrap()).unwrap();
            let entry = run.work_list().unwrap().entries[0].name.clone();
            let result = serve(&run, |server| {
                let budget = settings.budget;
                let swarm = Swarm::new(&run, server, &settings, budget, &interrupts, &files);
                let swarm = swarm.unwrap();
                thread::scope(|scope| {
                    let work = scope.spawn(|| swarm.work(&[entry]));
                    let is_session =
                        |event: &RunnerEvent| matches!(event, RunnerEvent::Session { .. });
                    wait_until(&|| run.runner_events().unwrap().iter().any(is_session));
                    let mut received = interrupts.received.as_ref().unwrap().lock().unwrap();
                    fs::write(steps.join("go"), "").unwrap();
                    wait_until(&|| steps.join("printed").exists());
                    received.1 = 2;
                    drop(received);
                    work.join().unwrap()
                })
            });
            assert_eq!(result.unwrap(), Err(Stop::Interrupted));
            assert_eq!(spent(&run, &settings.weights), Ok(110.0));
        });
    }

    #[test]
    fn two_ctrl_c_signals_are_counted_before_a_worker_polls() {
        let _turn = take_turns();
        const CHILD: &str = "VB_TEST_SIGNALS";
        if std::env::var_os(CHILD).is_none() {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "tests::two_ctrl_c_signals_are_counted_before_a_worker_polls",
                ])
                .env(CHILD, "1")
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            return;
        }
        let interrupts = Interrupts::listen().unwrap();
        for _ in 0..2 {
            signal_hook::low_level::raise(signal_hook::consts::SIGINT).unwrap();
        }
        assert_eq!(interrupts.count(), 2);
        assert_eq!(interrupts.count(), 2);
    }

    #[test]
    fn a_missing_program_starts_no_run() {
        with_job("missing", |job| {
            assert!(job.start().unwrap_err().contains("/missing/claude"));
            assert!(!job.logs.exists());
        });
    }
}
