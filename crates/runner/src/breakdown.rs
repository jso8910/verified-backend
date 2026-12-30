//! The breakdown of a run for `docs/runs/`, from its log alone. "What to evaluate" in
//! docs/next-steps.md says what belongs in it.
//!
//! Only the work list itself is not from the log: which entries an ISA has, of which kind
//! they are, and which of them a rule is for. That comes from this version of the tool, and
//! the breakdown says so. If the log does not have a number, the breakdown says that, too.
use std::collections::{BTreeMap, BTreeSet};

use harness::{
    Group,
    log::{Event, Line, MovesSp, Questions, Reason, RunnerEvent},
    rules_after,
    tools::{self, Call, ProblemKind, ReportProblemArguments},
    work_list,
};
use model::TargetModel;
use rules::{Action, Rule, RuleSet, work_list::Entry};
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
}

/// The ISA of a run, from the first line of its log.
pub fn isa(lines: &[Line]) -> Result<&str, String> {
    match lines.first().map(|line| &line.event) {
        Some(Event::Started { isa, .. }) => Ok(isa),
        _ => Err("the log does not begin with the start of a run".into()),
    }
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
    let list = work_list(model, &RuleSet::parse(model, "")?)?;
    let mut run = Reading::new(&list.entries);
    for line in lines {
        run.add(model, line)
            .map_err(|error| format!("line {}: {error}", line.number + 1))?;
    }
    run.end();
    let mut rules = vec![];
    for (name, text, _) in rules_after(model, lines)? {
        rules.extend(read(model, &text).map_err(|error| format!("the rule {name}: {error}"))?);
    }
    let hand_written = options.hand_written.map(|text| read(model, text));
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
    reports: Vec<Report<'a>>,
    unknown_proofs: Vec<UnknownProof<'a>>,
    /// The rules that needed steps of the proof helper. The steps stay in the log.
    helped: BTreeSet<&'a str>,
    /// Questions about the stack pointer without an answer in time.
    late_questions: usize,
    proofs: usize,
    /// Each part without a stop: the times of its first and of its last line.
    parts: Vec<(u64, u64)>,
    /// How long all agents waited for a rate limit, and when the current wait began.
    paused: u64,
    pause: Option<u64>,
    end: End<'a>,
}

struct Called<'a> {
    agent: &'a str,
    call: &'a Call,
    /// With their entries, if this version can read them.
    rules: Vec<(Rule, BTreeSet<&'a str>)>,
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
    /// All agents were asked to stop. The budget is in [`Progress`].
    Stopped(&'a str),
    Contradicted(&'a str),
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
            reports: vec![],
            unknown_proofs: vec![],
            helped: BTreeSet::new(),
            late_questions: 0,
            proofs: 0,
            parts: vec![],
            paused: 0,
            pause: None,
            end: End::Unknown,
        }
    }

    /// Every kind of line is named here, so that a new one is not forgotten.
    fn add(&mut self, model: &TargetModel, line: &'a Line) -> Result<(), String> {
        let is_start = matches!(line.event, Event::Started { .. } | Event::Continued { .. });
        match self.parts.last_mut() {
            Some((_, last)) if !is_start => *last = line.milliseconds,
            None if !is_start => return Err("the run has not started".into()),
            _ => self.parts.push((line.milliseconds, line.milliseconds)),
        }
        match &line.event {
            Event::Started { .. } if line.number > 0 => {
                return Err("the run starts a second time".into());
            }
            Event::Started { .. } | Event::Assigned { .. } => {}
            Event::Continued { questions, .. } => {
                self.end = End::Unknown;
                self.pause = None;
                self.ask(None, questions)?;
            }
            Event::Called { agent, call } => {
                let text = match call {
                    Call::SubmitRule(arguments) => &*arguments.rules,
                    Call::Check(arguments) => arguments.rules.as_deref().unwrap_or_default(),
                    _ => "",
                };
                // The answer says what is wrong with rules that nobody can read.
                let rules = read(model, text).unwrap_or_default().into_iter();
                let rules = rules.map(|rule| {
                    let entries = self.entries.iter().filter(|entry| entry.is_for(&rule));
                    let entries = entries.map(|entry| &*entry.name).collect();
                    (rule, entries)
                });
                let called = Called {
                    agent,
                    call,
                    rules: rules.collect(),
                    added: 0,
                    is_changed: false,
                    answer: None,
                    refused: &NO_REASON,
                };
                self.calls.insert(line.number, called);
            }
            Event::Changed(change) => {
                let mut added = 0;
                for text in change.added() {
                    added += read(model, text)?.len();
                }
                let called = self.called(change.call())?;
                called.is_changed = true;
                called.added += added;
                self.end = End::Unknown;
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
                    (Ok(answer), call) if call.is_change() => self.states_from(answer)?,
                    (Err(_), _) if is_changed => self.forget_states(),
                    (Ok(_), Call::ReportProblem(arguments)) => self.reports.push(Report {
                        line: *call,
                        agent,
                        arguments,
                    }),
                    _ => {}
                }
                self.ask(Some(*call), questions)?;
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
            Event::ProvedAgain(questions) => self.ask(None, questions)?,
            Event::Contradicted(why) => self.end = End::Contradicted(&why.reason),
            Event::Writing { .. } | Event::Ending => {}
            Event::Finished => self.end = End::Finished,
            Event::Runner(event) => {
                match event {
                    RunnerEvent::Stopped { reason } => self.end = End::Stopped(reason),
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
    fn end(&mut self) {
        let is_lost = |called: &Called| called.is_changed && called.answer.is_none();
        if self.calls.values().any(is_lost) {
            self.forget_states();
        }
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
            let known = self.states.get_mut(name).ok_or_else(|| {
                format!("the work list of this version of the tool has no entry {name}")
            })?;
            *known = Some(state.into());
        }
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

    fn ask(&mut self, call: Option<u64>, questions: &'a Questions) -> Result<(), String> {
        let Questions {
            proofs,
            stack_pointer,
        } = questions;
        self.proofs += proofs.len();
        for proof in proofs {
            if !proof.hidden_steps.is_empty() {
                self.helped.insert(&proof.rule);
            }
            let (Some(reason), Some(line)) = (&proof.solver.open, call) else {
                continue;
            };
            let mut rules = self.called(line)?.rules.iter();
            let rule = rules.find(|(rule, _)| rule.name == proof.rule);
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
        Ok(())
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

    /// The entries that agents gave up and that no rule covers.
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

/// How the log writes a value from a fixed list.
fn word(value: &impl serde::Serialize) -> String {
    let value = serde_json::to_value(value).expect("the log could write it");
    value.as_str().expect("it is a word").into()
}

/// How many instructions a rule needs. A rewrite needs other rules, so it has no number.
fn length(rule: &Rule) -> Option<usize> {
    match &rule.action {
        Action::Select(steps) => Some(steps.len()),
        Action::Rewrite(_) => None,
    }
}

/// The kind of an entry, as agents get them.
fn kind(entry: &Entry) -> &'static str {
    Group::of(entry).name()
}
