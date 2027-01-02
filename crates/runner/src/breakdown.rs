//! The breakdown of a run for `docs/runs/`, from its log alone. "What to evaluate" in
//! docs/next-steps.md says what belongs in it.
//!
//! Only the work list itself is not from the log: which entries an ISA has, of which kind
//! they are, and which of them a rule is for. That comes from this version of the tool, and
//! the breakdown says so. If the log does not have a number, the breakdown says that, too.
use std::{
    collections::{BTreeMap, BTreeSet},
    mem,
    rc::Rc,
};

use harness::{
    Group, Logged, ReadLog,
    log::{
        BetterRules, CompilerNote, Event, Line, MovesSp, OptimizationEvent, Questions, Reason,
        RunnerEvent, SearchChecked, Searched, word,
    },
    origin_mismatches, rules_after,
    tools::{self, Call, ProblemKind, ReportProblemArguments},
    work_list,
};
use model::TargetModel;
use rules::{Action, Rule, RuleSet, refuse_combines, work_list::Entry};
use serde_json::Value;

use crate::progress::Progress;

mod text;

/// What the breakdown cannot take from the log.
pub struct Options<'a> {
    /// The name of the run.
    pub name: &'a str,
    /// A rule file, to compare the lengths of the sequences.
    pub hand_written: Option<&'a str>,
    /// Whether a text from the log may be in the breakdown. Agents write what they like, so
    /// it could be about something that nobody may see before the last run.
    pub may_show: &'a dyn Fn(&str) -> bool,
    /// What [`origins`] said about the files of the run.
    pub origins: &'a Origins,
}

/// Whether the files of a run say the same as its log about where its rules come from.
#[derive(Debug, PartialEq, Eq)]
pub enum Origins {
    Same,
    /// The differences. The result of the run does not count (Q220).
    Mismatch(Vec<String>),
    /// The run wrote files, or has finished, but one of them is not there. That is an error.
    NoFiles,
    /// The run has not finished and has written no files, so there is nothing to compare.
    NothingWritten,
    /// The run has not finished, and its log has no line about writing files, but there are
    /// some. So the log is incomplete, or they are from somewhere else. That is an error.
    UnknownFiles,
}

impl Origins {
    /// Why the origins were not checked, if they were not. The result of the run does not count
    /// as final until they are (Q567).
    pub fn not_checked(&self) -> Option<&'static str> {
        match self {
            Self::Same | Self::Mismatch(_) => None,
            Self::NoFiles => {
                Some("the rule file of the run or its file with the proofs is not there")
            }
            Self::UnknownFiles => {
                Some("there are files of the run, but its log does not say that it wrote them")
            }
            Self::NothingWritten => Some("the run has not finished and has written no files yet"),
        }
    }
}

/// Compares the origins in the files of a run with its log, up to the line where the run wrote
/// them last. Other answers and versions are no difference, because somebody can have used
/// `vb prove` later (Q567). `None` means that the rule file or the file with the proofs is not
/// there. The name of an optimization is `RUN/NAME`, and `read` gives the other logs that its
/// start names.
pub fn origins(
    model: &TargetModel,
    name: &str,
    lines: &[Line],
    rules: Option<&str>,
    proofs: Option<&str>,
    read: &ReadLog,
) -> Result<Origins, String> {
    // A run that is stopped writes its files too. What it changed later is not in them.
    let is_writing = |line: &Line| matches!(line.event, Event::Writing { .. });
    // A later part changes the rules of a run that has ended, and ends it again.
    let last = |is_it: fn(&Event) -> bool| lines.iter().rposition(|line| is_it(&line.event));
    let ended = last(|event| matches!(event, Event::Finished));
    let is_finished = ended.is_some() && ended > last(|event| matches!(event, Event::Changed(_)));
    let end = match lines.iter().rposition(is_writing) {
        _ if is_finished => lines.len(),
        Some(written) => written + 1,
        None if rules.or(proofs).is_some() => return Ok(Origins::UnknownFiles),
        None => return Ok(Origins::NothingWritten),
    };
    let (Some(rules), Some(proofs)) = (rules, proofs) else {
        return Ok(Origins::NoFiles);
    };
    let found = origin_mismatches(model, name, &lines[..end], rules, proofs, read)?;
    Ok(match found.is_empty() {
        true => Origins::Same,
        false => Origins::Mismatch(found),
    })
}

/// The ISA of a run, from the first line of its log.
pub fn isa(lines: &[Line]) -> Result<&str, String> {
    match lines.first().map(|line| &line.event) {
        Some(Event::Started { isa, .. }) => Ok(isa),
        Some(Event::Optimizes(start)) => Ok(&start.isa),
        _ => Err("the log does not begin with the start of a run".into()),
    }
}

/// Whether two answers about a rule contradicted each other in this run. Then its result does
/// not count.
pub fn is_contradicted(lines: &[Line]) -> bool {
    let mut events = lines.iter().map(|line| &line.event);
    events.any(|event| matches!(event, Event::Contradicted(_)))
}

/// The breakdown as Markdown. `is_cut` says that the last line was not complete.
pub fn breakdown(
    model: &TargetModel,
    lines: &[Line],
    is_cut: bool,
    options: &Options,
) -> Result<String, String> {
    let isa = isa(lines)?;
    if *isa != model.machine.name {
        return Err(format!("the run is for {isa}"));
    }
    let list = work_list(model, &RuleSet::parse(model, "")?, &[])?;
    let mut run = Reading::new(&list.entries);
    for line in lines {
        run.add(model, line)
            .map_err(|error| format!("line {}: {error}", line.number + 1))?;
    }
    run.end(model);
    let mut rules = vec![];
    for rule in rules_after(model, lines)? {
        let Logged {
            name, text, call, ..
        } = rule;
        let read = read(model, &text).map_err(|error| format!("the rule {name}: {error}"))?;
        if run.search.is_from(call) {
            run.search.left += read.len();
        } else if let Some(better) = run.better.get_mut(&call) {
            better.left += read.len();
        }
        rules.extend(read);
    }
    let hand_written = options.hand_written.map(|text| {
        let rules = read(model, text)?;
        refuse_combines(&rules)?;
        Ok::<_, String>(rules)
    });
    let hand_written = hand_written
        .transpose()
        .map_err(|error| format!("the hand-written rules: {error}"))?;
    Ok(text::Text::new(
        &run,
        lines,
        is_cut,
        options,
        &rules,
        hand_written.as_deref(),
    )
    .write())
}

fn read(model: &TargetModel, text: &str) -> Result<Vec<Rule>, String> {
    let rules = RuleSet::split(model, text).map_err(String::from)?;
    Ok(rules.into_iter().map(|(_, rule)| rule).collect())
}

/// What the lines of a log say together.
struct Reading<'a> {
    entries: &'a [Entry],
    /// By the name of the entry, what the last answer about it says, in its words. `None` if
    /// a change has no answer that says what it did.
    states: BTreeMap<&'a str, Option<String>>,
    progress: Progress,
    /// By the line of the call.
    calls: BTreeMap<u64, Called<'a>>,
    /// Those that never became one of a tool.
    not_read: Vec<Refusal<'a>>,
    search: Search<'a>,
    /// The lines in which the tool tried the rules of the start without some of them.
    tried_without: BTreeSet<u64>,
    /// Later parts of the run that took better rules, and how many of these it has at the end.
    /// One is without a change if the program was killed before that line. Repeating the command then
    /// adds another one.
    better: BTreeMap<u64, Better<'a>>,
    reports: Vec<Report<'a>>,
    /// Of `compile`, with their lines.
    compiler_failures: Vec<(u64, &'a str)>,
    /// The programs with a wrong result in the measurements of an optimization.
    wrong_measured: Vec<(u64, String)>,
    /// The programs that `compile` stopped, with their options and the first line of each.
    stopped_programs: BTreeMap<&'a str, u64>,
    unknown_proofs: Vec<UnknownProof<'a>>,
    /// The rules of the run that needed steps of the proof helper, in the proof that let them
    /// in or in a repeated one. The steps stay in the log.
    helped: BTreeSet<&'a str>,
    /// Questions about the stack pointer without an answer in time.
    late_questions: usize,
    proofs: usize,
    /// Each part without a stop: the times of its first and of its last line.
    parts: Vec<(u64, u64)>,
    /// How long all agents waited for a rate limit, and when the current wait began.
    paused: u64,
    pause: Option<u64>,
    /// The program stopped during a wait, which goes on when it continues.
    is_wait_cut: bool,
    end: End<'a>,
}

/// Rules with their entries.
type WithEntries<'a> = Vec<(Rule, BTreeSet<&'a str>)>;

/// The search without an LLM. Its rules are never counted as rules of an agent.
#[derive(Default)]
struct Search<'a> {
    /// Each with its line. The last one counts, because a run that was stopped can search
    /// again.
    searched: Vec<(u64, &'a Searched)>,
    checked: Vec<(u64, &'a SearchChecked)>,
    /// Whether the run has taken its rules. Until then, whoever continues the run can choose
    /// again which ones it takes.
    is_taken: bool,
    /// The rules that it added.
    added: WithEntries<'a>,
    /// How many of them the run has at the end.
    left: usize,
}

impl Search<'_> {
    /// Whether the rules with this number are from the search. Otherwise, it is the line of
    /// a call.
    fn is_from(&self, number: u64) -> bool {
        self.searched.iter().any(|(line, _)| *line == number)
    }
}

struct Better<'a> {
    rules: &'a BetterRules,
    is_taken: bool,
    left: usize,
}

struct Called<'a> {
    agent: &'a str,
    call: &'a Call,
    /// Empty if this version cannot read them.
    rules: Rc<WithEntries<'a>>,
    /// How many rules it added.
    added: usize,
    is_changed: bool,
    answer: Option<&'a Result<Value, String>>,
    refused: &'a BTreeSet<Reason>,
}

impl<'a> Called<'a> {
    fn entries(&self) -> BTreeSet<&'a str> {
        let entries = self.rules.iter().flat_map(|(_, entries)| entries);
        entries.copied().collect()
    }
}

/// A change that did not happen.
struct Refusal<'a> {
    line: u64,
    tool: &'a str,
    reasons: &'a BTreeSet<Reason>,
    /// What the agent got.
    answer: String,
}

struct Report<'a> {
    line: u64,
    agent: &'a str,
    arguments: &'a ReportProblemArguments,
}

struct UnknownProof<'a> {
    line: u64,
    /// Empty if the rule is for none.
    entries: BTreeSet<&'a str>,
    milliseconds: u64,
    reason: &'a str,
}

/// How the run stopped, after its last line.
#[derive(Default)]
enum End<'a> {
    /// It goes on, or the program was killed.
    #[default]
    Unknown,
    /// All agents were asked to stop. The budget is in [`Progress`]. With the line of the
    /// reason.
    Stopped(u64, &'a str),
    Contradicted(u64, &'a str),
    /// With the line, and with the name of the program that gave a wrong result.
    WrongProgram(u64, &'a str),
    Finished,
}

static NO_REASON: BTreeSet<Reason> = BTreeSet::new();
const COVERED: &str = "covered";

impl<'a> Reading<'a> {
    fn new(entries: &'a [Entry]) -> Self {
        let state = |entry: &Entry| word(&entry.state);
        Self {
            entries,
            states: entries
                .iter()
                .map(|entry| (&*entry.name, Some(state(entry))))
                .collect(),
            progress: Progress::default(),
            calls: BTreeMap::new(),
            not_read: vec![],
            search: Search::default(),
            tried_without: BTreeSet::new(),
            better: BTreeMap::new(),
            reports: vec![],
            compiler_failures: vec![],
            wrong_measured: vec![],
            stopped_programs: BTreeMap::new(),
            unknown_proofs: vec![],
            helped: BTreeSet::new(),
            late_questions: 0,
            proofs: 0,
            parts: vec![],
            paused: 0,
            pause: None,
            is_wait_cut: false,
            end: End::Unknown,
        }
    }

    /// Every kind of line is named here, so that a new one is not forgotten. `History::add`
    /// of the harness also follows submissions and entries that were given up. Both must
    /// understand them in the same way.
    fn add(&mut self, model: &TargetModel, line: &'a Line) -> Result<(), String> {
        let is_start = matches!(
            line.event,
            Event::Started { .. }
                | Event::Optimizes(_)
                | Event::Continued { .. }
                | Event::BetterRules(_)
        );
        match self.parts.last_mut() {
            Some((_, last)) if !is_start => *last = line.milliseconds,
            None if !is_start => return Err("the run has not started".into()),
            _ => self.parts.push((line.milliseconds, line.milliseconds)),
        }
        match &line.event {
            Event::Started { .. } | Event::Optimizes(_) if line.number > 0 => {
                return Err("the run starts a second time".into());
            }
            Event::Started { .. } | Event::Assigned { .. } | Event::NeededRules { .. } => {}
            Event::Optimizes(start) => self.ask(None, &start.questions),
            Event::Optimization(OptimizationEvent::Moved {
                submission,
                questions,
                ..
            }) => {
                let rules = Rc::clone(&self.called(*submission)?.rules);
                self.ask(Some((*submission, &rules)), questions);
            }
            Event::Optimization(OptimizationEvent::Measured { result, .. }) => {
                let wrong = result.wrong_results().into_iter();
                self.wrong_measured
                    .extend(wrong.map(|program| (line.number, program)));
            }
            Event::Optimization(OptimizationEvent::TriedWithout(tried)) => {
                self.tried_without.insert(line.number);
                let wrong = tried.wrong_results().into_iter();
                self.wrong_measured
                    .extend(wrong.map(|program| (line.number, program)));
            }
            // The rest of the report of an optimization is not built yet.
            Event::Optimization(_) => {}
            Event::Continued { questions, .. } => {
                self.end = End::Unknown;
                // Without a line about the stop, the program was killed.
                let before = self.parts.iter().rev().nth(1);
                self.cut_wait(before.map_or(line.milliseconds, |(_, last)| *last));
                if mem::take(&mut self.is_wait_cut) {
                    self.pause = Some(line.milliseconds);
                }
                self.help(questions);
                self.ask(None, questions);
            }
            Event::Called { agent, call } => {
                let text = match call {
                    Call::SubmitRule(arguments) => &*arguments.rules,
                    Call::SubmitChange(arguments) => &arguments.rules,
                    Call::Check(arguments) => arguments.rules.as_deref().unwrap_or_default(),
                    _ => "",
                };
                // The answer says what is wrong with rules that nobody can read.
                let rules = read(model, text).unwrap_or_default();
                let called = Called {
                    agent,
                    call,
                    rules: self.with_entries(rules).into(),
                    added: 0,
                    is_changed: false,
                    answer: None,
                    refused: &NO_REASON,
                };
                self.calls.insert(line.number, called);
            }
            Event::Searched(searched) => self.search.searched.push((line.number, searched)),
            Event::SearchChecked(checked) => self.search.checked.push((line.number, checked)),
            Event::BetterRules(rules) => {
                let better = Better {
                    rules,
                    is_taken: false,
                    left: 0,
                };
                self.better.insert(line.number, better);
                self.help(&rules.questions);
                self.ask(None, &rules.questions);
            }
            Event::Changed(change) => {
                let mut added = vec![];
                for text in change.added() {
                    added.extend(read(model, text)?);
                }
                self.end = End::Unknown;
                // An earlier rule or a wrong one can have the same name.
                for rule in &added {
                    self.helped.remove(&*rule.name);
                }
                if let Some(better) = self.better.get_mut(&change.call()) {
                    // They have the patterns and conditions of the old ones, so every entry
                    // stays as it was.
                    better.is_taken = true;
                } else if self.tried_without.contains(&change.call()) {
                    // The tool removed rules before the agents began, so nobody has called it.
                    if !added.is_empty() {
                        return Err("the tool added rules to those of the start".into());
                    }
                } else if !self.search.is_from(change.call()) {
                    let called = self.called(change.call())?;
                    called.is_changed = true;
                    called.added += added.len();
                } else {
                    self.search.is_taken = true;
                    let checked = self.search.checked.last();
                    match checked.and_then(|(_, checked)| checked.states.as_ref()) {
                        Some(states) => {
                            for (name, state) in states {
                                self.set_state(name, state)?;
                            }
                        }
                        None if added.is_empty() => {}
                        // An old log does not say which entries they cover.
                        None => self.forget_states(),
                    }
                    let added = self.with_entries(added);
                    self.search.added.extend(added);
                }
            }
            Event::Answered {
                call,
                answer,
                questions,
                refused,
                ..
            } => {
                let called = self.called(*call)?;
                if called.answer.replace(answer).is_some() {
                    return Err(format!("line {} has two answers", call + 1));
                }
                called.refused = refused;
                let (agent, is_changed, call_of) = (called.agent, called.is_changed, called.call);
                match (answer, call_of) {
                    // Its answer has no entries.
                    (Ok(_), Call::SubmitChange(_) | Call::Accept(_)) => {}
                    (Ok(answer), call) if call.is_change() => self.states_from(answer)?,
                    (Err(_), _) if is_changed => self.forget_states(),
                    (Ok(_), Call::ReportProblem(arguments)) => self.reports.push(Report {
                        line: *call,
                        agent,
                        arguments,
                    }),
                    _ => {}
                }
                if is_changed {
                    self.help(questions);
                }
                let rules = Rc::clone(&self.called(*call)?.rules);
                self.ask(Some((*call, &rules)), questions);
            }
            Event::Malformed {
                tool,
                error,
                refused,
                ..
            }
            | Event::Refused {
                tool,
                error,
                refused,
                ..
            } => self.not_read.push(Refusal {
                line: line.number,
                tool,
                reasons: refused,
                answer: error.clone(),
            }),
            Event::ProvedAgain(questions) => {
                self.help(questions);
                self.ask(None, questions);
            }
            Event::Contradicted(all) => {
                // The worst one is the first, also if an old log has several such lines.
                if let Some(why) = all.first()
                    && !matches!(self.end, End::Contradicted(..))
                {
                    self.end = End::Contradicted(line.number, &why.reason);
                }
            }
            Event::CompilerFailed {
                why, wrong_program, ..
            } => {
                self.compiler_failures.push((line.number, why));
                if let Some(program) = wrong_program {
                    self.end = End::WrongProgram(line.number, program);
                }
            }
            Event::CompilerNoted { note, .. } => match note {
                CompilerNote::Stopped(program) => {
                    self.stopped_programs.entry(program).or_insert(line.number);
                }
                // Only the log says this.
                CompilerNote::UnneededClasses { .. } => {}
            },
            Event::Writing { .. } | Event::Ending => {}
            Event::Finished => self.end = End::Finished,
            Event::Runner(event) => {
                match event {
                    RunnerEvent::Stopped { reason } => {
                        // After a wrong result, this line only repeats it.
                        if !matches!(self.end, End::WrongProgram(..)) {
                            self.end = End::Stopped(line.number, reason);
                        }
                        self.cut_wait(line.milliseconds);
                    }
                    // No agent works any more, so nobody waits.
                    RunnerEvent::Finishing { .. } => self.cut_wait(line.milliseconds),
                    RunnerEvent::Paused { .. } => {
                        self.pause.get_or_insert(line.milliseconds);
                    }
                    RunnerEvent::Unpaused => {
                        let since = self.pause.take().unwrap_or(line.milliseconds);
                        self.paused += line.milliseconds.saturating_sub(since);
                    }
                    _ => {}
                }
                // They are long, and nothing here needs them.
                if !matches!(event, RunnerEvent::Message { .. }) {
                    self.progress.add(event);
                }
            }
        }
        Ok(())
    }

    /// After the last line.
    fn end(&mut self, model: &TargetModel) {
        if let Some((_, last)) = self.parts.last() {
            self.cut_wait(*last);
        }
        let is_lost = |called: &Called| called.is_changed && called.answer.is_none();
        if self.calls.values().any(is_lost) {
            self.forget_states();
        }
        // Only now all rules of the search are known, those it added and those it left out.
        for (line, checked) in self.search.checked.clone() {
            let left_out = checked.left_out.iter();
            // The reason of one that nobody can read is in the list of the search.
            let left_out = left_out.filter_map(|left_out| read(model, &left_out.rule).ok());
            let mut rules = self.with_entries(left_out.flatten().collect());
            rules.extend(self.search.added.iter().cloned());
            self.ask(Some((line, &rules)), &checked.questions);
        }
    }

    fn with_entries(&self, rules: Vec<Rule>) -> WithEntries<'a> {
        let rules = rules.into_iter().map(|rule| {
            let entries = self.entries.iter().filter(|entry| is_for(entry, &rule));
            let entries = entries.map(|entry| &*entry.name).collect();
            (rule, entries)
        });
        rules.collect()
    }

    /// If all agents wait, they stop at this time.
    fn cut_wait(&mut self, time: u64) {
        if let Some(since) = self.pause.take() {
            self.paused += time.saturating_sub(since);
            self.is_wait_cut = true;
        }
    }

    /// Remembers which rules of the run needed the proof helper. `questions` are about them.
    fn help(&mut self, questions: &'a Questions) {
        let proofs = questions.proofs.iter();
        let helped = proofs.filter(|proof| !proof.hidden_steps.is_empty());
        self.helped.extend(helped.map(|proof| &*proof.rule));
    }

    fn called(&mut self, line: u64) -> Result<&mut Called<'a>, String> {
        let called = self.calls.get_mut(&line);
        called.ok_or_else(|| format!("line {} is not a call", line + 1))
    }

    /// The answer to a change names all entries whose state changed.
    fn states_from(&mut self, answer: &Value) -> Result<(), String> {
        let entries = answer["entries"].as_array();
        for entry in entries.ok_or("the answer to a change names no entries")? {
            let (Some(name), Some(state)) = (entry["name"].as_str(), entry["state"].as_str())
            else {
                return Err("an entry in the answer has no name or no state".into());
            };
            self.set_state(name, state)?;
        }
        Ok(())
    }

    fn set_state(&mut self, name: &str, state: &str) -> Result<(), String> {
        let known = self.states.get_mut(name).ok_or_else(|| {
            format!("the work list of this version of the tool has no entry {name}")
        })?;
        *known = Some(state.into());
        Ok(())
    }

    /// The rules changed, and nothing says which entries that changed. A run never accepts a
    /// change that uncovers an entry.
    fn forget_states(&mut self) {
        let states = self.states.values_mut();
        states
            .filter(|state| state.as_deref() != Some(COVERED))
            .for_each(|state| *state = None);
    }

    /// `asked` is the line of who asked, with their rules. Without it, the proofs are repeated
    /// ones.
    fn ask(&mut self, asked: Option<(u64, &WithEntries<'a>)>, questions: &'a Questions) {
        let Questions {
            proofs,
            stack_pointer,
        } = questions;
        self.proofs += proofs.len();
        for proof in proofs {
            let (Some(reason), Some((line, rules))) = (&proof.solver.open, asked) else {
                continue;
            };
            let rule = rules.iter().find(|(rule, _)| rule.name == proof.rule);
            let entries = rule.map(|(_, entries)| entries.clone());
            self.unknown_proofs.push(UnknownProof {
                line,
                entries: entries.unwrap_or_default(),
                milliseconds: proof.milliseconds,
                reason,
            });
        }
        let late = stack_pointer.iter();
        self.late_questions += late.filter(|q| q.answer == MovesSp::TimedOut).count();
    }

    fn is_covered(&self, name: &str) -> bool {
        let state = self.states.get(name);
        state.is_some_and(|state| state.as_deref() == Some(COVERED))
    }

    /// All calls of `submit_rule` that became one, with their lines.
    fn submissions(&self) -> impl Iterator<Item = (u64, &Called<'a>)> {
        let calls = self.calls.iter().map(|(line, called)| (*line, called));
        calls.filter(|(_, called)| matches!(called.call, Call::SubmitRule(_)))
    }

    /// The changes that did not happen, also those that nobody could read.
    fn refusals(&self) -> Vec<Refusal<'a>> {
        let calls = self
            .calls
            .iter()
            .filter(|(_, called)| !called.refused.is_empty());
        let calls = calls.map(|(line, called)| Refusal {
            line: *line,
            tool: called.call.tool(),
            reasons: called.refused,
            answer: called.answer.map(why).unwrap_or_default(),
        });
        let not_read = self.not_read.iter().map(|refusal| Refusal {
            answer: refusal.answer.clone(),
            ..*refusal
        });
        let mut all: Vec<_> = calls.chain(not_read).collect();
        all.retain(|refusal| tools::is_change(refusal.tool));
        all.sort_by_key(|refusal| refusal.line);
        all
    }

    /// The entries that agents gave up and that no rule covers, as far as the log says.
    fn given_up(&self, is_wanted: impl Fn(ProblemKind) -> bool) -> Vec<&Report<'a>> {
        let reports = self.reports.iter();
        let given_up = reports.filter(|report| {
            let ReportProblemArguments { kind, entry, .. } = report.arguments;
            let is_open = |name: &String| !self.is_covered(name);
            kind.gives_up() && is_wanted(*kind) && entry.as_ref().is_some_and(is_open)
        });
        given_up.collect()
    }
}

/// Why a change did not happen, from its answer.
fn why(answer: &Result<Value, String>) -> String {
    let answer = match answer {
        Ok(answer) => answer,
        Err(error) => return error.clone(),
    };
    let texts = |value: &Value| -> Vec<String> {
        let all = value.as_array().into_iter().flatten();
        all.filter_map(|text| text.as_str().map(str::to_owned))
            .collect()
    };
    let rules = answer["rules"].as_array().into_iter().flatten();
    let problems = rules.filter_map(|rule| {
        let (kind, text) = rule["problem"].as_object()?.iter().next()?;
        Some(format!("{kind}: {}", text.as_str()?))
    });
    let all: Vec<_> = texts(&answer["refused"])
        .into_iter()
        .chain(problems)
        .collect();
    all.join(" / ")
}

/// Whether the rule covers something of the entry. A `combine` rule covers nothing, so it is in no
/// table (Q596).
fn is_for(entry: &Entry, rule: &Rule) -> bool {
    !rule.is_combine() && entry.is_for(rule)
}

/// How many instructions a rule needs. A rewrite needs other rules, so it has no number.
fn length(rule: &Rule) -> Option<usize> {
    match &rule.action {
        Action::Select(steps) => Some(steps.len()),
        Action::Rewrite(_) | Action::Combine(_) => None,
    }
}

/// The kind of an entry, as agents get them.
fn kind(entry: &Entry) -> &'static str {
    Group::of(entry).name()
}
