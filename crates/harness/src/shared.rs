//! What the harnesses share of a run: its files, its state, the calls of its agents, the
//! checks of a rule, the compiler and its end. A harness adds its own part with [`Harness`].
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    num::NonZero,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    slice,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use emit::Files;
use model::TargetModel;
use proofs::{Origin, ProofFile, Versions, store_contradictions};
use prover::{STACK_POINTER_LIMIT, StepSettings};
use rules::{
    Rule, RuleSet,
    cases::KnownCases,
    test::{
        About, Failure,
        given::{self, Values},
    },
    work_list::{Instruction, NoList},
};
use serde::Serialize;
use serde_json::Value;

use crate::{
    answers::{Answers, New},
    compiler::{Compiler, Failed, Trials, run_of},
    in_steps::{AllSteps, blocks, in_block, with_settings},
    instructions::Catalog,
    log::{
        CompilerNote, Contradiction, Event, Limit, Line, Log, Notes, OptimizationEvent, Proof,
        Questions, Reason, RunnerEvent, StackPointer, Verdict, milliseconds,
    },
    optimization::folder_in,
    proved::{
        Marked, NotAgain, NotChanged, NotProved, ProvedRule, Rules, View, contradiction,
        only_selection, prove, set_of,
    },
    review::no_list,
    texts,
    tools::{
        self, Answer, Building, Call, CheckArguments, Checked, CompileArguments, CurrentRule,
        FindInstructionsArguments, GivenNumber, Level, Ran, ReportArguments,
        ReportProblemArguments, RuleId, RuleResult, RunArguments, SubmitChangeArguments,
        SubmitRuleArguments, Tool,
    },
};

/// The folder with the files of the compiler, beside the log.
pub(crate) const COMPILER: &str = "compiler";

/// Where the logs of all runs are: `$VB_RUNS`, or a folder beside LLVM.
pub fn default_folder() -> Result<PathBuf, String> {
    programs::outside("VB_RUNS", "vb-runs")
}

/// What a run does with the rules for larger patterns that its search finds. If there are
/// very many, checking them together takes long.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub enum LargerRules {
    /// Takes them if there are at most this many. With more, the run stops after the search,
    /// and waits until somebody continues it with one of the others.
    UpTo(usize),
    Take,
    LeaveOut,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct Settings {
    /// The time of the solver for each rule. It gets a default as soon as one is chosen
    /// from measured times.
    pub proof_limit: Duration,
    /// The time of the solver for the question whether a rule may move the stack pointer.
    /// Only tests change it.
    pub stack_pointer_limit: Duration,
    /// Whether the prover uses its own fact about division in a proof with steps. Only tests
    /// switch it off.
    pub has_built_in_fact: bool,
    /// All facts of a rule together get the time of the solver for the rule this many times.
    pub fact_limits: u32,
    /// How many steps the proof of one rule can have, where each case counts too.
    pub rule_steps: usize,
    /// How long the text of these steps can be, as the tool writes it.
    pub rule_steps_bytes: usize,
    /// The time of the solver for all proofs of one pattern together, in the search.
    pub pattern_limit: Duration,
    pub larger_rules: LargerRules,
    /// How many instructions `find_instructions` shows with their full meaning.
    pub full_matches: usize,
    /// How long all arguments of one call can be together, as JSON, with the name of the tool.
    pub call_bytes: usize,
    /// How long the earlier submissions can be that `work_list` shows for an entry, and
    /// the new versions of rules that a refusal shows.
    pub shown_characters: usize,
    /// How long the rules can be that one answer of `list_rules` shows, and the instructions of
    /// one of `find_instructions`. On ARM, longer ones filled the conversations of agents. The
    /// number is a guess.
    pub listed_characters: usize,
    /// How long the list of rules can be that an agent gets because the ones before it have
    /// only checked them (Q500), as it is shown. The number is a guess.
    pub checked_characters: usize,
    /// How long the text of the rules in one submission can be.
    pub submission_bytes: usize,
    /// How many rules one submission can have. Each can use the whole time of the solver.
    pub submission_rules: usize,
    /// How many instructions one call can run. The answer has a line for each.
    pub run_instructions: usize,
    pub report_characters: usize,
    /// For each agent.
    pub calls_at_once: usize,
    /// How many rules are proved at once when a run starts, continues or ends. It is never more than
    /// one for each processor. Each needs 50 to 70 MB, and without enough memory, a right rule
    /// can be refused (Q440, Q501).
    pub proofs_at_once: NonZero<usize>,
    /// How long the calculations about all rules together can take in one check of a submission
    /// (Q579). Only an optimization has this limit. A run that continues can have another one.
    pub check_limit: Duration,
    /// How long after its first check one answer may start more checks whether a rule that seems
    /// to be never used is needed (Q590). The last check can end later. Only the selection has
    /// these checks.
    pub needed_limit: Duration,
}

impl Settings {
    pub fn new(proof_limit: Duration) -> Self {
        Self {
            proof_limit,
            stack_pointer_limit: STACK_POINTER_LIMIT,
            has_built_in_fact: true,
            fact_limits: 3,
            rule_steps: 64,
            rule_steps_bytes: 8 << 10,
            pattern_limit: ::search::PATTERN_LIMIT,
            larger_rules: LargerRules::UpTo(200),
            full_matches: 20,
            call_bytes: 128 << 10,
            shown_characters: 100_000,
            listed_characters: 10_000,
            checked_characters: 10_000,
            submission_bytes: 64 << 10,
            submission_rules: 50,
            run_instructions: 50,
            report_characters: 10_000,
            calls_at_once: 4,
            proofs_at_once: NonZero::new(16).expect("it is not 0"),
            check_limit: Duration::from_secs(600),
            needed_limit: Duration::from_secs(30),
        }
    }

    /// What the prover has to know about proofs with steps.
    pub(crate) fn in_steps(&self) -> StepSettings {
        StepSettings {
            has_built_in_fact: self.has_built_in_fact,
            fact_limits: self.fact_limits,
        }
    }
}

/// What all harnesses share of a run: its log, its rules, their proofs and the calls of its
/// agents. `H` has the rest.
///
/// Many threads can call the tools of one run at the same time.
pub struct Shared<'m, H: Harness<'m>> {
    pub(crate) model: &'m TargetModel<'m>,
    /// What the solver has said about work lists and costs, until the program ends. No file
    /// has it.
    pub(crate) cases: Arc<KnownCases<'m>>,
    /// `RUN`, or `RUN/NAME` for an optimization. Its origins and its files have this name.
    pub(crate) name: String,
    /// Where the log is.
    pub(crate) folder: PathBuf,
    pub(crate) settings: Settings,
    pub(crate) catalog: Catalog<'m>,
    /// How many calls of each agent have no answer yet.
    pub(crate) calls: Mutex<BTreeMap<String, usize>>,
    /// See [`Self::contradiction`]. Not in the state, which may be broken after a crash.
    found: Contradictions,
    /// What a test does when a call reaches this place, once.
    #[cfg(test)]
    pub(crate) hook: Mutex<Option<(Step, Hook<'m, H>)>>,
    /// The question and the name of a rule about which a test lets two answers contradict
    /// each other.
    #[cfg(test)]
    pub(crate) contradicts: Mutex<Option<(About, String)>>,
    /// The only lock for everything that follows from the log, also for what `H` keeps.
    pub(crate) state: Mutex<State<'m, H>>,
    /// The one of the state, so that nobody holds the lock while waiting for it.
    pub(crate) bell: Arc<Bell>,
    /// See [`Shared::with_compiler`].
    pub(crate) trials: Option<Trials<'m>>,
    pub(crate) harness: H,
}

#[cfg(test)]
type Hook<'m, H> = Box<dyn FnOnce(&Shared<'m, H>) + Send + 'm>;

/// What only one harness has. Its value is what it keeps beside the state.
pub trait Harness<'m>: Default {
    /// What it follows in the log besides, under the same lock.
    type Own;
    /// Whether agents can submit `combine` rules.
    const TAKES_COMBINES: bool;

    /// For the rules of a run, before any line of the log. An error if it cannot have them.
    fn own(cases: &Arc<KnownCases>, rules: &Rules) -> Result<Self::Own, String>;

    /// Remembers what follows from a line of the log.
    fn add(own: &mut Self::Own, model: &TargetModel, number: u64, event: &Event);

    /// Why the compiler would fail with the rules of this run.
    fn missing(own: &Self::Own) -> Vec<String>;

    /// Who added this rule. `name` is that of the [`Shared`].
    fn origin(&self, own: &Self::Own, rule: &View, name: &str) -> Result<Origin, String>;

    /// The tools of this agent.
    fn tools(&self, own: &Self::Own, agent: &str) -> Vec<Tool>;

    /// Answers a call of a tool, whose line in the log is `number`. A change must be the last
    /// thing that this does, because nothing was changed if it crashes.
    fn answer(
        run: &Shared<'m, Self>,
        number: u64,
        agent: &str,
        call: Call,
        notes: &mut Notes,
    ) -> Result<Answer, String>;

    /// After these contradictions, which the log has if it could be written: whoever has the
    /// same rule must know it too. Returns what was not possible, for whoever started this.
    fn tell_others(&self, _: &TargetModel, _: &[Contradiction]) -> Vec<String> {
        vec![]
    }

    /// Why these rules, which are all proved again, may not be written into the final files.
    fn may_write(&self, _: &TargetModel, _: &Rules) -> Result<(), String> {
        Ok(())
    }

    /// Why nobody may use the final files with these rules, which are there now. Then they say
    /// so themselves, if that is possible.
    fn may_use(&self, _: &TargetModel, _: &Rules) -> Result<(), String> {
        Ok(())
    }

    /// Refuses a text that is over a limit which only this harness has. The log does not get
    /// it either.
    fn is_short(&self, _: &Call) -> Result<(), (Limit, String)> {
        Ok(())
    }
}

/// A place in a call, in [`Shared::finish`] or in [`crate::Run::search`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Called,
    /// The submission fits the other rules.
    Checked,
    Proved,
    /// The answer to a submission is made, but not in the log yet.
    Described,
    /// The state is locked, and the change comes next.
    Locked,
    /// The tool has done its work, and the answer does not have the news yet.
    Worked,
    /// A thread has taken the next step of a submission, and nothing is locked.
    Claimed,
    /// The run ends, and all of its rules are proved again.
    ProvedAgain,
    /// Nothing is against the final files, and they come next. The state is locked.
    MayWrite,
    /// The final files are there, and the state is locked.
    Written,
    /// The rules of the search are proved, and they change the run next.
    SearchProved,
    /// Both sides of a measurement are there, and nothing is locked.
    Prepared,
    /// All programs have run, and the result is not in the log yet.
    Measured,
    /// A check whether a rule is needed that seems to be never used.
    Needed,
}

/// Everything here follows from the lines of the log.
pub(crate) struct State<'m, H: Harness<'m>> {
    pub log: Log,
    pub rules: Rules<'m>,
    pub history: History,
    /// No tool may show this.
    pub answers: Answers,
    /// The file with the proofs, if this run has written one or was about to.
    pub proofs: Option<PathBuf>,
    /// Rings after every change of the state.
    pub bell: Arc<Bell>,
    pub own: H::Own,
}

/// The contradictions that were found since a run or an optimization was opened. Each copy
/// has all of them, so whoever has one can ask at any time.
#[derive(Clone, Default)]
pub struct Contradictions(Arc<Mutex<Found>>);

#[derive(Default)]
struct Found {
    reasons: Vec<String>,
    /// What could not be written about them. Agents never get it.
    not_told: Vec<String>,
}

impl Contradictions {
    /// `not_told` is what could not be written about it.
    pub fn add(&self, reason: String, not_told: Vec<String>) {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.reasons.push(reason);
        all.not_told.extend(not_told);
    }

    /// See [`Shared::contradiction`]. Nobody holds this lock during a proof, so this never
    /// waits for one.
    pub fn text(&self) -> Option<String> {
        let all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let is_found = !all.reasons.is_empty();
        is_found.then(|| also(all.reasons.join("\n"), all.not_told.clone()))
    }
}

/// Why a run accepts nothing more.
pub(crate) enum End {
    /// See [`Event::Ending`].
    Ending,
    /// Its rules are fixed. Everybody can still look at them.
    Finished,
    /// See [`Event::Contradicted`]. With its reason.
    Contradicted(String),
    /// A compiled program gave a wrong result. Unlike the others, this is not in the
    /// history of the log, so the run can be continued. With its reason.
    WrongProgram(String),
}

#[derive(Default)]
pub(crate) struct History {
    /// The last version of the rules for which the log has a warning about register classes.
    pub warned: Option<u64>,
    pub end: Option<End>,
    /// See [`Event::Writing`]. The last one can be only in the log, if the program was
    /// killed before it had written them.
    pub written: Vec<Files>,
    /// No tool may show this.
    pub runner: Vec<RunnerEvent>,
    /// Those that this program has found.
    contradictions: Vec<Contradiction>,
    /// The line of the last [`Event::BetterRules`].
    better: Option<u64>,
}

impl<'m, H: Harness<'m>> Shared<'m, H> {
    /// Starts a run that nobody has started before. The name becomes a folder.
    pub(crate) fn open_new(
        model: &'m TargetModel<'m>,
        folder: &Path,
        name: &str,
        settings: Settings,
    ) -> Result<Self, String> {
        let folder = folder_of(folder, name)?;
        Self::open_with(model, folder, name, settings.clone(), |_| {
            let started = Event::Started {
                isa: model.machine.name.clone(),
                proof_seconds: settings.proof_limit.as_secs_f64(),
                question_seconds: model.question_limit.as_secs_f64(),
                prover: Some(::search::Versions::current()),
            };
            Ok((started, Rules::new(model)))
        })
    }

    /// The same in this folder, with the first line of the log, and the rules after it.
    /// `begin` is only called if the run is new. What it asks the solver, the run knows.
    pub(crate) fn open_with(
        model: &'m TargetModel<'m>,
        folder: PathBuf,
        name: &str,
        settings: Settings,
        begin: impl FnOnce(&Arc<KnownCases<'m>>) -> Result<(Event, Rules<'m>), String>,
    ) -> Result<Self, String> {
        let (mut log, lines) = Log::open(&folder)?;
        if !lines.is_empty() {
            return Err(format!("the run {name} has already started"));
        }
        let cases = KnownCases::new(model);
        let (first, rules) = begin(&cases)?;
        let number = log.append(first.clone())?;
        let mut answers = Answers::default();
        answers.add(model, number, &first);
        let mut state = State::new(&cases, log, rules, answers)?;
        state.follow(model, number, &first);
        Ok(Self::with(cases, name, folder, settings, state, vec![]))
    }

    /// Continues a run from its log, whenever it stopped. All of its rules are proved
    /// again: a run uses no stored proofs. Also returns the calls for
    /// [`Self::answer_rest`].
    ///
    /// `finished` is the folder that [`Self::finish`] and [`Self::write_unfinished`] get. If
    /// two answers about a rule contradict each other, the proofs there say so too (Q317).
    /// `tell_others` is [`Harness::tell_others`].
    pub(crate) fn open_again(
        model: &'m TargetModel<'m>,
        folder: &Path,
        name: &str,
        finished: &Path,
        settings: Settings,
        tell_others: impl FnOnce(&[Contradiction]) -> Vec<String>,
    ) -> Result<(Self, Unanswered), String> {
        let isa = &model.machine.name;
        let folder = folder_of(folder, name)?;
        let may_continue = |lines: &[Line]| match lines.first().map(|line| &line.event) {
            Some(Event::Started { isa: started, .. }) if started == isa => Ok(Answers::default()),
            Some(Event::Started { isa: other, .. }) => {
                Err(format!("the run {name} is for {other}, not {isa}"))
            }
            Some(Event::Optimizes(_)) => Err(format!("{name} is an optimization, and no run")),
            _ => Err(format!("the run {name} has not started")),
        };
        Self::open_again_if(
            model,
            folder,
            name,
            finished,
            settings,
            may_continue,
            tell_others,
        )
    }

    /// The same for the run in this folder, if `may_continue` has no reason against the lines
    /// of its log. Nothing is written before that. It gives the answers in other logs that new
    /// ones are also compared with. `tell_others` is [`Harness::tell_others`].
    pub(crate) fn open_again_if(
        model: &'m TargetModel<'m>,
        folder: PathBuf,
        name: &str,
        finished: &Path,
        settings: Settings,
        may_continue: impl FnOnce(&[Line]) -> Result<Answers, String>,
        tell_others: impl FnOnce(&[Contradiction]) -> Vec<String>,
    ) -> Result<(Self, Unanswered), String> {
        if !folder.exists() {
            return Err(format!("there is no run {name}"));
        }
        let (mut log, lines) = Log::open(&folder)?;
        let isa = &model.machine.name;
        let others = may_continue(&lines)?;
        let mut events = lines.iter().map(|line| &line.event);
        let has_files = events.any(|event| matches!(event, Event::Writing { .. }));
        let proofs = has_files.then(|| proofs_in(&files_of(finished, isa, name), isa));
        let contradictions = contradictions_in(&lines);
        if let Some(reason) = reason_of(&contradictions) {
            // The program can have been killed before it had changed the files.
            let reason = with_files(model, reason, &contradictions, proofs.as_deref());
            return Err(also(reason, tell_others(&contradictions)));
        }
        let mut answers = others.read_another(model, &lines);
        answers.extend(others);
        let cases = KnownCases::new(model);
        let rules = Rules::restore(&cases, &lines, &mut answers, &settings);
        let (rules, questions) = rules.map_err(|why| {
            let found = why.contradictions().to_vec();
            let (reason, problem) = not_again(model, &mut log, proofs.as_deref(), why);
            also(reason, problem.into_iter().chain(tell_others(&found)))
        })?;
        let continued = Event::Continued {
            proof_seconds: settings.proof_limit.as_secs_f64(),
            question_seconds: model.question_limit.as_secs_f64(),
            prover: Some(::search::Versions::current()),
            questions,
        };
        let number = log.append(continued.clone())?;
        answers.add(model, number, &continued);
        let unanswered = unanswered(&lines);
        let mut state = State::new(&cases, log, rules, answers)?;
        state.proofs = proofs;
        let run = Self::with(cases, name, folder, settings, state, lines);
        Ok((run, unanswered))
    }

    /// Answers the calls that the program did not answer before it stopped. A harness first
    /// restores what it keeps beside the state.
    pub(crate) fn answer_rest(&self, unanswered: Unanswered) -> Result<(), String> {
        for (call, (answer, refused)) in unanswered {
            self.state()?.record(
                self.model,
                Event::Answered {
                    call,
                    answer: Err(answer),
                    milliseconds: 0,
                    questions: Questions::default(),
                    refused,
                    limit: None,
                },
            )?;
        }
        Ok(())
    }

    pub(crate) fn with(
        cases: Arc<KnownCases<'m>>,
        name: &str,
        folder: PathBuf,
        settings: Settings,
        mut state: State<'m, H>,
        lines: Vec<Line>,
    ) -> Self {
        let model = cases.model;
        for Line { number, event, .. } in lines {
            state.follow(model, number, &event);
        }
        Self {
            model,
            cases,
            name: name.into(),
            folder,
            settings,
            catalog: Catalog::new(model),
            calls: Mutex::default(),
            found: Contradictions::default(),
            #[cfg(test)]
            hook: Mutex::default(),
            #[cfg(test)]
            contradicts: Mutex::default(),
            bell: Arc::clone(&state.bell),
            state: Mutex::new(state),
            trials: None,
            harness: H::default(),
        }
    }

    pub fn model(&self) -> &'m TargetModel<'m> {
        self.model
    }

    /// Together with its answers, because those of another limit or ISA do not count.
    #[cfg(test)]
    pub(crate) fn change_model(&mut self, model: &'m TargetModel<'m>) {
        self.model = model;
        self.cases = KnownCases::new(model);
    }

    /// Where the log is.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// The text of all rules, as a rule file.
    pub fn rules(&self) -> Result<String, String> {
        Ok(self.state()?.rules.text())
    }

    /// Writes what the program that starts the agents did.
    /// Also after a wrong result: the run can continue, so its log must have all tokens.
    pub fn record_runner(&self, event: RunnerEvent) -> Result<u64, String> {
        let mut state = self.locked()?;
        if let Some(End::Contradicted(reason)) = &state.history.end {
            return Err(reason.clone());
        }
        state.record(self.model, Event::Runner(event))
    }

    /// All of these events since the run started, also before it was continued. Without
    /// the messages, which are only in the log.
    pub fn runner_events(&self) -> Result<Vec<RunnerEvent>, String> {
        Ok(self.state()?.history.runner.clone())
    }

    /// Only does something in tests that want it.
    pub(crate) fn reach(&self, step: Step) {
        #[cfg(test)]
        {
            let hook = self.hook.lock().unwrap().take_if(|(at, _)| *at == step);
            if let Some((_, act)) = hook {
                act(self);
            }
        }
        #[cfg(not(test))]
        let _ = step;
    }

    /// The state, whether the run goes on or not.
    pub(crate) fn locked(&self) -> Result<MutexGuard<'_, State<'m, H>>, String> {
        // After a crash in the middle of a change, only the log is right.
        let state = self.state.lock();
        state.map_err(|_| "the tool crashed, so the run must be continued again".into())
    }

    /// The state of a run that nobody has to look at first.
    pub(crate) fn state(&self) -> Result<MutexGuard<'_, State<'m, H>>, String> {
        let state = self.locked()?;
        match &state.history.end {
            Some(End::Contradicted(reason) | End::WrongProgram(reason)) => Err(reason.clone()),
            _ => Ok(state),
        }
    }

    /// Answers a call in JSON. The error is for the agent, too.
    pub fn call_json(&self, agent: &str, tool: &str, arguments: &Value) -> Result<Answer, String> {
        let length = tool.len() + arguments.to_string().len();
        let most = self.settings.call_bytes;
        if length > most {
            let error = format!(
                "the arguments of this call have {length} bytes with the name of the tool, and at most {most} are allowed. \
                 Nothing was read"
            );
            // Nobody knows whether this is the name of a tool, so it can be long, too.
            let tool = tool.chars().take(100).collect::<String>();
            return Err(self.refuse(agent, &tool, Limit::CallBytes, error)?);
        }
        let tools = self.harness.tools(&self.locked()?.own, agent);
        match tools::read(&tools, tool, arguments) {
            Ok(call) => self.call(agent, call),
            Err(error) => {
                let is_change = tools::is_change(tool);
                self.state()?.log.append(Event::Malformed {
                    agent: agent.into(),
                    tool: tool.into(),
                    arguments: arguments.to_string(),
                    error: error.clone(),
                    refused: is_change.then_some(Reason::Arguments).into_iter().collect(),
                })?;
                Err(error)
            }
        }
    }

    /// Answers a call of a tool. The call and the answer are in the log before the
    /// agent gets it.
    pub fn call(&self, agent: &str, call: Call) -> Result<Answer, String> {
        let start = Instant::now();
        let running = Running::begin(self, agent).map_err(|error| (Limit::CallsAtOnce, error));
        let allowed = running.and_then(|running| self.is_short(&call).map(|()| running));
        let _running = match allowed {
            Ok(running) => running,
            Err((limit, error)) => {
                return Err(self.refuse(agent, call.tool(), limit, error)?);
            }
        };
        let event = Event::Called {
            agent: agent.into(),
            call: call.clone(),
        };
        let number = self.state()?.record(self.model, event)?;
        let is_change = call.is_change();
        let mut notes = Notes::default();
        let work = || {
            self.reach(Step::Called);
            H::answer(self, number, agent, call, &mut notes)
        };
        // A change is the last thing that a tool does, so a crash is always before it. If
        // the state was locked, the next line fails, and continuing the run answers this
        // call.
        let answer = catch_unwind(AssertUnwindSafe(work));
        let answer = answer.unwrap_or_else(|_| {
            Err("the tool crashed. Nothing was changed. Please report this problem".into())
        });
        let is_refused = match &answer {
            Ok(Answer::Change(changed)) => !changed.is_done,
            Ok(_) => false,
            Err(_) => is_change,
        };
        if is_refused && notes.refused.is_empty() {
            // Every other reason was noted where it was found.
            notes.refused.insert(Reason::ToolFailed);
        }
        let logged = match &answer {
            Ok(answer) => Ok(serde_json::to_value(answer).map_err(|error| error.to_string())?),
            Err(error) => Err(error.clone()),
        };
        // Also if the run has stopped in the meantime.
        self.locked()?.record(
            self.model,
            Event::Answered {
                call: number,
                answer: logged,
                milliseconds: milliseconds(start.elapsed()),
                questions: notes.questions,
                refused: notes.refused,
                limit: notes.limit,
            },
        )?;
        answer
    }

    /// Writes that a call is over a limit, without its text. Returns the error for the
    /// agent.
    fn refuse(
        &self,
        agent: &str,
        tool: &str,
        limit: Limit,
        error: String,
    ) -> Result<String, String> {
        let refused = tools::is_change(tool).then_some(Reason::Limit);
        self.state()?.log.append(Event::Refused {
            agent: agent.into(),
            tool: tool.into(),
            error: error.clone(),
            refused: refused.into_iter().collect(),
            limit,
        })?;
        Ok(error)
    }

    /// Refuses a text that is too long. The log does not get it either. The rules that a
    /// submission replaces are a part of it: other agents see them, too.
    fn is_short(&self, call: &Call) -> Result<(), (Limit, String)> {
        let submission = |length| {
            let most = self.settings.submission_bytes;
            let advice = "Submit it in parts";
            (
                Limit::SubmissionBytes,
                "submission",
                "bytes",
                length,
                most,
                advice,
            )
        };
        let (limit, what, unit, length, most, advice) = match call {
            Call::Check(CheckArguments { run: Some(run), .. }) => {
                let text = serde_json::to_string(run).expect("it was read from such a text");
                (
                    Limit::SubmissionBytes,
                    "text of the call",
                    "bytes",
                    text.len(),
                    self.settings.submission_bytes,
                    "Give fewer instructions or values",
                )
            }
            Call::Check(CheckArguments {
                rules: Some(rules), ..
            }) => submission(rules.len()),
            Call::SubmitRule(SubmitRuleArguments {
                rules,
                replaces,
                proofs,
            })
            | Call::SubmitChange(SubmitChangeArguments {
                rules,
                replaces,
                proofs,
                ..
            }) => {
                let replaced = replaces.iter().map(|id| id.name.len());
                let proofs = proofs.as_ref().map_or(0, String::len);
                submission(rules.len() + proofs + replaced.sum::<usize>())
            }
            Call::ReportProblem(ReportProblemArguments { text, .. })
            | Call::Report(ReportArguments { text, .. }) => {
                let most = self.settings.report_characters;
                let length = text.chars().count();
                (
                    Limit::ReportCharacters,
                    "report",
                    "characters",
                    length,
                    most,
                    "Say it in fewer words",
                )
            }
            call => return self.harness.is_short(call),
        };
        no_longer_than(most, length, (what, unit), advice).map_err(|error| (limit, error))
    }

    pub(crate) fn check_or_run(
        &self,
        arguments: CheckArguments,
        notes: &mut Notes,
    ) -> Result<Answer, String> {
        match arguments {
            CheckArguments {
                rules: Some(rules),
                run: None,
            } => self.check(&rules, notes),
            CheckArguments {
                rules: None,
                run: Some(arguments),
            } => self.run_given(&arguments, notes),
            _ => Err(CheckArguments::NOT_ONE.into()),
        }
    }

    /// The rules of a submission, each with its text.
    pub(crate) fn read(
        &self,
        text: &str,
        notes: &mut Notes,
    ) -> Result<Vec<(String, Rule)>, (Reason, String)> {
        let rules = RuleSet::split(self.model, text).map_err(|why| {
            // Otherwise, nobody knows whether the rules are wrong.
            let NoList::Refused(error) = why else {
                return no_list(self.model, why);
            };
            let has_steps = text
                .lines()
                .any(|line| line.trim_start().starts_with("proof "));
            let hint = match error.contains("has no instruction form") {
                _ if has_steps => ". Blocks `proof RULE` belong into the argument `proofs`",
                true => ". `find_instructions` shows which names there are",
                false => "",
            };
            (Reason::Format, error + hint)
        })?;
        if !H::TAKES_COMBINES {
            only_selection(rules.iter().map(|(_, rule)| rule)).map_err(|e| (Reason::Format, e))?;
        }
        let most = self.settings.submission_rules;
        match rules.len() > most {
            true => {
                let text = format!(
                    "the submission has {} rules, and at most {most} are allowed. Submit them in \
                     parts",
                    rules.len()
                );
                notes.limit = Some(Limit::SubmissionRules);
                Err((Reason::Limit, text))
            }
            false => Ok(rules),
        }
    }

    /// The steps for rules of a submission, by the name of the rule. Refuses a block that is
    /// for none of them, or does not fit its rule.
    pub(crate) fn read_steps(
        &self,
        text: &str,
        rules: &[(String, Rule)],
        notes: &mut Notes,
    ) -> Result<AllSteps, (Reason, String)> {
        let refuse = |error| format!("`proofs`: {error}");
        let wrong = |error| (Reason::Format, refuse(error));
        let mut all = vec![];
        for proof in blocks(self.model, text, rules).map_err(wrong)? {
            let proof = proof.map_err(wrong)?;
            let bytes = proof.text(self.model).len();
            for (limit, what, count, most) in [
                (
                    Limit::RuleSteps,
                    "steps, where each case counts too",
                    proof.count(),
                    self.settings.rule_steps,
                ),
                (
                    Limit::RuleStepsBytes,
                    "bytes",
                    bytes,
                    self.settings.rule_steps_bytes,
                ),
            ] {
                if count > most {
                    notes.limit = Some(limit);
                    let error = format!("it has {count} {what}, and at most {most} are allowed");
                    return Err((Reason::Limit, refuse(in_block(&proof.rule, error))));
                }
            }
            all.push(proof);
        }
        Ok(with_settings(&all, self.settings.in_steps()))
    }

    /// Asks whether a rule may move the stack pointer, with its steps if it has some.
    fn mark(
        &self,
        rule: &(String, Rule),
        steps: &AllSteps,
        questions: &mut Vec<StackPointer>,
    ) -> Result<Result<Marked<'m>, NotProved>, String> {
        let steps = steps.get(&rule.1.name).cloned();
        self.mark_with(rule, questions, |text, limit| {
            Marked::in_steps(self.model, text, steps, limit)
        })
    }

    /// The same, with `ask`. Stops the run as [`Self::prove_all`] does, also if the answer
    /// contradicts an earlier one about the same rule.
    pub(crate) fn mark_with(
        &self,
        (text, rule): &(String, Rule),
        questions: &mut Vec<StackPointer>,
        ask: impl FnOnce(&str, Duration) -> Result<Marked<'m>, NotProved>,
    ) -> Result<Result<Marked<'m>, NotProved>, String> {
        let marked = ask(text, self.settings.stack_pointer_limit);
        #[cfg(test)]
        let marked = self.contradict(About::StackPointer, rule, marked);
        if let Ok(marked) = &marked {
            questions.extend(marked.question());
            self.compare(New::stack_pointer(marked))?;
        }
        self.stop_if_contradicted(About::StackPointer, text, rule, marked)
    }

    /// Proves each rule with `prove`, which gets its index. Goes on after one that is not
    /// proved, so that the agent hears about all of them. If two answers contradict each
    /// other, the whole run stops, and nobody uses any of these rules.
    pub(crate) fn prove_all(
        &self,
        rules: &[(String, Rule)],
        proofs: &mut Vec<Proof>,
        mut prove: impl FnMut(usize) -> Result<(Result<ProvedRule<'m>, NotProved>, Proof), String>,
    ) -> Result<Vec<Result<ProvedRule<'m>, NotProved>>, String> {
        let results = rules.iter().enumerate().map(|(index, (text, rule))| {
            let (result, proof) = prove(index)?;
            #[cfg(test)]
            let result = self.contradict(About::Rule, rule, result);
            proofs.push(proof);
            let result = self.stop_if_contradicted(About::Rule, text, rule, result)?;
            self.compare(New::rule(rule, text, &result))?;
            Ok(result)
        });
        results.collect()
    }

    /// Stops the run if this answer contradicts an earlier one about the same rule.
    fn compare(&self, new: Option<New>) -> Result<(), String> {
        let Some(new) = new else {
            return Ok(());
        };
        let contradiction = self.locked()?.answers.add_new(&new);
        contradiction.map_or(Ok(()), |why| Err(self.stop(vec![why])))
    }

    fn stop_if_contradicted<T>(
        &self,
        about: About,
        text: &str,
        rule: &Rule,
        result: Result<T, NotProved>,
    ) -> Result<Result<T, NotProved>, String> {
        match result {
            Err(NotProved::Contradicted(both)) => {
                Err(self.stop(vec![contradiction(about, &rule.name, text, &both)]))
            }
            result => Ok(result),
        }
    }

    #[cfg(test)]
    fn contradict<T>(
        &self,
        about: About,
        rule: &Rule,
        result: Result<T, NotProved>,
    ) -> Result<T, NotProved> {
        match &*self.contradicts.lock().unwrap() {
            Some((wanted, name)) if (*wanted, name) == (about, &rule.name) => {
                Err(NotProved::Contradicted("both answers".into()))
            }
            _ => result,
        }
    }

    /// See [`State::not_again`]. Then others hear of it. What was not possible is only for
    /// whoever started this ([`Self::contradiction`]): agents must stop in any case.
    fn not_again(&self, state: &mut State<'m, H>, why: NotAgain) -> String {
        let found = why.contradictions().to_vec();
        let (reason, problem) = state.not_again(self.model, why);
        self.tell_others(&reason, problem, &found);
        reason
    }

    fn tell_others(&self, reason: &str, problem: Option<String>, found: &[Contradiction]) {
        if found.is_empty() {
            return;
        }
        let told = self.harness.tell_others(self.model, found);
        let not_told = problem.into_iter().chain(told);
        self.found.add(reason.into(), not_told.collect());
    }

    /// All contradictions since this was opened, together with what could not be written about
    /// them. Then nobody may continue before a person has looked at it. The log may not have
    /// them, so whoever started this must hear it, whatever else has stopped the work.
    pub fn contradiction(&self) -> Option<String> {
        self.found.text()
    }

    /// For somebody who asks for [`Self::contradiction`] later.
    pub fn contradictions(&self) -> Contradictions {
        self.found.clone()
    }

    /// Ends the run without its result, because the prover may have a mistake. Returns
    /// what everybody gets as an answer from now on.
    pub(crate) fn stop(&self, mut why: Vec<Contradiction>) -> String {
        match self.locked() {
            Ok(mut state) => {
                // Two threads can find one at the same time. Everybody hears the first, but one
                // about another rule must not get lost.
                if let Some(End::Contradicted(first)) = &state.history.end {
                    let first = first.clone();
                    let known = &state.history.contradictions;
                    why.retain(|why| !known.iter().any(|known| known.is_same(why)));
                    if !why.is_empty() {
                        self.not_again(&mut state, NotAgain::Wrong(why));
                    }
                    return first;
                }
                self.not_again(&mut state, NotAgain::Wrong(why))
            }
            // The run has to be continued. The rule is not in it, whatever happens then.
            Err(error) => {
                let reason = also(reason_of(&why).unwrap_or_default(), [error]);
                self.tell_others(&reason, None, &why);
                reason
            }
        }
    }

    /// The rules that are wrong for random inputs, with a line for the log for each. Stops the
    /// run as [`Self::compare`] does.
    pub(crate) fn test_all(
        &self,
        rules: &[(String, Rule)],
        proofs: &mut Vec<Proof>,
    ) -> Result<Vec<NotProved>, String> {
        let mut problems = vec![];
        for (text, rule) in rules {
            let start = Instant::now();
            // Every other result leaves the answer to the solver.
            if let Err(Failure::Example(example)) =
                prover::random_inputs(self.model, rule, About::Rule)
            {
                let result = Err::<(), _>(NotProved::Wrong(example.clone()));
                proofs.push(Proof {
                    answer: Verdict::of(&result),
                    ..Proof::since(start, rule, text, example)
                });
                self.compare(New::rule(rule, text, &result))?;
                problems.extend(result.err());
            }
        }
        Ok(problems)
    }

    /// Asks about the stack pointer for each rule. If there is no answer for a reason that
    /// is not the time, returns that, with a line for the log for each.
    pub(crate) fn mark_all(
        &self,
        rules: &[(String, Rule)],
        steps: &AllSteps,
        questions: &mut Questions,
    ) -> Result<Result<Vec<Marked<'m>>, Vec<NotProved>>, String> {
        let mut marked = vec![];
        let mut problems = vec![];
        for rule in rules {
            let start = Instant::now();
            match self.mark(rule, steps, &mut questions.stack_pointer)? {
                Ok(rule) => marked.push(rule),
                Err(problem) => {
                    let proof = Proof::since(start, &rule.1, &rule.0, String::new());
                    questions.proofs.push(proof);
                    problems.push(problem);
                }
            }
        }
        Ok(match problems.is_empty() {
            true => Ok(marked),
            false => Err(problems),
        })
    }

    pub(crate) fn find(
        &self,
        wanted: &FindInstructionsArguments,
        instructions: &[Instruction],
    ) -> Result<Answer, String> {
        let Settings {
            full_matches,
            listed_characters,
            ..
        } = self.settings;
        let most = (full_matches, listed_characters);
        let found = self.catalog.find(wanted, instructions, most)?;
        Ok(Answer::Instructions(found))
    }

    fn check(&self, text: &str, notes: &mut Notes) -> Result<Answer, String> {
        let rules = self.read(text, notes).map_err(|(_, error)| error)?;
        let Questions {
            proofs,
            stack_pointer,
        } = &mut notes.questions;
        let results = self.prove_all(&rules, proofs, |index| {
            let start = Instant::now();
            Ok(
                match self.mark(&rules[index], &AllSteps::new(), stack_pointer)? {
                    Ok(marked) => prove(&marked, self.settings.proof_limit),
                    Err(why) => {
                        let proof =
                            Proof::since(start, &rules[index].1, &rules[index].0, String::new());
                        (Err(why), proof)
                    }
                },
            )
        })?;
        Ok(Answer::Check(Checked {
            rules: self.results_of(&rules, proofs, &results),
            not_checked: "This tool cannot yet compare instructions with other instructions.",
        }))
    }

    /// Runs instructions on the values of the agent. This asks no solver and makes no rule.
    fn run_given(&self, arguments: &RunArguments, notes: &mut Notes) -> Result<Answer, String> {
        let steps = given::read(self.model, &arguments.instructions)?;
        let most = self.settings.run_instructions;
        if steps.len() > most {
            notes.limit = Some(Limit::RunInstructions);
            return Err(format!(
                "there are {} instructions, and at most {most} are allowed",
                steps.len()
            ));
        }
        let mut values = Values::default();
        for (name, value) in &arguments.values {
            let value = value.read().map_err(|error| format!("`{name}`: {error}"))?;
            values.add(self.model, name, value)?;
        }
        for (address, bytes) in &arguments.memory {
            let address = GivenNumber::Text(address.clone()).read()?;
            let address = u32::try_from(address).map_err(|_| "an address cannot be negative")?;
            values.add_memory(address, bytes)?;
        }
        let steps = given::run(self.model, &steps, &values)?;
        let length: usize = steps.iter().map(|line| line.chars().count()).sum();
        let most = self.settings.shown_characters;
        if length > most {
            return Err(format!(
                "the answer would have {length} characters, and at most {most} are allowed. Give \
                 shorter names"
            ));
        }
        Ok(Answer::Ran(Ran { steps }))
    }

    /// What an agent may know about these proofs, in the same order. All are about some of
    /// `rules`.
    pub(crate) fn results_of(
        &self,
        rules: &[(String, Rule)],
        proofs: &[Proof],
        results: &[Result<ProvedRule, NotProved>],
    ) -> Vec<RuleResult> {
        let cost = |proof: &Proof| {
            let (_, rule) = rules
                .iter()
                .find(|(text, _)| proof.text.as_ref() == Some(text))?;
            self.catalog.costs.of_rule(rule)
        };
        let results = proofs
            .iter()
            .zip(results)
            .map(|(proof, result)| RuleResult {
                name: proof.rule.clone(),
                is_proved: result.is_ok(),
                cost: cost(proof),
                problem: result.as_ref().err().cloned(),
                note: (result.is_ok() && !proof.hidden_steps.is_empty())
                    .then_some("proved, with additional steps that you cannot see"),
                random_inputs: proof
                    .only_near
                    .as_ref()
                    .map(|text| format!("{text}. This is no error. The proof decides.")),
                stack_pointer: result
                    .as_ref()
                    .ok()
                    .and_then(|rule| rule.marked().stack_pointer()),
            });
        results.collect()
    }

    /// Lets agents use `compile`. Its files are in a folder beside the log.
    pub fn with_compiler(mut self, compiler: Compiler) -> Self {
        // What an optimization measures must come from its own one.
        assert!(self.trials.is_none(), "there is a compiler already");
        let folder = self.folder.join(COMPILER);
        self.trials = Some(Trials::new(self.model, folder, compiler, false));
        self
    }

    /// Starts to build the compiler with the rules that are there before the agents start. A
    /// failure is only in the log, because agents can work without `compile`.
    pub fn prepare_compiler(&self) -> Result<(), String> {
        let Some(trials) = &self.trials else {
            return Ok(());
        };
        let rules = self.state()?.rules.clone();
        let mut notes = vec![];
        let prepared = trials.prepare(&set_of(&rules.marked()), rules.version(), &mut notes);
        self.note_compiler(None, notes)?;
        match prepared {
            // Agents hear what is wrong with the rules when they call `compile`.
            Ok(()) | Err(Failed::Agent(_)) => Ok(()),
            Err(
                Failed::Tool(why)
                | Failed::Build(why)
                | Failed::BuildAgain(why)
                | Failed::WrongResult { why, .. },
            ) => self.compiler_failed(None, why, None),
        }
    }

    /// Deletes the build of LLVM, if there is one, after the last call. If that fails, only
    /// the log says so.
    pub fn remove_compiler(&self) -> Result<(), String> {
        let Some(trials) = &self.trials else {
            return Ok(());
        };
        let (failed, removed) = trials.remove_build();
        for why in failed.into_iter().chain(removed.err()) {
            self.compiler_failed(None, why, None)?;
        }
        Ok(())
    }

    pub(crate) fn compile(
        &self,
        call: u64,
        arguments: &CompileArguments,
    ) -> Result<Answer, String> {
        let trials = self.trials.as_ref();
        let trials = trials.ok_or(include_str!(
            "../../../prompts/selection/compile/no-compiler.txt"
        ))?;
        // Only what is proved and added.
        let rules = {
            let state = self.state()?;
            match state.why_ended() {
                Some(why) => return Err(why),
                None => state.rules.clone(),
            }
        };
        let mut notes = vec![];
        let set = set_of(&rules.marked());
        let answer = trials.compile(&set, rules.version(), arguments, &mut notes);
        self.note_compiler(Some(call), notes)?;
        let failed = match answer {
            Ok(answer) => return Ok(answer),
            Err(failed) => failed,
        };
        let (what, why) = match failed {
            Failed::Agent(why) => return Err(why),
            Failed::Tool(why) => (
                include_str!("../../../prompts/selection/compile/tool-failed.txt"),
                why,
            ),
            Failed::Build(why) => (
                include_str!("../../../prompts/selection/compile/build-failed.txt"),
                why,
            ),
            Failed::BuildAgain(why) => {
                self.compiler_failed(Some(call), why, None)?;
                return Ok(Answer::Building(Building::again()));
            }
            Failed::WrongResult {
                program,
                level,
                why,
            } => return Err(self.stop_for(call, &program, level, why)?),
        };
        self.compiler_failed(Some(call), why, None)?;
        Err(what.into())
    }

    /// Stops the run, because all rules of the wrong program are proved, so the tool has a
    /// mistake. Returns what everybody gets as an answer until somebody continues the run.
    fn stop_for(
        &self,
        call: u64,
        program: &str,
        level: Level,
        why: String,
    ) -> Result<String, String> {
        let option = level.option();
        let reason = include_str!("../../../prompts/selection/compile/wrong-result.txt")
            .replace("{program}", program)
            .replace("{option}", option);
        // First the log, so that nobody misses it.
        self.compiler_failed(Some(call), why, Some(run_of(program, level)))?;
        let mut state = self.locked()?;
        if state.history.end.is_none() {
            state.history.end = Some(End::WrongProgram(reason.clone()));
            state.bell.ring();
        }
        Ok(reason)
    }

    /// Why the run has stopped, if a compiled program gave a wrong result. Then a person must
    /// look at it, before it continues.
    pub fn wrong_program(&self) -> Option<String> {
        match &self.locked().ok()?.history.end {
            Some(End::WrongProgram(reason)) => Some(reason.clone()),
            _ => None,
        }
    }

    pub(crate) fn note_compiler(
        &self,
        call: Option<u64>,
        notes: Vec<CompilerNote>,
    ) -> Result<(), String> {
        for note in notes {
            let mut state = self.locked()?;
            // The compiler is made again when the run continues, with the same rules.
            if let CompilerNote::UnneededClasses { version, .. } = &note
                && state.history.warned == Some(*version)
            {
                continue;
            }
            state.record(self.model, Event::CompilerNoted { call, note })?;
        }
        Ok(())
    }

    pub(crate) fn compiler_failed(
        &self,
        call: Option<u64>,
        why: String,
        wrong_program: Option<String>,
    ) -> Result<(), String> {
        let event = Event::CompilerFailed {
            call,
            why,
            wrong_program,
        };
        self.locked()?.log.append(event).map(|_| ())
    }

    /// Ends the run: proves all rules again, and writes them to `ISA/RUN` inside of
    /// `folder`, with a file that has their proofs. `versions` says what the proofs depend
    /// on. Returns why the compiler would fail, which the folder says too.
    ///
    /// If a rule is not proved again, nothing is written, and this can be repeated.
    pub fn finish(&self, folder: &Path, versions: &Versions) -> Result<Vec<String>, String> {
        let missing = self.write(folder, versions, true)?;
        // The run has ended, so nobody needs its compiler. What is left does no harm.
        self.remove_compiler()?;
        Ok(missing)
    }

    /// The same for a run that stops before its work is done. It does not end, and the
    /// next call of this or of [`Self::finish`] replaces the files.
    pub fn write_unfinished(
        &self,
        folder: &Path,
        versions: &Versions,
    ) -> Result<Vec<String>, String> {
        self.write(folder, versions, false)
    }

    fn write(
        &self,
        folder: &Path,
        versions: &Versions,
        is_last: bool,
    ) -> Result<Vec<String>, String> {
        let isa = &self.model.machine.name;
        let rules = self.state()?.rules.clone();
        let proved = rules.prove_again(&self.settings);
        self.reach(Step::ProvedAgain);
        let mut state = self.state()?;
        let folder = files_of(folder, isa, &self.name);
        let (rules, questions) = proved.map_err(|why| {
            let reason = self.not_again(&mut state, why);
            self.contradiction().unwrap_or(reason)
        })?;
        if state.rules.version() != rules.version() {
            return Err("the rules changed while the run was ending".into());
        }
        // As late as possible, because others can find contradictions during the proofs.
        self.harness.may_write(self.model, &rules)?;
        self.reach(Step::MayWrite);
        let missing = H::missing(&state.own);
        let proofs = ProofFile {
            versions: versions.clone(),
            entries: rules.entries(|rule| self.harness.origin(&state.own, rule, &self.name))?,
        };
        let rules_file = format!("{isa}.rules");
        let mut files = Files::from([
            (rules_file.clone(), rules.text()),
            (format!("{isa}.proofs"), proofs.to_string()),
        ]);
        if !missing.is_empty() {
            let title = "These rules are INCOMPLETE. Programs that need one of these entries of \
                         the work list do not compile:";
            let text = format!("{title}\n\n{}\n", missing.join("\n"));
            files.insert(INCOMPLETE.into(), text);
        }
        let is_finished = matches!(state.history.end, Some(End::Finished));
        // Nothing changes any more, also if another version of the tool has proved the rules
        // now, or if the solver had an answer about the stack pointer this time.
        if is_finished
            && let Some(last) = state.history.written.last()
            && last.get(&rules_file) == files.get(&rules_file)
        {
            files.clone_from(last);
        }
        // Stopping again without anything new leaves the log as it is.
        let has_new_files = state.history.written.last() != Some(&files);
        if !is_finished && (is_last || has_new_files) {
            state.record(self.model, Event::ProvedAgain(questions))?;
        }
        // Also at the end: if the program is killed there, the next proofs can be others, and
        // must replace these.
        if !is_finished && has_new_files {
            let files = files.clone();
            state.record(self.model, Event::Writing { files })?;
        }
        let is_new = is_last && state.history.end.is_none();
        if is_new {
            state.record(self.model, Event::Ending)?;
        }
        state.proofs = Some(proofs_in(&folder, isa));
        if let Err(error) = write_whole(&folder, &files, &state.history.written) {
            // Nothing is written, so the run can go on.
            if is_new {
                state.history.end = None;
            }
            return Err(error);
        }
        self.reach(Step::Written);
        // Q604. Whoever finds a contradiction writes its log first, and then marks the files that
        // are there. So either it has seen these files, or this sees its log. Before the last
        // line, so that the next try does all of this again if the program is killed here.
        self.harness.may_use(self.model, &rules)?;
        if is_last && !is_finished {
            state.record(self.model, Event::Finished)?;
        }
        Ok(missing)
    }
}

/// The file that says for which entries of the work list there are no rules. Otherwise, it is not
/// there.
pub const INCOMPLETE: &str = "INCOMPLETE.txt";

pub(crate) const HAS_ENDED: &str =
    "the run has ended, and its rules do not change any more. Stop here";

impl<'m, H: Harness<'m>> State<'m, H> {
    /// [`not_again`]. After a contradiction, the run has ended, for the first reason.
    fn not_again(&mut self, model: &TargetModel, why: NotAgain) -> (String, Option<String>) {
        let found = why.contradictions();
        if !found.is_empty() {
            if !matches!(self.history.end, Some(End::Contradicted(_))) {
                self.history.end = reason_of(found).map(End::Contradicted);
            }
            self.history.contradictions.extend_from_slice(found);
            self.bell.ring();
        }
        not_again(model, &mut self.log, self.proofs.as_deref(), why)
    }

    /// Why the rules cannot change any more, if they cannot.
    pub(crate) fn why_ended(&self) -> Option<String> {
        self.history.end.as_ref().map(|end| match end {
            End::Ending | End::Finished => HAS_ENDED.into(),
            End::Contradicted(reason) | End::WrongProgram(reason) => reason.clone(),
        })
    }

    /// Without the history, and without files.
    pub(crate) fn new(
        cases: &Arc<KnownCases<'m>>,
        log: Log,
        rules: Rules<'m>,
        answers: Answers,
    ) -> Result<Self, String> {
        let own = H::own(cases, &rules)?;
        Ok(Self {
            log,
            rules,
            history: History::default(),
            answers,
            proofs: None,
            bell: Arc::default(),
            own,
        })
    }

    /// Writes a line, and remembers what follows from it.
    pub(crate) fn record(&mut self, model: &TargetModel, event: Event) -> Result<u64, String> {
        let number = self.log.append(event.clone())?;
        self.follow(model, number, &event);
        self.answers.add(model, number, &event);
        Ok(number)
    }

    /// See [`Rules::commit`]. What follows from the change is remembered as when the run
    /// continues, except the work list.
    pub(crate) fn commit(
        &mut self,
        model: &TargetModel,
        version: u64,
        call: u64,
        removed: &[String],
        added: Vec<ProvedRule<'m>>,
    ) -> Result<(), NotChanged> {
        let Self { rules, log, .. } = self;
        let (line, event) = rules.commit(version, call, removed, added, log)?;
        self.follow(model, line, &event);
        Ok(())
    }

    /// Remembers what follows from a line of the log.
    fn follow(&mut self, model: &TargetModel, number: u64, event: &Event) {
        self.history.add(number, event);
        H::add(&mut self.own, model, number, event);
        self.bell.ring();
    }
}

impl History {
    pub fn add(&mut self, number: u64, event: &Event) {
        match event {
            Event::BetterRules(_) => self.better = Some(number),
            // No agent works on a later part. Only its files are missing.
            Event::Changed(change) if self.better == Some(change.call()) => {
                self.end = Some(End::Ending);
            }
            Event::Writing { files } => self.written.push(files.clone()),
            Event::Ending => self.end = Some(End::Ending),
            // The rules could not be written then, and the run went on.
            Event::Changed(_) => self.end = None,
            Event::Finished => self.end = Some(End::Finished),
            Event::CompilerNoted {
                note: CompilerNote::UnneededClasses { version, .. },
                ..
            } => self.warned = Some(*version),
            // Nobody reads these again during a run, and they are long.
            Event::Runner(RunnerEvent::Message { .. }) => {}
            Event::Runner(event) => self.runner.push(event.clone()),
            _ => {}
        }
    }
}

pub(crate) fn current(view: View) -> CurrentRule {
    CurrentRule {
        id: RuleId {
            name: view.rule.name.clone(),
            number: view.number,
        },
        text: view.text.into(),
    }
}

/// The first of these that have at most this many characters together, as JSON. One that
/// is too long alone is left out, so that it does not hide the others.
pub(crate) fn fitting<T: Serialize>(all: impl Iterator<Item = T>, most: usize) -> Vec<T> {
    fitting_beside(all, most, &mut 0)
}

/// The same for one of several lists that have at most this many characters together. `used`
/// counts them.
pub(crate) fn fitting_beside<T: Serialize>(
    all: impl Iterator<Item = T>,
    most: usize,
    used: &mut usize,
) -> Vec<T> {
    fitting_by(all, most, used, shown_length)
}

/// The same with another length for each.
pub(crate) fn fitting_by<T>(
    all: impl Iterator<Item = T>,
    most: usize,
    used: &mut usize,
    length: impl Fn(&T) -> usize,
) -> Vec<T> {
    let all = all.map(|one| {
        let length = length(&one);
        (one, length)
    });
    let possible = all.filter(|(_, length)| *length <= most);
    let fits = possible.take_while(|(_, length)| {
        let is_in = *used + length <= most;
        *used += if is_in { *length } else { 0 };
        is_in
    });
    fits.map(|(one, _)| one).collect()
}

/// The first part of a list whose next part an agent can ask for. It has at least one, if there
/// is one: one that is too long fills a whole answer, because nobody would ever see it otherwise.
pub(crate) fn first_part<T: Serialize>(all: impl Iterator<Item = T>, most: usize) -> Vec<T> {
    // With 0, everything would fit.
    let most = most.max(1);
    fitting_by(all, most, &mut 0, |one| shown_length(one).min(most))
}

/// How many of a list an agent has seen, if it goes on `after` the one with this name. An error
/// has the name, if the list does not have it.
pub(crate) fn seen<'a>(
    after: Option<&'a str>,
    mut names: impl Iterator<Item = &'a str>,
) -> Result<usize, &'a str> {
    after.map_or(Ok(0), |after| {
        let last = names.position(|name| name == after);
        last.map(|last| last + 1).ok_or(after)
    })
}

/// How many characters an agent gets for this.
pub(crate) fn shown_length(shown: &impl Serialize) -> usize {
    let text = serde_json::to_string(shown).expect("the log could write it");
    text.chars().count()
}

/// Refuses a text for an agent. `what` has its name and its unit.
pub(crate) fn no_longer_than(
    most: usize,
    length: usize,
    (what, unit): (&str, &str),
    advice: &str,
) -> Result<(), String> {
    match length > most {
        true => Err(format!(
            "the {what} has {length} {unit}, and at most {most} are allowed. {advice}"
        )),
        false => Ok(()),
    }
}

/// Wakes everybody who waits for a change of the state.
#[derive(Default)]
pub(crate) struct Bell {
    /// How often it has rung.
    count: Mutex<u64>,
    rings: Condvar,
}

impl Bell {
    /// Whoever looks at the state after this misses nothing with [`Self::wait`].
    pub fn count(&self) -> u64 {
        *self.count.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn ring(&self) {
        *self.count.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        self.rings.notify_all();
    }

    /// Returns as soon as it has rung more often than `count` times, at most after `most`.
    pub fn wait(&self, count: u64, most: Duration) {
        let now = self.count.lock().unwrap_or_else(PoisonError::into_inner);
        let is_quiet = |now: &mut u64| *now == count;
        drop(self.rings.wait_timeout_while(now, most, is_quiet));
    }
}

/// A call that has no answer yet.
pub(crate) struct Running<'r> {
    calls: &'r Mutex<BTreeMap<String, usize>>,
    agent: &'r str,
}

impl<'r> Running<'r> {
    pub fn begin<'m, H: Harness<'m>>(
        run: &'r Shared<'m, H>,
        agent: &'r str,
    ) -> Result<Self, String> {
        let most = run.settings.calls_at_once;
        let mut calls = run.calls.lock().unwrap_or_else(PoisonError::into_inner);
        let count = calls.entry(agent.into()).or_default();
        if *count >= most {
            return Err(format!(
                "{count} of your calls have no answer yet, and at most {most} can run at once. \
                 Wait for an answer"
            ));
        }
        *count += 1;
        Ok(Self {
            calls: &run.calls,
            agent,
        })
    }
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        let mut calls = self.calls.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(count) = calls.get_mut(self.agent) {
            *count -= 1;
        }
    }
}

/// By the line of the call: the answer, and why it counts as refused.
pub(crate) type Unanswered = BTreeMap<u64, (String, BTreeSet<Reason>)>;

/// The calls that the program did not answer before it stopped, with an answer that
/// says what happened, and the reason if this was a refused change.
fn unanswered(lines: &[Line]) -> Unanswered {
    let mut calls = BTreeMap::new();
    for line in lines {
        match &line.event {
            Event::Called { call, .. } => {
                let answer = match call.leads() {
                    true => texts::answer("stopped leading"),
                    false => "the tool stopped before it could answer. Nothing was changed",
                };
                let refused = call.is_change().then_some(Reason::Stopped);
                calls.insert(line.number, (answer.into(), refused.into_iter().collect()));
            }
            Event::Changed(change) => {
                let answer = "the tool stopped before it could answer. The change was made";
                // The change of the search belongs to no call.
                if let Some(call) = calls.get_mut(&change.call()) {
                    *call = (answer.into(), BTreeSet::new());
                }
            }
            Event::Answered { call, .. } => {
                calls.remove(call);
            }
            // The next one with the same work goes on with it.
            Event::Optimization(happened) => {
                let (call, answer) = match happened {
                    OptimizationEvent::Submitted { call, number, .. } => {
                        (call, texts::fill("stopped", &[("number", number)]))
                    }
                    OptimizationEvent::NoteWritten { call, .. } => {
                        (call, texts::answer("stopped note").into())
                    }
                    OptimizationEvent::Asked { call, .. } => {
                        (call, texts::answer("stopped question").into())
                    }
                    _ => continue,
                };
                calls.insert(*call, (answer, BTreeSet::new()));
            }
            _ => {}
        }
    }
    calls
}

/// What everybody hears if there are contradictions.
pub fn reason_of(all: &[Contradiction]) -> Option<String> {
    let reasons: Vec<_> = all.iter().map(|why| &*why.reason).collect();
    (!reasons.is_empty()).then(|| reasons.join("\n"))
}

/// All contradictions in a log.
pub fn contradictions_in(lines: &[Line]) -> Vec<Contradiction> {
    let all = lines.iter().filter_map(|line| match &line.event {
        Event::Contradicted(all) => Some(all),
        _ => None,
    });
    all.flatten().cloned().collect()
}

/// The reason, and then what was not possible.
pub fn also(mut reason: String, problems: impl IntoIterator<Item = String>) -> String {
    for problem in problems {
        reason += &format!(". Also, {problem}");
    }
    reason
}

/// The error if rules are not proved again. Contradictions also go into the log, so that
/// nobody can try again, and then into the file with the proofs, if there can be one, also if
/// the log cannot be written. The second text says that.
pub fn not_again(
    model: &TargetModel,
    log: &mut Log,
    proofs: Option<&Path>,
    why: NotAgain,
) -> (String, Option<String>) {
    match why {
        NotAgain::Unproved(reason) => (reason, None),
        NotAgain::Wrong(all) => {
            let written = log.append(Event::Contradicted(all.clone()));
            let problem = written.err().map(|error| {
                format!(
                    "the log does not say this, so nobody would notice it later. Do not continue \
                     it, and do not start from its rules: {error}"
                )
            });
            let reason = reason_of(&all).unwrap_or_default();
            (with_files(model, reason, &all, proofs), problem)
        }
    }
}

/// Writes contradictions into the file with the proofs, so that no compiler uses these
/// rules any more. Returns the reason, and why this was not possible.
pub fn with_files(
    model: &TargetModel,
    reason: String,
    all: &[Contradiction],
    proofs: Option<&Path>,
) -> String {
    let problems = proofs.map(|proofs| store(model, all, proofs));
    also(reason, problems.unwrap_or_default())
}

/// Writes contradictions into a file with proofs. Returns the errors, and the names of the rules
/// that the file does not have, with any names.
pub fn store_in(
    model: &TargetModel,
    all: &[Contradiction],
    proofs: &Path,
) -> (Vec<String>, Vec<String>) {
    let (mut rules, mut errors) = (vec![], vec![]);
    for why in all {
        match RuleSet::parse(model, &why.rule) {
            Ok(set) => rules.extend(set.rules.into_iter().map(|rule| (rule, why.about()))),
            Err(error) => errors.push(error),
        }
    }
    let missing = match store_contradictions(proofs, model, &rules) {
        Ok(missing) => missing,
        Err(error) => {
            errors.push(error);
            vec![]
        }
    };
    (errors, missing)
}

/// What the errors of [`store_in`] mean for the files of a run.
pub fn not_stored(errors: &[String]) -> Option<String> {
    (!errors.is_empty()).then(|| {
        format!(
            "the file with the proofs of this run does not say this, so nobody may use its rules: \
             {}",
            errors.join("; ")
        )
    })
}

/// See [`with_files`]. Returns only why it was not possible.
pub fn store(model: &TargetModel, all: &[Contradiction], proofs: &Path) -> Vec<String> {
    let (errors, missing) = store_in(model, all, proofs);
    let mut problems: Vec<_> = not_stored(&errors).into_iter().collect();
    if !missing.is_empty() {
        problems.push(format!(
            "the file with the proofs of this run does not have this rule, with any names, so it \
             does not say this: `{}`",
            missing.join("`, `")
        ));
    }
    problems
}

/// The folder with the files of a run, inside of the one for all finished runs. For an
/// optimization `RUN/NAME`, it is `RUN.NAME` (Q573): no run has a point in its name.
pub fn files_of(finished: &Path, isa: &str, name: &str) -> PathBuf {
    finished.join(isa).join(name.replace('/', "."))
}

/// The file with the proofs in the folder of a run.
pub fn proofs_in(files: &Path, isa: &str) -> PathBuf {
    files.join(format!("{isa}.proofs"))
}

/// Writes a folder completely or not at all. It may exist already with the same files,
/// if the program was killed right after it had written them, or with those of `earlier`,
/// which this replaces.
///
/// If the program is killed in between, the folder has all old files, all new files, or
/// does not exist. Then the old ones are beside it, and writing again repairs it.
pub fn write_whole(folder: &Path, files: &Files, earlier: &[Files]) -> Result<(), String> {
    let explain = |error| format!("cannot write {}: {error}", folder.display());
    let name = folder.file_name().expect("it is the name of the run");
    let beside = |what: &str| folder.with_file_name(format!(".{}.{what}", name.display()));
    let (new, old) = (beside("new"), beside("old"));
    let remove_old = || match old.exists() {
        true => fs::remove_dir_all(&old).map_err(explain),
        false => Ok(()),
    };
    if folder.exists() {
        // They were replaced, or are from a time when the folder was written again.
        remove_old()?;
        if has_one_of(folder, slice::from_ref(files)).map_err(explain)? {
            return Ok(());
        }
        may_replace(folder, earlier)?;
    }
    emit::write(&new, files).map_err(explain)?;
    if folder.exists() {
        fs::rename(folder, &old).map_err(explain)?;
    }
    fs::rename(&new, folder).map_err(explain)?;
    remove_old()
}

/// Whether the folder has exactly the files of one of these.
fn has_one_of(folder: &Path, all: &[Files]) -> io::Result<bool> {
    let count = fs::read_dir(folder)?.count();
    Ok(all.iter().any(|files| {
        let is_same = |(name, text): (&String, &String)| {
            fs::read_to_string(folder.join(name)).is_ok_and(|old| old == *text)
        };
        count == files.len() && files.iter().all(is_same)
    }))
}

/// An error if [`write_whole`] would refuse to replace what is in this folder.
pub fn may_replace(folder: &Path, earlier: &[Files]) -> Result<(), String> {
    let explain = |error| format!("cannot read {}: {error}", folder.display());
    match !folder.exists() || has_one_of(folder, earlier).map_err(explain)? {
        true => Ok(()),
        false => Err(format!("{} has other files already", folder.display())),
    }
}

/// The file with the log of a run `RUN` or an optimization `RUN/NAME`, for whoever only reads it.
pub fn log_of(folder: &Path, name: &str) -> Result<PathBuf, String> {
    let folder = match name.split_once('/') {
        Some((run, part)) => folder_in(folder, run, part)?,
        None => folder_of(folder, name)?,
    };
    let file = folder.join(crate::log::FILE);
    match file.is_file() {
        true => Ok(file),
        false => Err(format!("there is no log of a run {name}")),
    }
}

/// A run is a folder inside of the folder of all runs, and nothing else.
pub fn folder_of(folder: &Path, name: &str) -> Result<PathBuf, String> {
    let is_plain = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    if name.is_empty() || !name.chars().all(is_plain) {
        return Err(format!(
            "`{name}` cannot be the name of a run: use letters, digits, `-` and `_`"
        ));
    }
    Ok(folder.join(name))
}
