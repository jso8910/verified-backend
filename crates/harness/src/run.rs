//! A run: its folder, its rules, its agents and the answers of the tools.
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError},
    time::{Duration, Instant},
};

use emit::Files;
use model::TargetModel;
use proofs::{Origin, ProofFile, Versions, store_contradictions};
use prover::STACK_POINTER_LIMIT;
use rules::{
    Rule, RuleSet,
    test::{
        About, Failure,
        given::{self, Values},
    },
    work_list::{NoList, Section, State as EntryState, WorkList},
};
use serde::Serialize;
use serde_json::Value;

mod search;
mod search_report;
pub use search::SearchSummary;
use search::{Progress, Usable};

use crate::{
    answers::{Answers, New},
    compiler::{Compiler, Failed, Trials, run_of},
    instructions::Catalog,
    log::{
        CompilerNote, Contradiction, Event, Limit, Line, Log, Notes, Proof, Questions, Reason,
        RunnerEvent, StackPointer, Verdict, milliseconds,
    },
    proved::{
        Marked, NotAgain, NotChanged, NotProved, ProvedRule, Rules, View, contradiction,
        only_selection, preview, prove, set_of,
    },
    review::{differences, endless, missing, no_list, objections, review},
    tools::{
        self, Answer, Attempt, Building, Call, Changed, CheckArguments, Checked, CompileArguments,
        CurrentRule, EntryDetails, FindInstructionsArguments, ForOthers, GivenNumber, Level,
        Overview, ProblemKind, Ran, ReportProblemArguments, Reported, RuleId, RuleResult,
        RuleWarning, RunArguments, SubmitRuleArguments, WorkListArguments,
    },
};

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
    /// How long the text of the rules in one submission can be.
    pub submission_bytes: usize,
    /// How many rules one submission can have. Each can use the whole time of the solver.
    pub submission_rules: usize,
    /// How many instructions one call can run. The answer has a line for each.
    pub run_instructions: usize,
    pub report_characters: usize,
    /// For each agent.
    pub calls_at_once: usize,
}

impl Settings {
    pub fn new(proof_limit: Duration) -> Self {
        Self {
            proof_limit,
            stack_pointer_limit: STACK_POINTER_LIMIT,
            pattern_limit: ::search::PATTERN_LIMIT,
            larger_rules: LargerRules::UpTo(200),
            full_matches: 20,
            call_bytes: 128 << 10,
            shown_characters: 100_000,
            submission_bytes: 64 << 10,
            submission_rules: 50,
            run_instructions: 50,
            report_characters: 10_000,
            calls_at_once: 4,
        }
    }
}

/// Many threads can call the tools of one run at the same time.
pub struct Run<'m> {
    model: &'m TargetModel<'m>,
    name: String,
    /// Where the log is.
    folder: PathBuf,
    settings: Settings,
    catalog: Catalog<'m>,
    /// How many calls of each agent have no answer yet.
    calls: Mutex<BTreeMap<String, usize>>,
    /// What a test does when a call reaches this place, once.
    #[cfg(test)]
    hook: Mutex<Option<(Step, tests::Hook<'m>)>>,
    /// The question and the name of a rule about which a test lets two answers contradict
    /// each other.
    #[cfg(test)]
    contradicts: Mutex<Option<(About, String)>>,
    state: Mutex<State<'m>>,
    /// Only one search at a time.
    searching: Mutex<()>,
    /// See [`Run::with_compiler`].
    trials: Option<Trials<'m>>,
    /// Set as soon as the search is complete. See [`Run::with_searches`].
    searches: OnceLock<Usable>,
}

/// A place in a call, in [`Run::finish`] or in [`Run::search`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Called,
    /// The submission fits the other rules.
    Checked,
    Proved,
    /// The state is locked, and the change comes next.
    Locked,
    /// The run ends, and all of its rules are proved again.
    ProvedAgain,
    /// The rules of the search are proved, and they change the run next.
    SearchProved,
}

/// Everything here follows from the lines of the log.
struct State<'m> {
    log: Log,
    rules: Rules<'m>,
    /// Belongs to these rules.
    list: Arc<WorkList>,
    history: History,
    /// No tool may show this.
    answers: Answers,
    /// The file with the proofs, if this run has written one or was about to.
    proofs: Option<PathBuf>,
}

/// Why a run accepts nothing more.
enum End {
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
struct History {
    /// The last version of the rules for which the log has a warning about register classes.
    warned: Option<u64>,
    /// The entries of each agent.
    agents: BTreeMap<String, BTreeSet<String>>,
    /// By the line of the call.
    submissions: BTreeMap<u64, Submission>,
    /// The lines of all searches.
    searched: BTreeSet<u64>,
    /// The entry that an agent gave up, with the reason, by the line of the call.
    given_up: BTreeMap<u64, (String, String)>,
    end: Option<End>,
    search: Progress,
    /// See [`Event::Writing`]. The last one can be only in the log, if the program was
    /// killed before it had written them.
    written: Vec<Files>,
    /// No tool may show this.
    runner: Vec<RunnerEvent>,
}

struct Submission {
    rules: String,
    replaces: Vec<RuleId>,
    /// The entries that the submitted rules are for. Empty if nobody can read them.
    entries: BTreeSet<String>,
    answer: Option<Result<Value, String>>,
}

impl<'m> Run<'m> {
    /// Starts a run that nobody has started before. The name becomes a folder.
    pub fn start(
        model: &'m TargetModel<'m>,
        folder: &Path,
        name: &str,
        settings: Settings,
    ) -> Result<Self, String> {
        let folder = folder_of(folder, name)?;
        let (mut log, lines) = Log::open(&folder)?;
        if !lines.is_empty() {
            return Err(format!("the run {name} has already started"));
        }
        let started = Event::Started {
            isa: model.machine.name.clone(),
            proof_seconds: settings.proof_limit.as_secs_f64(),
            question_seconds: model.question_limit.as_secs_f64(),
            prover: Some(::search::Versions::current()),
        };
        let number = log.append(started.clone())?;
        let mut answers = Answers::default();
        answers.add(model, number, &started);
        let state = State::new(model, log, Rules::new(model), answers)?;
        Self::with(model, name, folder, settings, state, vec![])
    }

    /// Continues a run from its log, whenever it stopped. All of its rules are proved
    /// again: a run uses no stored proofs.
    ///
    /// `finished` is the folder that [`Self::finish`] and [`Self::write_unfinished`] get. If
    /// two answers about a rule contradict each other, the proofs there say so too (Q317).
    pub fn resume(
        model: &'m TargetModel<'m>,
        folder: &Path,
        name: &str,
        finished: &Path,
        settings: Settings,
    ) -> Result<Self, String> {
        let folder = folder_of(folder, name)?;
        if !folder.exists() {
            return Err(format!("there is no run {name}"));
        }
        let (mut log, lines) = Log::open(&folder)?;
        let isa = &model.machine.name;
        match lines.first().map(|line| &line.event) {
            Some(Event::Started { isa: started, .. }) if started == isa => {}
            Some(Event::Started { isa: other, .. }) => {
                return Err(format!("the run {name} is for {other}, not {isa}"));
            }
            _ => return Err(format!("the run {name} has not started")),
        }
        let mut events = lines.iter().map(|line| &line.event);
        let has_files = events.any(|event| matches!(event, Event::Writing { .. }));
        let proofs = has_files.then(|| proofs_in(&files_of(finished, isa, name), isa));
        let contradictions = lines.iter().filter_map(|line| match &line.event {
            Event::Contradicted(all) => Some(all),
            _ => None,
        });
        let contradictions: Vec<_> = contradictions.flatten().cloned().collect();
        if let Some(reason) = reason_of(&contradictions) {
            // The program can have been killed before it had changed the file.
            return Err(with_files(
                model,
                reason,
                &contradictions,
                proofs.as_deref(),
            ));
        }
        let mut answers = Answers::read(model, &lines);
        let rules = Rules::restore(model, &lines, &answers, &settings);
        let (rules, questions) =
            rules.map_err(|why| not_again(model, &mut log, proofs.as_deref(), why))?;
        let continued = Event::Continued {
            proof_seconds: settings.proof_limit.as_secs_f64(),
            question_seconds: model.question_limit.as_secs_f64(),
            prover: Some(::search::Versions::current()),
            questions,
        };
        let number = log.append(continued.clone())?;
        answers.add(model, number, &continued);
        let unanswered = unanswered(&lines);
        let mut state = State::new(model, log, rules, answers)?;
        state.proofs = proofs;
        let run = Self::with(model, name, folder, settings, state, lines)?;
        for (call, (answer, refused)) in unanswered {
            run.state()?.record(
                model,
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
        Ok(run)
    }

    fn with(
        model: &'m TargetModel<'m>,
        name: &str,
        folder: PathBuf,
        settings: Settings,
        mut state: State<'m>,
        lines: Vec<Line>,
    ) -> Result<Self, String> {
        for Line { number, event, .. } in lines {
            state.history.add(model, &state.list, number, &event);
        }
        let run = Self {
            model,
            name: name.into(),
            folder,
            settings,
            catalog: Catalog::new(model),
            calls: Mutex::default(),
            #[cfg(test)]
            hook: Mutex::default(),
            #[cfg(test)]
            contradicts: Mutex::default(),
            state: Mutex::new(state),
            searching: Mutex::default(),
            trials: None,
            searches: OnceLock::new(),
        };
        run.restore_searches()?;
        Ok(run)
    }

    /// Gives an agent these entries, and takes away the ones that it had.
    pub fn assign(&self, agent: &str, entries: &[String]) -> Result<(), String> {
        let mut state = self.state()?;
        for name in entries {
            state.entry(name)?;
        }
        state.record(
            self.model,
            Event::Assigned {
                agent: agent.into(),
                entries: entries.to_vec(),
            },
        )?;
        Ok(())
    }

    pub fn model(&self) -> &'m TargetModel<'m> {
        self.model
    }

    /// The text of all rules, as a rule file.
    pub fn rules(&self) -> Result<String, String> {
        Ok(self.state()?.rules.text())
    }

    pub fn work_list(&self) -> Result<Arc<WorkList>, String> {
        Ok(Arc::clone(&self.state()?.list))
    }

    /// The entries that agents gave up, with the reason. The rules may cover one now.
    pub fn given_up(&self) -> Result<Vec<(String, String)>, String> {
        let state = self.state()?;
        Ok(state.history.given_up.values().cloned().collect())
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
        match Call::read(tool, arguments) {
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
            match call {
                Call::WorkList(arguments) => self.show(agent, arguments),
                Call::FindInstructions(arguments) => self.find(&arguments),
                Call::Check(arguments) => match arguments {
                    CheckArguments {
                        rules: Some(rules),
                        run: None,
                    } => self.check(&rules, &mut notes),
                    CheckArguments {
                        rules: None,
                        run: Some(arguments),
                    } => self.run_given(&arguments, &mut notes),
                    _ => Err(CheckArguments::NOT_ONE.into()),
                },
                Call::Compile(arguments) => self.compile(number, &arguments),
                Call::SubmitRule(arguments) => {
                    let rules = self.read(&arguments.rules, &mut notes).and_then(|rules| {
                        let none = "there is no rule in the submission";
                        match rules.is_empty() {
                            true => Err((Reason::Format, none.into())),
                            false => Ok(rules),
                        }
                    });
                    let rules = rules.map_err(|(reason, text)| {
                        notes.refused.insert(reason);
                        text
                    })?;
                    self.change(number, agent, &arguments.replaces, rules, &mut notes)
                }
                Call::RemoveRule(arguments) => {
                    self.change(number, agent, &[arguments.rule], vec![], &mut notes)
                }
                Call::ReportProblem(arguments) => self.report(number, agent, &arguments),
            }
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
            Call::SubmitRule(SubmitRuleArguments { rules, replaces }) => {
                let replaced = replaces.iter().map(|id| id.name.len());
                submission(rules.len() + replaced.sum::<usize>())
            }
            Call::ReportProblem(arguments) => {
                let most = self.settings.report_characters;
                let length = arguments.text.chars().count();
                (
                    Limit::ReportCharacters,
                    "report",
                    "characters",
                    length,
                    most,
                    "Say it in fewer words",
                )
            }
            _ => return Ok(()),
        };
        match length > most {
            true => {
                let error = format!(
                    "the {what} has {length} {unit}, and at most {most} are allowed. {advice}"
                );
                Err((limit, error))
            }
            false => Ok(()),
        }
    }

    /// The rules of a submission, each with its text.
    fn read(&self, text: &str, notes: &mut Notes) -> Result<Vec<(String, Rule)>, (Reason, String)> {
        let rules = RuleSet::split(self.model, text).map_err(|why| {
            // Otherwise, nobody knows whether the rules are wrong.
            let NoList::Refused(error) = why else {
                return no_list(self.model, why);
            };
            let hint = match error.contains("has no instruction form") {
                true => ". `find_instructions` shows which names there are",
                false => "",
            };
            (Reason::Format, error + hint)
        })?;
        only_selection(rules.iter().map(|(_, rule)| rule)).map_err(|e| (Reason::Format, e))?;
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

    /// Only does something in tests that want it.
    fn reach(&self, step: Step) {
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
    fn locked(&self) -> Result<MutexGuard<'_, State<'m>>, String> {
        // After a crash in the middle of a change, only the log is right.
        let state = self.state.lock();
        state.map_err(|_| "the tool crashed, so the run must be continued again".into())
    }

    /// The state of a run that nobody has to look at first.
    fn state(&self) -> Result<MutexGuard<'_, State<'m>>, String> {
        let state = self.locked()?;
        match &state.history.end {
            Some(End::Contradicted(reason) | End::WrongProgram(reason)) => Err(reason.clone()),
            _ => Ok(state),
        }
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
        let proved = rules.prove_again(self.settings.proof_limit);
        self.reach(Step::ProvedAgain);
        let mut state = self.state()?;
        let folder = files_of(folder, isa, &self.name);
        let (rules, questions) = proved.map_err(|why| state.not_again(self.model, why))?;
        if state.rules.version() != rules.version() {
            return Err("the rules changed while the run was ending".into());
        }
        let missing = missing(&state.list);
        let proofs = ProofFile {
            versions: versions.clone(),
            entries: rules.entries(|number| state.history.origin(number, &self.name))?,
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
            files.insert("INCOMPLETE.txt".into(), text);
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
        if is_last && !is_finished {
            state.record(self.model, Event::Finished)?;
        }
        Ok(missing)
    }

    fn show(&self, agent: &str, arguments: WorkListArguments) -> Result<Answer, String> {
        let state = self.state()?;
        let entries = state.list.entries.iter();
        if let Some(name) = arguments.entry {
            let entry = state.entry(&name)?;
            let rules = state.rules.views().filter(|view| entry.is_for(view.rule));
            let submissions = state.history.submissions.values();
            let attempts = submissions.filter(|submission| submission.entries.contains(&name));
            let all: Vec<_> = attempts.map(Submission::show).collect();
            let count = all.len();
            let mut attempts = fitting(all.into_iter().rev(), self.settings.shown_characters);
            attempts.reverse();
            return Ok(Answer::Entry(Box::new(EntryDetails {
                entry: entry.clone(),
                all_yours_are_covered: state.covers_all(agent),
                rules: rules.map(current).collect(),
                attempts_left_out: count - attempts.len(),
                attempts,
            })));
        }
        let entries = entries.filter(|entry| arguments.section.is_none_or(|s| s == entry.section));
        let (covered, missing): (Vec<_>, Vec<_>) =
            entries.partition(|entry| entry.state == EntryState::Covered);
        let yours = state.history.agents.get(agent);
        Ok(Answer::WorkList(Overview {
            yours: yours.into_iter().flatten().cloned().collect(),
            all_yours_are_covered: state.covers_all(agent),
            covered: covered.len(),
            all: covered.len() + missing.len(),
            missing: missing.into_iter().cloned().collect(),
            warnings: warnings_of(&state.list, |name| state.rules.number_of(name)),
        }))
    }

    fn find(&self, wanted: &FindInstructionsArguments) -> Result<Answer, String> {
        let list = self.state()?.list.clone();
        let most = self.settings.full_matches;
        let found = self.catalog.find(wanted, &list.instructions, most)?;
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
            Ok(match self.mark(&rules[index], stack_pointer)? {
                Ok(marked) => prove(&marked, self.settings.proof_limit),
                Err(why) => {
                    let proof =
                        Proof::since(start, &rules[index].1, &rules[index].0, String::new());
                    (Err(why), proof)
                }
            })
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

    /// Lets agents use `compile`. Its files are in a folder beside the log.
    pub fn with_compiler(mut self, compiler: Compiler) -> Self {
        let folder = self.folder.join("compiler");
        self.trials = Some(Trials::new(self.model, folder, compiler));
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

    fn compile(&self, call: u64, arguments: &CompileArguments) -> Result<Answer, String> {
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
        let end = &mut self.locked()?.history.end;
        if end.is_none() {
            *end = Some(End::WrongProgram(reason.clone()));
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

    fn note_compiler(&self, call: Option<u64>, notes: Vec<CompilerNote>) -> Result<(), String> {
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

    fn compiler_failed(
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

    /// Asks whether a rule may move the stack pointer.
    fn mark(
        &self,
        rule: &(String, Rule),
        questions: &mut Vec<StackPointer>,
    ) -> Result<Result<Marked<'m>, NotProved>, String> {
        self.mark_with(rule, questions, |text, limit| {
            Marked::new(self.model, text, limit)
        })
    }

    /// The same, with `ask`. Stops the run as [`Self::prove_all`] does, also if the answer
    /// contradicts an earlier one about the same rule.
    fn mark_with(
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
    fn prove_all(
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

    /// Ends the run without its result, because the prover may have a mistake. Returns
    /// what everybody gets as an answer from now on.
    fn stop(&self, why: Vec<Contradiction>) -> String {
        match self.locked() {
            Ok(mut state) => {
                // Two threads can find one at the same time. Only the first counts.
                if let Some(End::Contradicted(first)) = &state.history.end {
                    return first.clone();
                }
                state.not_again(self.model, NotAgain::Wrong(why))
            }
            // The run has to be continued. The rule is not in it, whatever happens then.
            Err(error) => format!("{}. Also, {error}", reason_of(&why).unwrap_or_default()),
        }
    }

    /// The rules that are wrong for random inputs, with a line for the log for each. Stops the
    /// run as [`Self::compare`] does.
    fn test_all(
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
    fn mark_all(
        &self,
        rules: &[(String, Rule)],
        questions: &mut Questions,
    ) -> Result<Result<Vec<Marked<'m>>, Vec<NotProved>>, String> {
        let mut marked = vec![];
        let mut problems = vec![];
        for rule in rules {
            let start = Instant::now();
            match self.mark(rule, &mut questions.stack_pointer)? {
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

    /// Makes a change of the rules, if everything about it is right. Nobody waits for
    /// the proofs of others: they do not depend on the other rules. Everything that does
    /// is checked again if the rules have changed in the meantime.
    fn change(
        &self,
        call: u64,
        agent: &str,
        replaced: &[RuleId],
        added: Vec<(String, Rule)>,
        notes: &mut Notes,
    ) -> Result<Answer, String> {
        let mut answer = self.try_change(call, agent, replaced, added, notes)?;
        // After a change, nothing may fail any more, so the answer has it already.
        if let Answer::Change(changed) = &mut answer
            && !changed.is_done
        {
            changed.all_yours_are_covered = self.locked()?.covers_all(agent);
        }
        Ok(answer)
    }

    fn try_change(
        &self,
        call: u64,
        agent: &str,
        replaced: &[RuleId],
        added: Vec<(String, Rule)>,
        notes: &mut Notes,
    ) -> Result<Answer, String> {
        let refuse = |notes: &mut Notes, reasons: Vec<(Reason, String)>| {
            let (reasons, refused): (Vec<_>, _) = reasons.into_iter().unzip();
            notes.refused.extend(reasons);
            Ok(Answer::Change(Changed {
                refused,
                ..Changed::default()
            }))
        };
        let removed: Vec<_> = replaced.iter().map(|id| id.name.clone()).collect();
        let new: Vec<Rule> = added.iter().map(|(_, rule)| rule.clone()).collect();
        // The answers do not depend on the other rules, so they are asked for only once. The
        // work list and the proved rules must have the same marks.
        let mut marked: Option<Vec<Marked>> = None;
        let mut proved: Option<Vec<ProvedRule>> = None;
        loop {
            let (rules, before, own) = {
                let state = self.locked()?;
                if let Some(why) = state.why_ended() {
                    return refuse(notes, vec![(Reason::Ended, why)]);
                }
                let own = state.history.agents.get(agent).cloned();
                (state.rules.clone(), Arc::clone(&state.list), own)
            };
            let own = own.unwrap_or_default();
            let is_own = |rule: &Rule| {
                let mut entries = before.entries.iter().filter(|entry| entry.is_for(rule));
                entries.any(|entry| own.contains(&entry.name))
            };
            // Known before any work, and in every refusal. What is wrong with `replaced`
            // decides whether the other rules are needed, so nobody can say that then.
            let taken = |rule: &Rule| {
                let mut views = rules.views();
                let old = views.find(|view| view.rule.name == rule.name)?;
                (!removed.contains(&rule.name)).then_some(old)
            };
            let names = new.iter().filter_map(|rule| {
                let old = taken(rule)?;
                let name = &rule.name;
                let text = match is_own(old.rule) {
                    true => format!(
                        "there is already a rule named `{name}`, with the number {}. If yours is \
                         better, name the old one in `replaces`. Otherwise, give yours another \
                         name",
                        old.number
                    ),
                    false => format!(
                        "there is already a rule named `{name}`, for entries of other agents. \
                         Give yours another name"
                    ),
                };
                Some((name, text))
            });
            let mut names: BTreeMap<&String, String> = names.collect();
            let mut named = BTreeSet::new();
            let changed = rules.views().filter(|view| {
                let is_old = |id: &RuleId| id.name == view.rule.name && id.number != view.number;
                replaced.iter().any(is_old)
            });
            let shown = fitting(
                changed.map(|view| view.text),
                self.settings.shown_characters,
            );
            let reasons = replaced.iter().filter_map(|id| {
                let Some(view) = rules.views().find(|view| view.rule.name == id.name) else {
                    let text = format!("there is no rule named `{}`", id.name);
                    return Some((Reason::NoSuchRule, &id.name, text));
                };
                if view.number != id.number {
                    let now = match shown.contains(&view.text) {
                        true => format!(":\n{}", view.text),
                        false => ". Its text would make this answer too long. `work_list` shows \
                                  it for its entry"
                            .into(),
                    };
                    let text = format!(
                        "the rule `{}` has changed. It has the number {} now{now}",
                        id.name, view.number
                    );
                    return Some((Reason::Outdated, &id.name, text));
                }
                let text = || format!("the rule `{}` is for none of your entries", id.name);
                (!is_own(view.rule)).then(|| (Reason::NotYours, &id.name, text()))
            });
            // Each name once. Otherwise, a short call could get a very long answer.
            let reasons = reasons.filter(|(_, name, _)| named.insert(*name));
            let reasons: Vec<_> = reasons.map(|(reason, _, text)| (reason, text)).collect();
            if !reasons.is_empty() {
                let names = names.into_values().map(|text| (Reason::Names, text));
                return refuse(notes, reasons.into_iter().chain(names).collect());
            }
            // The order is in "Costs before the proof" in docs/decisions.md.
            let marked = match &marked {
                Some(marked) => marked.clone(),
                None => {
                    // Before the solver hears about them. They can only refuse a rule: `prove`
                    // tries the same inputs again, so that no rule is proved without them.
                    let problems = self.test_all(&added, &mut notes.questions.proofs);
                    let problems = problems.inspect_err(|_| {
                        notes.refused.insert(Reason::ProofError);
                    })?;
                    if !problems.is_empty() {
                        return Ok(self.not_every_rule(
                            &added,
                            names.into_values().collect(),
                            "random inputs show that not every rule is right",
                            &problems.into_iter().map(Err).collect::<Vec<_>>(),
                            notes,
                        ));
                    }
                    // The work list needs the answers. "No answer in time" is one, too.
                    let results = self.mark_all(&added, &mut notes.questions);
                    let results = results.inspect_err(|_| {
                        notes.refused.insert(Reason::ProofError);
                    })?;
                    match results {
                        Ok(rules) => marked.insert(rules).clone(),
                        Err(problems) => {
                            return Ok(self.not_every_rule(
                                &added,
                                names.into_values().collect(),
                                "the tool cannot say whether every rule may move the stack pointer",
                                &problems.into_iter().map(Err).collect::<Vec<_>>(),
                                notes,
                            ));
                        }
                    }
                }
            };
            // The work list and all reasons against these new rules, as if every name were
            // free. An error is one of the tool, and says nothing about the rules.
            let try_with = |new: Vec<Marked<'m>>| -> Result<_, (Reason, String)> {
                let all = match preview(rules.marked(), &removed, new.clone()) {
                    Ok(all) => all,
                    // Only if a rule is replaced twice.
                    Err(text) => return Ok((None, vec![(Reason::Names, text)])),
                };
                let (after, reason) = review(self.model, &all)?;
                let new = set_of(&new).rules;
                let number_of = |name: &str| rules.number_of(name);
                let mut reasons = endless(self.model, &set_of(&all), &new, number_of)?;
                reasons.extend(objections(&before, (&after, reason)));
                Ok((Some(after), reasons))
            };
            let no_list = |notes: &mut Notes, (reason, error)| {
                notes.refused.insert(reason);
                format!("{error}. Nothing was changed")
            };
            let (after, objections) = match try_with(marked.clone()) {
                Ok((Some(after), objections)) => (after, objections),
                // Nobody knows what the rules would do together.
                Ok((None, reasons)) => {
                    let names = names.into_values().map(|text| (Reason::Names, text));
                    return refuse(notes, names.chain(reasons).collect());
                }
                // Then the names are what is known for sure.
                Err(_) if !names.is_empty() => {
                    let names = names.into_values().map(|text| (Reason::Names, text));
                    return refuse(notes, names.collect());
                }
                Err(error) => return Err(no_list(notes, error)),
            };
            let mut unneeded = vec![];
            let mut for_others = vec![];
            for (index, rule) in new.iter().enumerate().filter(|(_, rule)| !is_own(rule)) {
                let mut without = marked.clone();
                without.remove(index);
                match try_with(without) {
                    // Without it, nothing else is wrong.
                    Ok((_, reasons)) if reasons.iter().all(|one| objections.contains(one)) => {
                        unneeded.push((index, reasons));
                    }
                    Ok(_) => {}
                    // The submission is refused in any case.
                    Err(_) if !names.is_empty() || !objections.is_empty() => {}
                    Err(error) => return Err(no_list(notes, error)),
                }
                let filled = before.entries.iter().zip(&after.entries);
                let filled = filled.filter(|(before, after)| {
                    after.is_for(rule)
                        && before.state != EntryState::Covered
                        && after.state == EntryState::Covered
                });
                for_others.push(ForOthers {
                    rule: rule.name.clone(),
                    filled: filled.map(|(entry, _)| entry.name.clone()).collect(),
                });
            }
            // Which of them can go together, so that nothing is wrong any more. Two rules for
            // one operation can each look unneeded, although the rest needs one of them.
            let is_unneeded = |name: &String| unneeded.iter().any(|(at, _)| new[*at].name == *name);
            // Otherwise, a name or an objection stays, and nobody has to try.
            let can_be_right = names.keys().all(|name| is_unneeded(name))
                && (objections.is_empty()
                    || unneeded.iter().any(|(_, without)| *without != objections));
            let mut left_out = vec![];
            let mut still_wrong = objections.clone();
            if can_be_right {
                for (index, without) in &unneeded {
                    let reasons = match left_out.is_empty() {
                        true => without.clone(),
                        false => {
                            let kept = marked.iter().enumerate();
                            let kept = kept.filter(|(at, _)| at != index && !left_out.contains(at));
                            match try_with(kept.map(|(_, rule)| rule.clone()).collect()) {
                                Ok((_, reasons)) => reasons,
                                // Not certain, so the answer does not say it.
                                Err(_) => continue,
                            }
                        }
                    };
                    if reasons.iter().all(|reason| still_wrong.contains(reason)) {
                        left_out.push(*index);
                        still_wrong = reasons;
                    }
                }
            }
            let is_right_without = can_be_right && still_wrong.is_empty();
            // Says only what is certain (Q272).
            let mut not_yours = vec![];
            for (index, without) in &unneeded {
                if is_right_without && !left_out.contains(index) {
                    continue;
                }
                let name = &new[*index].name;
                let is_taken = names.remove(name).is_some();
                let what = match (is_taken, is_right_without) {
                    // Another name would not help.
                    (true, _) => {
                        notes.refused.insert(Reason::Names);
                        format!("there is already a rule named `{name}`, and yours")
                    }
                    (false, true) => format!("the rule `{name}`"),
                    (false, false) => format!("`{name}`"),
                };
                let without_it = if is_right_without {
                    ", and the rest of the submission does not need it. Leave it out"
                } else if !is_taken && *without == objections {
                    ". The submission is refused for the same reasons without it."
                } else {
                    // Some of the reasons are about this rule or its name.
                    "."
                };
                let text = format!("{what} is for none of your entries{without_it}");
                not_yours.push((Reason::NotYours, text));
            }
            let names = names.into_values().map(|text| (Reason::Names, text));
            let reasons: Vec<_> = names.chain(not_yours).chain(objections).collect();
            if !reasons.is_empty() {
                return refuse(notes, reasons);
            }
            self.reach(Step::Checked);
            // Comparing costs (unit 9 of phase A) belongs here, before the first proof.
            // "Costs before the proof" in docs/decisions.md says what waits.
            let ready = match &proved {
                Some(rules) => rules.clone(),
                None => {
                    let limit = self.settings.proof_limit;
                    let prove = |index: usize| Ok(prove(&marked[index], limit));
                    let results = self.prove_all(&added, &mut notes.questions.proofs, prove);
                    let results = results.inspect_err(|_| {
                        notes.refused.insert(Reason::ProofError);
                    })?;
                    if results.iter().any(Result::is_err) {
                        return Ok(self.not_every_rule(
                            &added,
                            vec![],
                            "not every rule is proved",
                            &results,
                            notes,
                        ));
                    }
                    let rules: Vec<_> = results.into_iter().flatten().collect();
                    proved.insert(rules).clone()
                }
            };
            let entries = differences(&before, &after);
            let old = warnings_of(&before, |name| rules.number_of(name));
            let is_new = |name: &str| new.iter().any(|rule| rule.name == name);
            let mut warnings = warnings_of(&after, |name| match is_new(name) {
                true => Some(call),
                false => rules.number_of(name),
            });
            warnings.retain(|warning| !old.contains(warning));
            // Everything that can crash is before the change.
            let answer = Answer::Change(Changed {
                is_done: true,
                refused: vec![],
                rules: self.results_of(
                    &added,
                    &notes.questions.proofs,
                    &ready.iter().cloned().map(Ok).collect::<Vec<_>>(),
                ),
                number: (!new.is_empty()).then_some(call),
                entries,
                all_yours_are_covered: covers(&after, &own),
                for_others,
                warnings,
            });
            let after = Arc::new(self.with_searches(after));
            self.reach(Step::Proved);
            let mut state = self.locked()?;
            // It can end during the proofs, and then its rules are written already.
            if let Some(why) = state.why_ended() {
                return refuse(notes, vec![(Reason::Ended, why)]);
            }
            self.reach(Step::Locked);
            let State {
                log,
                rules: current,
                ..
            } = &mut *state;
            match current.commit(rules.version(), call, &removed, ready, log) {
                Ok(()) => {
                    state.list = after;
                    return Ok(answer);
                }
                Err(NotChanged::Outdated) => {}
                Err(NotChanged::Refused(reason)) => return Err(reason),
            }
        }
    }

    fn report(
        &self,
        number: u64,
        agent: &str,
        arguments: &ReportProblemArguments,
    ) -> Result<Answer, String> {
        let state = self.state()?;
        if let Some(name) = &arguments.entry {
            state.entry(name)?;
        }
        if arguments.kind.gives_up() {
            let entry = arguments.entry.as_ref();
            let entry = entry.ok_or("giving up needs the name of the entry")?;
            let own = state.history.agents.get(agent);
            if !own.is_some_and(|own| own.contains(entry)) {
                return Err(format!("{entry} is not one of your entries"));
            }
            let is_frame = state.entry(entry)?.section == Section::Frame;
            if arguments.kind == ProblemKind::TooManyValues && !is_frame {
                return Err(format!(
                    "{entry} is not in the section `frame`, and only rules for these entries have \
                     a limit for new values. Use the kind `giving_up` to give it up"
                ));
            }
        }
        Ok(Answer::Report(Reported { number }))
    }

    /// What an agent may know about these proofs, in the same order. All are about some of
    /// `rules`.
    fn results_of(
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

    /// The answer to a submission that changes nothing because of these results. `names` says
    /// which names are taken, besides.
    fn not_every_rule(
        &self,
        added: &[(String, Rule)],
        names: Vec<String>,
        refused: &str,
        results: &[Result<ProvedRule, NotProved>],
        notes: &mut Notes,
    ) -> Answer {
        let problems = results.iter().filter_map(|result| result.as_ref().err());
        notes.refused.extend(problems.map(Reason::from));
        if !names.is_empty() {
            notes.refused.insert(Reason::Names);
        }
        Answer::Change(Changed {
            refused: [vec![refused.into()], names].concat(),
            rules: self.results_of(added, &notes.questions.proofs, results),
            ..Changed::default()
        })
    }
}

const HAS_ENDED: &str = "the run has ended, and its rules do not change any more. Stop here";

/// A call that has no answer yet.
struct Running<'r> {
    calls: &'r Mutex<BTreeMap<String, usize>>,
    agent: &'r str,
}

impl<'r> Running<'r> {
    fn begin(run: &'r Run, agent: &'r str) -> Result<Self, String> {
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

fn current(view: View) -> CurrentRule {
    CurrentRule {
        id: RuleId {
            name: view.rule.name.clone(),
            number: view.number,
        },
        text: view.text.into(),
    }
}

/// What everybody hears if there are contradictions.
fn reason_of(all: &[Contradiction]) -> Option<String> {
    let reasons: Vec<_> = all.iter().map(|why| &*why.reason).collect();
    (!reasons.is_empty()).then(|| reasons.join("\n"))
}

/// The error if rules are not proved again. Contradictions also go into the log, so that
/// nobody can try again, and then into the file with the proofs, if there can be one.
fn not_again(model: &TargetModel, log: &mut Log, proofs: Option<&Path>, why: NotAgain) -> String {
    match why {
        NotAgain::Unproved(reason) => reason,
        NotAgain::Wrong(all) => {
            let mut reason = reason_of(&all).unwrap_or_default();
            if let Err(error) = log.append(Event::Contradicted(all.clone())) {
                reason += &format!(". Also, {error}");
            }
            with_files(model, reason, &all, proofs)
        }
    }
}

/// Writes contradictions into the file with the proofs, so that no compiler uses these
/// rules any more. Returns the reason, and why this was not possible.
fn with_files(
    model: &TargetModel,
    mut reason: String,
    all: &[Contradiction],
    proofs: Option<&Path>,
) -> String {
    let Some(proofs) = proofs else {
        return reason;
    };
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
    if !errors.is_empty() {
        reason += &format!(
            ". Also, the file with the proofs of this run does not say this, so nobody may use \
             its rules: {}",
            errors.join("; ")
        );
    }
    if !missing.is_empty() {
        reason += &format!(
            ". Also, the file with the proofs of this run does not have this rule, under any name, \
             so it does not say this: `{}`",
            missing.join("`, `")
        );
    }
    reason
}

/// The folder with the files of a run, inside of the one for all finished runs.
fn files_of(finished: &Path, isa: &str, run: &str) -> PathBuf {
    finished.join(isa).join(run)
}

/// The file with the proofs in the folder of a run.
fn proofs_in(files: &Path, isa: &str) -> PathBuf {
    files.join(format!("{isa}.proofs"))
}

/// Writes a folder completely or not at all. It may exist already with the same files,
/// if the program was killed right after it had written them, or with those of `earlier`,
/// which this replaces.
///
/// If the program is killed in between, the folder has all old files, all new files, or
/// does not exist. Then the old ones are beside it, and writing again repairs it.
fn write_whole(folder: &Path, files: &Files, earlier: &[Files]) -> Result<(), String> {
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
        let count = fs::read_dir(folder).map_err(explain)?.count();
        let has = |files: &Files| {
            let is_same = |(name, text): (&String, &String)| {
                fs::read_to_string(folder.join(name)).is_ok_and(|old| old == *text)
            };
            count == files.len() && files.iter().all(is_same)
        };
        if has(files) {
            return Ok(());
        }
        if !earlier.iter().any(has) {
            return Err(format!("{} has other files already", folder.display()));
        }
    }
    emit::write(&new, files).map_err(explain)?;
    if folder.exists() {
        fs::rename(folder, &old).map_err(explain)?;
    }
    fs::rename(&new, folder).map_err(explain)?;
    remove_old()
}

/// The file with the log of a run, for whoever only reads it.
pub fn log_of(folder: &Path, name: &str) -> Result<PathBuf, String> {
    let file = folder_of(folder, name)?.join(crate::log::FILE);
    match file.is_file() {
        true => Ok(file),
        false => Err(format!("there is no log of a run {name}")),
    }
}

/// A run is a folder inside of the folder of all runs, and nothing else.
fn folder_of(folder: &Path, name: &str) -> Result<PathBuf, String> {
    let is_plain = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    if name.is_empty() || !name.chars().all(is_plain) {
        return Err(format!(
            "`{name}` cannot be the name of a run: use letters, digits, `-` and `_`"
        ));
    }
    Ok(folder.join(name))
}

/// The warnings of a list, with the numbers of the rules.
fn warnings_of(list: &WorkList, number_of: impl Fn(&str) -> Option<u64>) -> Vec<RuleWarning> {
    let warnings = list.warnings.iter().map(|warning| RuleWarning {
        rule: RuleId {
            name: warning.rule.clone(),
            number: number_of(&warning.rule).expect("the list is about these rules"),
        },
        text: warning.text.clone(),
    });
    warnings.collect()
}

/// Whether rules cover all of these entries, and there is one.
fn covers(list: &WorkList, own: &BTreeSet<String>) -> bool {
    let is_own = |entry: &&rules::work_list::Entry| own.contains(&entry.name);
    let mut entries = list.entries.iter().filter(is_own).peekable();
    entries.peek().is_some() && entries.all(|entry| entry.state == EntryState::Covered)
}

impl<'m> State<'m> {
    /// Without the history, and without files.
    fn new(
        model: &'m TargetModel<'m>,
        log: Log,
        rules: Rules<'m>,
        answers: Answers,
    ) -> Result<Self, String> {
        let (list, _) = review(model, &rules.marked()).map_err(|(_, error)| error)?;
        // Another version of the tool can say something else than before, and so can a rule
        // without an answer about the stack pointer that had one before.
        if let Some(reason) = &list.refused {
            return Err(format!(
                "`vb generate` refuses the rules of this run: {reason}"
            ));
        }
        Ok(Self {
            log,
            rules,
            list: Arc::new(list),
            history: History::default(),
            answers,
            proofs: None,
        })
    }

    fn covers_all(&self, agent: &str) -> bool {
        let own = self.history.agents.get(agent);
        own.is_some_and(|own| covers(&self.list, own))
    }

    /// Writes a line, and remembers what follows from it.
    fn record(&mut self, model: &TargetModel, event: Event) -> Result<u64, String> {
        let number = self.log.append(event.clone())?;
        self.history.add(model, &self.list, number, &event);
        self.answers.add(model, number, &event);
        Ok(number)
    }

    /// The error if rules are not proved again. After a contradiction, the run has ended.
    fn not_again(&mut self, model: &TargetModel, why: NotAgain) -> String {
        if let NotAgain::Wrong(all) = &why {
            self.history.end = reason_of(all).map(End::Contradicted);
        }
        not_again(model, &mut self.log, self.proofs.as_deref(), why)
    }

    /// Why the rules cannot change any more, if they cannot.
    fn why_ended(&self) -> Option<String> {
        self.history.end.as_ref().map(|end| match end {
            End::Ending | End::Finished => HAS_ENDED.into(),
            End::Contradicted(reason) | End::WrongProgram(reason) => reason.clone(),
        })
    }

    fn entry(&self, name: &str) -> Result<&rules::work_list::Entry, String> {
        let mut entries = self.list.entries.iter();
        let entry = entries.find(|entry| entry.name == name);
        entry.ok_or_else(|| {
            let quoted = format!("`{name}`");
            let hint = match self.list.entries.iter().any(|entry| entry.name == quoted) {
                true => format!("Its name is {quoted}, with the backticks"),
                false => "Copy the name from the list, with the backticks that are in it".into(),
            };
            format!("the work list has no entry named {name}. {hint}")
        })
    }
}

impl History {
    /// Who added a rule to the run with this name. The number of the rule is the line of the
    /// call, or of the search.
    fn origin(&self, number: u64, run: &str) -> Result<Origin, String> {
        if self.submissions.contains_key(&number) {
            return Ok(Origin::Llm(run.into()));
        }
        match self.searched.contains(&number) {
            true => Ok(Origin::Search(run.into())),
            false => Err(format!(
                "line {} of the log neither submits rules nor has a search",
                number + 1
            )),
        }
    }

    /// Remembers what follows from a line of the log. The breakdown of a run also follows
    /// submissions and entries that were given up, in `Reading::add` of the runner. Both must
    /// understand them in the same way.
    fn add(&mut self, model: &TargetModel, list: &WorkList, number: u64, event: &Event) {
        self.search.add(number, event);
        match event {
            Event::Assigned { agent, entries } => {
                let entries = entries.iter().cloned().collect();
                self.agents.insert(agent.clone(), entries);
            }
            Event::Called { call, .. } => match call {
                Call::SubmitRule(arguments) => {
                    // The answer says what is wrong with rules that nobody can read.
                    let rules = RuleSet::split(model, &arguments.rules).unwrap_or_default();
                    let entries = list.entries.iter();
                    let entries =
                        entries.filter(|entry| rules.iter().any(|(_, rule)| entry.is_for(rule)));
                    let submission = Submission {
                        rules: arguments.rules.clone(),
                        replaces: arguments.replaces.clone(),
                        entries: entries.map(|entry| entry.name.clone()).collect(),
                        answer: None,
                    };
                    self.submissions.insert(number, submission);
                }
                Call::ReportProblem(arguments) if arguments.kind.gives_up() => {
                    let entry = arguments.entry.clone().unwrap_or_default();
                    let why = match arguments.kind {
                        // The report of the run must say that it is because of this limit.
                        ProblemKind::TooManyValues => {
                            format!("too many new values at once: {}", arguments.text)
                        }
                        _ => arguments.text.clone(),
                    };
                    self.given_up.insert(number, (entry, why));
                }
                _ => {}
            },
            Event::Searched(_) => _ = self.searched.insert(number),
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
            // What only the log says about proofs is not remembered, so that no tool can
            // show it by accident.
            Event::Answered { call, answer, .. } => {
                if let Some(submission) = self.submissions.get_mut(call) {
                    submission.answer = Some(answer.clone());
                }
                if answer.is_err() {
                    self.given_up.remove(call);
                }
            }
            _ => {}
        }
    }
}

/// The first of these that have at most this many characters together, as JSON. One that
/// is too long alone is left out, so that it does not hide the others.
fn fitting<T: Serialize>(all: impl Iterator<Item = T>, most: usize) -> Vec<T> {
    let mut left = most;
    let all = all.map(|one| {
        let text = serde_json::to_string(&one).expect("the log could write it");
        (one, text.chars().count())
    });
    let possible = all.filter(|(_, length)| *length <= most);
    let fits = possible.take_while(|(_, length)| {
        let rest = left.checked_sub(*length);
        left = rest.unwrap_or(0);
        rest.is_some()
    });
    fits.map(|(one, _)| one).collect()
}

impl Submission {
    fn show(&self) -> Attempt {
        let (answer, error) = match self.answer.clone() {
            Some(Ok(answer)) => (Some(answer), None),
            Some(Err(error)) => (None, Some(error)),
            None => (None, None),
        };
        Attempt {
            rules: self.rules.clone(),
            replaces: self.replaces.clone(),
            answer,
            error,
        }
    }
}

/// The calls that the program did not answer before it stopped, with an answer that
/// says what happened, and the reason if this was a refused change.
fn unanswered(lines: &[Line]) -> BTreeMap<u64, (String, BTreeSet<Reason>)> {
    let mut calls = BTreeMap::new();
    for line in lines {
        match &line.event {
            Event::Called { call, .. } => {
                let answer = "the tool stopped before it could answer. Nothing was changed";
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
            _ => {}
        }
    }
    calls
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use toy_isas::rejected::with_unknown_guards;

    use super::*;
    use crate::{
        common::{LIMIT, folder, model, versions},
        times::time_in,
    };

    const RUN: &str = "run";

    pub type Hook<'m> = Box<dyn FnOnce(&Run<'m>) + Send + 'm>;

    /// Does something as soon as a call, or the end of the run, reaches this place.
    pub fn at<'m>(run: &Run<'m>, step: Step, act: impl FnOnce(&Run<'m>) + Send + 'm) {
        *run.hook.lock().unwrap() = Some((step, Box::new(act)));
    }

    fn crash_at(run: &Run, step: Step) {
        at(run, step, move |_| panic!("a crash for a test: {step:?}"));
    }

    pub fn submit(run: &Run, name: &str, form: &str) -> Result<Answer, String> {
        let rule = format!("select {name}\n  ({name} $a $b)\n  {form} rd=$dst ra=$a rb=$b");
        run.call_json("a", "submit_rule", &json!({ "rules": rule }))
    }

    pub fn names(run: &Run) -> Vec<String> {
        let state = run.state().unwrap();
        state
            .rules
            .views()
            .map(|view| view.rule.name.clone())
            .collect()
    }

    /// The calls in the log, and the answers of those that have one.
    fn answers(folder: &Path) -> Vec<Option<Result<Value, String>>> {
        let (_, lines) = Log::open(&folder.join(RUN)).unwrap();
        let mut answers = BTreeMap::new();
        for line in lines {
            match line.event {
                Event::Called { .. } => _ = answers.insert(line.number, None),
                Event::Answered { call, answer, .. } => {
                    assert!(matches!(answers.insert(call, Some(answer)), Some(None)));
                }
                _ => {}
            }
        }
        answers.into_values().collect()
    }

    /// Why the calls in the log were refused, in the order of the answers.
    fn reasons(folder: &Path) -> Vec<Vec<Reason>> {
        let (_, lines) = Log::open(&folder.join(RUN)).unwrap();
        let reasons = lines.into_iter().filter_map(|line| match line.event {
            Event::Answered { refused, .. } => Some(refused.into_iter().collect()),
            _ => None,
        });
        reasons.collect()
    }

    #[test]
    fn a_crash_adds_no_rule() {
        let model = model("toymin");
        for step in [Step::Called, Step::Checked, Step::Proved, Step::Locked] {
            let folder = folder(&format!("crash-{step:?}"));
            let settings = Settings::new(LIMIT);
            let run = Run::start(model, &folder, RUN, settings.clone()).unwrap();
            run.assign("a", &["`add`", "`sub`", "`xor`"].map(String::from))
                .unwrap();
            submit(&run, "add", "ADD").unwrap();

            crash_at(&run, step);
            let error = submit(&run, "sub", "SUB").unwrap_err();
            let is_locked = step == Step::Locked;
            let expected = match is_locked {
                true => "the run must be continued again",
                false => "the tool crashed. Nothing was changed",
            };
            assert!(error.contains(expected), "{step:?}: {error}");
            let next = submit(&run, "xor", "XOR");
            match is_locked {
                true => assert_eq!(next.unwrap_err(), error),
                false => {
                    assert!(matches!(next, Ok(Answer::Change(changed)) if changed.is_done));
                    assert_eq!(names(&run), ["add", "xor"]);
                }
            }
            drop(run);
            let before = answers(&folder);
            match is_locked {
                true => assert!(matches!(&before[..], [Some(Ok(_)), None]), "{before:?}"),
                false => assert_eq!(before[1], Some(Err(error))),
            }

            // Not after the run continues, either.
            let run = Run::resume(model, &folder, RUN, &folder.join("rules"), settings).unwrap();
            let expected = if is_locked {
                &["add"][..]
            } else {
                &["add", "xor"]
            };
            assert_eq!(names(&run), expected);
            submit(&run, "sub", "SUB").unwrap();
            assert_eq!(names(&run).len(), expected.len() + 1);
            drop(run);
            let after = answers(&folder);
            assert!(matches!(&after[1], Some(Err(error)) if error.contains("Nothing was changed")));
            assert!(after.iter().all(Option::is_some));
            let expected = match is_locked {
                true => [vec![], vec![Reason::Stopped], vec![]].to_vec(),
                false => [vec![], vec![Reason::ToolFailed], vec![], vec![]].to_vec(),
            };
            assert_eq!(reasons(&folder), expected);
        }
    }

    /// Its rules are in the folder of finished runs then, and do not change any more.
    #[test]
    fn a_run_that_ends_during_a_proof_gets_no_rule() {
        let model = model("toymin");
        for step in [Step::Called, Step::Checked, Step::Proved] {
            let folder = folder(&format!("ends-{step:?}"));
            let rules = folder.join("rules");
            let run = Run::start(model, &folder, RUN, Settings::new(LIMIT)).unwrap();
            run.assign("a", &["`add`", "`sub`"].map(String::from))
                .unwrap();
            submit(&run, "add", "ADD").unwrap();
            let end_in = rules.clone();
            at(&run, step, move |run| {
                _ = run.finish(&end_in, &versions(run.model())).unwrap()
            });
            let Ok(Answer::Change(late)) = submit(&run, "sub", "SUB") else {
                panic!("a refusal is no error");
            };
            assert!(!late.is_done && late.number.is_none(), "{step:?}: {late:?}");
            assert_eq!(late.refused, [HAS_ENDED]);
            assert_eq!(names(&run), ["add"]);
            let text = run.rules().unwrap();
            drop(run);

            assert_eq!(reasons(&folder), [vec![], vec![Reason::Ended]]);
            let run = Run::resume(
                model,
                &folder,
                RUN,
                &folder.join("rules"),
                Settings::new(LIMIT),
            )
            .unwrap();
            assert_eq!(names(&run), ["add"]);
            run.finish(&rules, &versions(run.model())).unwrap();
            let file = rules.join("toymin").join(RUN).join("toymin.rules");
            assert_eq!(fs::read_to_string(file).unwrap(), text);
        }
    }

    /// Then nobody can trust the prover, so nothing is added any more, not even what was
    /// proved at the same time.
    #[test]
    fn a_contradiction_stops_the_run() {
        let model = model("toymin");
        let questions = [About::Rule, About::StackPointer];
        let cases = ["submit_rule", "check"].map(|tool| questions.map(|about| (tool, about)));
        for (tool, about) in cases.into_iter().flatten() {
            let folder = folder(&format!("contradiction-{tool}-{about:?}"));
            let rules = folder.join("rules");
            let settings = Settings::new(LIMIT);
            let run = Run::start(model, &folder, RUN, settings.clone()).unwrap();
            run.assign("a", &["`add`", "`sub`", "`or`"].map(String::from))
                .unwrap();
            submit(&run, "add", "ADD").unwrap();
            *run.contradicts.lock().unwrap() = Some((about, "or".into()));
            let own = "select or\n  (or $a $b)\n  OR rd=$dst ra=$a rb=$b";
            let sub = "select sub\n  (sub $a $b)\n  SUB rd=$dst ra=$a rb=$b";
            let both = json!({ "rules": format!("{sub}\n{own}") });
            // It happens while another call is ready to change the rules.
            let (sender, stopped) = std::sync::mpsc::channel();
            at(&run, Step::Proved, move |run| {
                sender.send(run.call_json("a", tool, &both)).unwrap();
            });
            let Ok(Answer::Change(late)) = submit(&run, "sub", "SUB") else {
                panic!("a refusal is no error");
            };
            let error = stopped.recv().unwrap().unwrap_err();
            for part in [
                "SERIOUS MISTAKE",
                "`or`",
                "both answers",
                "tell the designer",
            ] {
                assert!(error.contains(part), "{error}");
            }
            assert_eq!(time_in(&error), None, "{error}");
            assert_eq!((late.is_done, late.refused), (false, vec![error.clone()]));
            // Nobody gets anything else from this run.
            assert_eq!(submit(&run, "sub", "SUB").unwrap_err(), error);
            assert_eq!(
                run.finish(&rules, &versions(run.model())).unwrap_err(),
                error
            );
            assert_eq!(run.rules().unwrap_err(), error);
            assert_eq!(run.record_runner(RunnerEvent::Unpaused).unwrap_err(), error);
            assert!(!rules.exists());
            drop(run);

            let refused: &[_] = match tool {
                "check" => &[],
                _ => &[Reason::ProofError],
            };
            assert_eq!(
                reasons(&folder),
                [vec![], refused.to_vec(), vec![Reason::Ended]]
            );
            let lines = Log::open(&folder.join(RUN)).unwrap().1;
            let changes = lines
                .iter()
                .filter(|l| matches!(l.event, Event::Changed(_)));
            assert_eq!(changes.count(), 1);
            let why: Vec<_> = lines
                .iter()
                .filter_map(|line| match &line.event {
                    Event::Contradicted(all) => Some(all),
                    _ => None,
                })
                .flatten()
                .map(|why| (&*why.reason, &*why.rule))
                .collect();
            assert_eq!(why, [(&*error, own)]);
            for _ in 0..2 {
                let again =
                    Run::resume(model, &folder, RUN, &folder.join("rules"), settings.clone());
                assert_eq!(again.err(), Some(error.clone()));
            }
        }
    }

    /// Q317. The run has written its files, and goes on. An agent then checks a rule again
    /// that is in them.
    #[test]
    fn a_contradiction_also_changes_the_files_of_the_run() {
        let model = model("toymin");
        for (about, answer) in [
            (About::Rule, "wrong contradicted"),
            (About::StackPointer, "proved bits not-sp contradicted"),
        ] {
            let folder = folder(&format!("contradiction-files-{about:?}"));
            let finished = folder.join("rules");
            let run = Run::start(model, &folder, RUN, Settings::new(LIMIT)).unwrap();
            run.assign("a", &["`add`", "`or`"].map(String::from))
                .unwrap();
            submit(&run, "add", "ADD").unwrap();
            submit(&run, "or", "OR").unwrap();
            run.write_unfinished(&finished, &versions(model)).unwrap();
            let file = proofs_in(&files_of(&finished, "toymin", RUN), "toymin");
            let before = fs::read_to_string(&file).unwrap();
            *run.contradicts.lock().unwrap() = Some((about, "or".into()));
            let rule = "select or\n  (or $a $b)\n  OR rd=$dst ra=$a rb=$b";
            let error = run.call_json("a", "check", &json!({ "rules": rule }));
            assert!(error.unwrap_err().contains("SERIOUS MISTAKE"));
            let lines = before.lines().map(|line| {
                let words: Vec<_> = line.split(' ').collect();
                match words[0] {
                    "or" => format!("or {} {answer} {}\n", words[1], words[words.len() - 1]),
                    _ => format!("{line}\n"),
                }
            });
            let expected: String = lines.collect();
            assert_ne!(expected, before);
            assert_eq!(fs::read_to_string(&file).unwrap(), expected);
        }
    }

    /// What is written must be the rules that the run has at the end.
    #[test]
    fn a_change_while_the_run_ends_is_not_lost() {
        let folder = folder("changes-while-ending");
        let rules = folder.join("rules");
        let run = Run::start(model("toymin"), &folder, RUN, Settings::new(LIMIT)).unwrap();
        run.assign("a", &["`add`", "`sub`"].map(String::from))
            .unwrap();
        submit(&run, "add", "ADD").unwrap();
        at(&run, Step::ProvedAgain, |run| {
            let late = submit(run, "sub", "SUB");
            assert!(matches!(late, Ok(Answer::Change(changed)) if changed.is_done));
        });
        let error = run.finish(&rules, &versions(run.model())).unwrap_err();
        assert!(error.contains("the rules changed"), "{error}");
        assert!(!rules.exists());
        run.finish(&rules, &versions(run.model())).unwrap();
        let file = rules.join("toymin").join(RUN).join("toymin.rules");
        let written = fs::read_to_string(file).unwrap();
        assert_eq!(written, run.rules().unwrap());
        assert!(written.contains("select sub"), "{written}");
    }

    /// Neither the check of a rule nor the work list may then say that a rule is wrong, or
    /// accept it.
    #[test]
    fn a_question_about_the_target_without_an_answer_is_no_refusal() {
        let model = model("toymin");
        let folder = folder("unknown-target");
        let mut run = Run::start(model, &folder, RUN, Settings::new(LIMIT)).unwrap();
        run.assign("a", &["`add`", "`sub`", "`xor`"].map(String::from))
            .unwrap();
        submit(&run, "sub", "SUB").unwrap();
        assert_eq!(names(&run), ["sub"]);
        let before = run.work_list().unwrap();

        let target = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
        let (machine, abi) = Box::leak(Box::new(target));
        let mut unknown = TargetModel::derive(machine, abi).unwrap();
        let mut forms = unknown.syntax.forms.iter_mut();
        let form = forms.find(|form| form.form.name == "LW").unwrap();
        form.instruction = Box::leak(Box::new(with_unknown_guards(form.instruction)));
        run.model = Box::leak(Box::new(unknown));

        let load = "select load\n  (load32 $a)\n  LW rd=$dst ra=$a imm=0";
        let load = run.call_json("a", "submit_rule", &json!({ "rules": load }));
        // This one does not use the instruction, but the work list has it.
        let add = submit(&run, "add", "ADD");
        for (answer, start) in [(load, "line 1: load: "), (add, "LW: ")] {
            let error = answer.unwrap_err();
            let expected =
                format!("the tool failed, which is not your mistake: {start}no derived value");
            assert!(error.starts_with(&expected), "{error}");
        }
        assert_eq!(names(&run), ["sub"]);
        let after = run.work_list().unwrap();
        let states = |list: &WorkList| Vec::from_iter(list.entries.iter().map(|entry| entry.state));
        assert_eq!(states(&before), states(&after));
        drop(run);
        let failed = vec![Reason::ToolFailed];
        assert_eq!(reasons(&folder), [vec![], failed.clone(), failed]);
    }

    /// The proof helper does not exist yet, so nothing else makes such a proof.
    #[test]
    fn says_only_that_there_are_hidden_steps() {
        let proof = |hidden_steps: &[&str]| Proof {
            hidden_steps: hidden_steps.iter().map(|step| (*step).into()).collect(),
            ..Proof::default()
        };
        // The helper can also try steps that do not help.
        let proofs = [proof(&["SECRET"]), proof(&[]), proof(&["SECRET"])];
        let late = NotProved::Unknown("late".into());
        let folder = folder("hidden-steps");
        let run = Run::start(model("toymin"), &folder, RUN, Settings::new(LIMIT)).unwrap();
        let add = "select add\n  (add $a $b)\n  ADD rd=$dst ra=$a rb=$b";
        let add = Marked::new(model("toymin"), add, LIMIT).ok().unwrap();
        let proved = || prove(&add, LIMIT).0;
        let results = run.results_of(&[], &proofs, &[proved(), proved(), Err(late)]);
        let note = "proved, with additional steps that you cannot see";
        let notes: Vec<_> = results.iter().map(|result| result.note).collect();
        assert_eq!(notes, [Some(note), None, None]);
        assert!(!format!("{results:?}").contains("SECRET"));
    }

    #[test]
    fn an_agent_has_few_calls_at_once() {
        let folder = folder("calls-at-once");
        let run = Run::start(model("toymin"), &folder, RUN, Settings::new(LIMIT)).unwrap();
        let call = |agent| run.call_json(agent, "work_list", &json!({}));
        let mut running: Vec<_> = (0..4).map(|_| Running::begin(&run, "a").unwrap()).collect();
        let error = call("a").unwrap_err();
        assert!(error.contains("at most 4 can run at once"), "{error}");
        let text = fs::read_to_string(folder.join(RUN).join("log.jsonl")).unwrap();
        let limit = r#""refused":[],"limit":"calls_at_once"}"#;
        assert!(text.lines().last().unwrap().contains(limit), "{text}");
        call("b").unwrap();
        running.pop();
        // Each call ends before its answer comes, also one that fails.
        for _ in 0..5 {
            call("a").unwrap();
            let unknown = json!({ "entry": "unknown" });
            run.call_json("a", "work_list", &unknown).unwrap_err();
        }
    }

    /// Also for a tool that changes nothing.
    #[test]
    fn every_crash_has_an_answer() {
        let model = model("toymin");
        let folder = folder("crash-list");
        let run = Run::start(model, &folder, RUN, Settings::new(LIMIT)).unwrap();
        crash_at(&run, Step::Called);
        let error = run.call_json("a", "work_list", &json!({})).unwrap_err();
        assert!(error.contains("the tool crashed"), "{error}");
        drop(run);
        assert_eq!(answers(&folder), [Some(Err(error))]);
        assert_eq!(reasons(&folder), [vec![]]);
    }
}
