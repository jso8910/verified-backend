//! The report of an optimization, from its log alone, wherever the log ends.
//!
//! It is for the people who work on the tool: it has numbers of single programs and texts of
//! agents, so no agent gets it, and it is not for `docs/runs/`. If the log does not have a
//! fact, the report says so and never shows a zero instead.
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::{self, Display, Formatter},
    path::{Path, PathBuf},
};

use harness::{
    INCOMPLETE,
    areas::{Allowed, Decision, Part, Refused},
    files_of, full_name,
    log::{
        Asked, ComparedProgram, ComparedRules, Count, DecidedAbout, Event, Held, LevelRatios, Line,
        Measurement, OptimizationEvent as Happened, Optimizes, ProgramResult, Progress as State,
        Reason, RunnerEvent, Tokens, TriedWithout, WithoutRules, word,
    },
    tools::{Call, ReportKind},
    why_rules_stay,
};
use serde_json::Value;

use super::{kinds, list, uncertain_ends};
use crate::{
    Commit, RULES, breakdown::is_contradicted, messages, progress::Progress, tokens::Weights,
};

const NOT_IN_LOG: &str = "not in the log";

/// What the log of an optimization says.
pub struct OptimizationReport<'a> {
    name: &'a str,
    start: &'a Optimizes,
    is_contradicted: bool,
    end: End<'a>,
    /// The folder for its files, and whether the rules have changed since it wrote them.
    written: Option<(PathBuf, bool)>,
    /// They are not enough for a whole compiler.
    is_incomplete: bool,
    /// Between the first and the last line, also while the program was stopped.
    milliseconds: u64,
    /// How much of it the program was stopped, until now: from the last line before each start
    /// to the line that it continued. A program that is killed writes no line, so what it did
    /// after its last one counts too, and so does proving the rules again. No agent works then.
    stopped: u64,
    /// When the last line was written.
    at: u64,
    /// With their lines.
    wrong_results: Vec<(u64, String)>,
    commit: Option<Commit>,
    /// Of the last start.
    weights: Option<Weights>,
    progress: Progress,
    /// The agents with their places, and whether the log has their tokens.
    agents: Vec<(&'a str, (usize, usize), bool)>,
    /// By the agent: its answers that call `decide`.
    deciding: BTreeMap<&'a str, Deciding>,
    /// Agents that stopped before their work was done, by their place, in the order of
    /// [`TROUBLES`].
    troubles: BTreeMap<(usize, usize), [BTreeSet<&'a str>; 4]>,
    /// Why no agent works in a place any more.
    ended: BTreeMap<(usize, usize), &'a str>,
    /// By the line of the call.
    submissions: BTreeMap<u64, Submission<'a>>,
    /// The first measurement before the rules changed.
    first: Option<&'a [ComparedProgram]>,
    /// The calls of the accepted submissions, in the order in which they were accepted.
    accepted: Vec<u64>,
    /// What the tool tried before the agents began, by its line.
    tried_without: BTreeMap<u64, &'a TriedWithout>,
    /// Those that led to a removal.
    removed: BTreeSet<u64>,
    /// Whether the log says that the tool has tried everything.
    are_all_tried: bool,
    /// All changes of the accepted rules, in their order.
    changes: Vec<Changed<'a>>,
    /// Why calls became no submission.
    not_submitted: BTreeMap<String, usize>,
    /// The numbers of the questions that the answers of the tools show.
    shown: BTreeSet<u64>,
    /// By the number of the question: what it is about, and the answer.
    decided: BTreeMap<u64, (&'static str, bool)>,
    asked: Vec<AskedAt<'a>>,
    /// How many comparisons of costs the server made, and their milliseconds.
    comparisons: (usize, u64),
    reports: Vec<(&'a str, ReportKind, &'a str)>,
    note: Option<&'a str>,
    report: Option<&'a str>,
}

/// A change of the accepted rules.
struct Changed<'a> {
    title: String,
    by: ChangedBy,
    /// None if the log has no comparison for it.
    compared: Option<&'a ComparedRules>,
}

#[derive(Clone, Copy, PartialEq)]
enum ChangedBy {
    /// Before the agents began.
    Tool,
    Agent,
}

/// What can happen to an agent before its work is done.
const TROUBLES: [&str; 4] = [
    "crashed or was stuck",
    "lost its session",
    "had too long a conversation",
    "was replaced with a note or without one",
];

/// How the log ends.
#[derive(Clone, Copy)]
enum End<'a> {
    /// It goes on, or the program was killed.
    Unknown,
    Finished,
    Budget,
    Stopped(&'a str),
}

struct Submission<'a> {
    /// Who wrote it, and who has it now, with its number for that agent.
    author: &'a str,
    owner: &'a str,
    number: u64,
    note: &'a str,
    state: &'a State,
    measured: Option<&'a Measurement>,
    is_accepted: bool,
    /// Why the areas let each edit through, at the last check.
    areas: &'a [Decision],
    /// The last answer of `accept` that said no.
    not_accepted: Option<&'a str>,
    /// Its round has ended.
    is_over: bool,
    /// Whether the areas ever refused it, and whether the orchestrator had refused the idea.
    outside: Option<By>,
    /// Since when it waits for the orchestrator, and how long it did before.
    waits_since: Option<u64>,
    waited: u64,
}

#[derive(Clone, Copy, PartialEq)]
enum By {
    List,
    Orchestrator,
}

/// An agent asked something by itself.
struct AskedAt<'a> {
    line: u64,
    about: &'a Asked,
    /// Without the time that the program was stopped, like all waiting times.
    milliseconds: u64,
    /// Until the answer, and what it was.
    answered: Option<(u64, bool)>,
}

/// The tokens of the answers in which an agent calls `decide` (Q469). The log has a line with
/// all tokens of the agent when an answer begins, before its messages, and again when it is
/// complete. Only the beginning of an answer changes [`Count::answered_at`].
#[derive(Default)]
struct Deciding {
    /// The last such line, and what the agent had used before this answer.
    count: Count,
    before: Tokens,
    /// Otherwise, the process has ended, and new tokens belong to no answer.
    is_answering: bool,
    calls_decide: bool,
    /// Of the complete answers.
    answers: usize,
    tokens: Tokens,
}

impl Deciding {
    fn count(&mut self, count: Count) {
        if count.answered_at != self.count.answered_at {
            self.end();
            self.before = self.count.without_estimates();
            self.is_answering = true;
        }
        if self.is_answering {
            self.count = count;
        } else {
            (self.count.total, self.count.estimated) = (count.total, count.estimated);
        }
    }

    /// The answer has ended.
    fn end(&mut self) {
        if self.is_answering && self.calls_decide {
            self.answers += 1;
            // A summary after the answer is not a part of it.
            let answer = self.count.without_estimates();
            let answer = answer.zip(self.before, u64::saturating_sub);
            self.tokens = self.tokens + answer;
        }
        (self.is_answering, self.calls_decide) = (false, false);
    }
}

static CHECKING: State = State::Checking;

impl<'a> OptimizationReport<'a> {
    /// `name` is only shown. Fails if the lines are not those of an optimization.
    pub fn new(name: &'a str, lines: &'a [Line]) -> Result<Self, String> {
        let (first, last) = match (lines.first(), lines.last()) {
            (Some(first), Some(last)) => (first, last),
            _ => return Err("the log is empty".into()),
        };
        let Event::Optimizes(start) = &first.event else {
            return Err("the log does not begin with the start of an optimization".into());
        };
        let mut report = Self {
            name,
            start,
            is_contradicted: is_contradicted(lines),
            end: End::Unknown,
            written: None,
            is_incomplete: false,
            milliseconds: last.milliseconds.saturating_sub(first.milliseconds),
            stopped: 0,
            at: first.milliseconds,
            wrong_results: vec![],
            commit: None,
            weights: None,
            progress: Progress::default(),
            agents: vec![],
            deciding: BTreeMap::new(),
            troubles: BTreeMap::new(),
            ended: BTreeMap::new(),
            submissions: BTreeMap::new(),
            first: None,
            accepted: vec![],
            tried_without: BTreeMap::new(),
            removed: BTreeSet::new(),
            are_all_tried: false,
            changes: vec![],
            not_submitted: BTreeMap::new(),
            shown: BTreeSet::new(),
            decided: BTreeMap::new(),
            asked: vec![],
            comparisons: (0, 0),
            reports: vec![],
            note: None,
            report: None,
        };
        let mut calls = BTreeMap::new();
        for line in lines {
            let added = report.add(&mut calls, line);
            added.map_err(|error| format!("line {}: {error}", line.number + 1))?;
            report.at = line.milliseconds;
        }
        report.deciding.values_mut().for_each(Deciding::end);
        let now = report.at.saturating_sub(report.stopped);
        for submission in report.submissions.values_mut() {
            submission.go_on(now);
        }
        Ok(report)
    }

    fn add(
        &mut self,
        calls: &mut BTreeMap<u64, (&'a str, &'a Call)>,
        line: &'a Line,
    ) -> Result<(), String> {
        match &line.event {
            Event::Continued { .. } => {
                self.end = End::Unknown;
                self.stopped += line.milliseconds.saturating_sub(self.at);
            }
            Event::Finished => self.end = End::Finished,
            Event::Writing { files } => {
                // `name` is only for people.
                let name = full_name(&self.start.run, self.name);
                let folder = files_of(Path::new(RULES), &self.start.isa, &name);
                self.written = Some((folder, false));
                self.is_incomplete = files.contains_key(INCOMPLETE);
            }
            Event::Called { agent, call } => {
                calls.insert(line.number, (agent, call));
            }
            Event::Changed(change) => {
                if let Some((_, is_old)) = &mut self.written {
                    *is_old = true;
                }
                if let Some(tried) = self.tried_without.get(&change.call()) {
                    if !change.added().is_empty() {
                        return Err("the tool added rules to those of the start".into());
                    }
                    let compared = match &tried.result {
                        WithoutRules::Measured(Measurement::Compared(compared)) => Some(&**compared),
                        _ => return Err("the tool removed rules without a comparison".into()),
                    };
                    self.removed.insert(change.call());
                    self.changes.push(Changed {
                        title: format!("the rules of {}", tried.entries.join(", ")),
                        by: ChangedBy::Tool,
                        compared,
                    });
                    return Ok(());
                }
                let (agent, call) = calls.get(&change.call()).ok_or("no call for the change")?;
                let Call::Accept(arguments) = call else {
                    return Err("another call than `accept` changed the rules".into());
                };
                let mut all = self.submissions.iter_mut();
                let (call, submission) = all
                    .find(|(_, one)| (one.owner, one.number) == (*agent, arguments.submission))
                    .ok_or("an unknown submission was accepted")?;
                submission.is_accepted = true;
                self.accepted.push(*call);
                self.changes.push(Changed {
                    title: submission.title(),
                    by: ChangedBy::Agent,
                    compared: submission.compared(),
                });
            }
            Event::Answered {
                call,
                answer,
                refused,
                ..
            } => self.answered(calls.get(call).copied(), *call, answer, refused),
            Event::CompilerFailed {
                wrong_program: Some(program),
                ..
            } => self
                .wrong_results
                .push((line.number, format!("{program}, in `compile`"))),
            Event::Optimization(happened) => self.happened(line, happened)?,
            Event::Runner(event) => {
                self.progress.add(event);
                self.runner(event)?;
            }
            // Each one is named, here and below, so that nobody forgets a new one.
            Event::CompilerFailed {
                wrong_program: None,
                ..
            }
            // The first line is in `start`, and contradictions are in `is_contradicted`.
            | Event::Optimizes(_)
            | Event::Contradicted(_)
            | Event::Malformed { .. }
            | Event::Refused { .. }
            | Event::CompilerNoted { .. }
            | Event::ProvedAgain(_)
            | Event::Ending
            // Only in the selection harness.
            | Event::Started { .. }
            | Event::Assigned { .. }
            | Event::Searched(_)
            | Event::SearchChecked(_)
            | Event::BetterRules(_)
            | Event::NeededRules { .. } => {}
        }
        Ok(())
    }

    /// The first comparison has the numbers of the start.
    fn compared(&mut self, result: &'a Measurement) {
        if let Measurement::Compared(compared) = result
            && self.changes.is_empty()
        {
            self.first.get_or_insert(&compared.programs);
        }
    }

    fn answered(
        &mut self,
        called: Option<(&'a str, &'a Call)>,
        line: u64,
        answer: &'a Result<Value, String>,
        refused: &BTreeSet<Reason>,
    ) {
        let Some((agent, call)) = called else {
            return;
        };
        match call {
            Call::SubmitChange(_) if !self.submissions.contains_key(&line) => {
                for reason in refused {
                    *self.not_submitted.entry(word(reason)).or_default() += 1;
                }
            }
            Call::Accept(arguments) => {
                let why = match answer {
                    Ok(answer) => answer["why"].as_str(),
                    Err(why) => Some(&**why),
                };
                let mut all = self.submissions.values_mut();
                let found =
                    all.find(|one| (one.owner, one.number) == (agent, arguments.submission));
                if let (Some(submission), Some(why)) = (found, why) {
                    submission.not_accepted = Some(why);
                }
            }
            Call::Report(report) if answer.is_ok() => {
                self.reports.push((agent, report.kind, &report.text));
            }
            Call::WaitForNews(_) | Call::Overview(_) => {
                let answer = answer.as_ref().ok();
                let lists = ["news", "open_questions"].map(|name| answer?.get(name)?.as_array());
                let news = lists.into_iter().flatten().flatten();
                let questions = news.filter_map(|news| news["question"].as_u64());
                self.shown.extend(questions);
            }
            _ => {}
        }
    }

    fn happened(&mut self, line: &'a Line, happened: &'a Happened) -> Result<(), String> {
        // The time that the program did not work is in no waiting time (Q481).
        let now = line.milliseconds.saturating_sub(self.stopped);
        let unknown = "an unknown submission";
        match happened {
            Happened::TookOver { old, new } => {
                let all = self.submissions.values_mut();
                all.filter(|one| one.owner == old)
                    .for_each(|one| one.owner = new);
            }
            Happened::RoundEnded { .. } => {
                for submission in self.submissions.values_mut() {
                    submission.is_over = true;
                    submission.go_on(now);
                }
            }
            Happened::RunEnded { note } => self.note = Some(note),
            Happened::ReportWritten { text, .. } => self.report = Some(text),
            Happened::Submitted {
                call,
                agent,
                number,
                note,
                ..
            } => {
                let submission = Submission {
                    author: agent,
                    owner: agent,
                    number: *number,
                    note: &note.name,
                    state: &CHECKING,
                    measured: None,
                    is_accepted: false,
                    areas: &[],
                    not_accepted: None,
                    is_over: false,
                    outside: None,
                    waits_since: None,
                    waited: 0,
                };
                self.submissions.insert(*call, submission);
            }
            Happened::Moved {
                submission,
                to,
                heir,
                ..
            } => {
                let submission = self.submissions.get_mut(submission).ok_or(unknown)?;
                if let Some(heir) = heir {
                    (submission.owner, submission.number) = (&heir.agent, heir.number);
                    submission.is_over = false;
                }
                submission.state = to;
                match to {
                    State::Asking { .. } => {
                        submission.waits_since.get_or_insert(now);
                    }
                    _ => submission.go_on(now),
                }
                if let State::Checked { areas, .. } = to {
                    submission.areas = areas;
                }
                if let State::Refused {
                    areas: Some(decisions),
                    ..
                } = to
                {
                    submission.outside = Some(refused_by(decisions));
                }
            }
            Happened::Measured { submission, result } => {
                let submission = self.submissions.get_mut(submission).ok_or(unknown)?;
                submission.measured = Some(result);
                self.compared(result);
                let wrong = result.wrong_results().into_iter();
                self.wrong_results
                    .extend(wrong.map(|program| (line.number, program)));
            }
            Happened::TriedWithout(tried) => {
                self.tried_without.insert(line.number, tried);
                if let WithoutRules::Measured(result) = &tried.result {
                    self.compared(result);
                }
                let wrong = tried.wrong_results().into_iter();
                self.wrong_results
                    .extend(wrong.map(|program| (line.number, program)));
            }
            // Whatever was removed has a line of its own.
            Happened::StartRulesTried => self.are_all_tried = true,
            Happened::Compared {
                comparisons,
                milliseconds,
                ..
            } => {
                self.comparisons.0 += comparisons;
                self.comparisons.1 += milliseconds;
            }
            Happened::Renewed {
                submission,
                has_new_rules,
            } => {
                let submission = self.submissions.get_mut(submission).ok_or(unknown)?;
                submission.state = &CHECKING;
                if *has_new_rules {
                    submission.measured = None;
                }
            }
            Happened::Asked { about, .. } => self.asked.push(AskedAt {
                line: line.number,
                about,
                milliseconds: now,
                answered: None,
            }),
            Happened::Decided {
                question,
                about,
                is_allowed,
                ..
            } => {
                let about = match about {
                    DecidedAbout::Rule {
                        part: Part::New, ..
                    } => "new_rule",
                    DecidedAbout::Rule {
                        part: Part::Old, ..
                    } => "old_rule",
                    DecidedAbout::Asked { line } => {
                        let mut asked = self.asked.iter_mut();
                        let asked = asked.find(|asked| asked.line == *line);
                        let asked = asked.ok_or("a decision about an unknown question")?;
                        let waited = now.saturating_sub(asked.milliseconds);
                        asked.answered = Some((waited, *is_allowed));
                        word_of(asked.about)
                    }
                };
                self.decided.insert(*question, (about, *is_allowed));
            }
            // A new agent goes on with what others left in earlier rounds, under its own numbers.
            Happened::Began { agent, ideas, .. } => {
                for (call, number) in ideas.iter().zip(1..) {
                    let submission = self.submissions.get_mut(call).ok_or(unknown)?;
                    (submission.owner, submission.number) = (agent, number);
                    submission.is_over = false;
                    if matches!(submission.state, State::Refused { .. }) {
                        submission.state = &CHECKING;
                    }
                }
            }
            Happened::AreasSet { .. }
            | Happened::ProcessStopped { .. }
            | Happened::AgentWanted { .. }
            | Happened::EndRefused { .. }
            | Happened::ReportBegan { .. }
            | Happened::NoteWritten { .. }
            | Happened::Shown { .. }
            | Happened::MeasurementWanted { .. }
            | Happened::NotAccepted { .. }
            | Happened::Heard { .. } => {}
        }
        Ok(())
    }

    fn runner(&mut self, event: &'a RunnerEvent) -> Result<(), String> {
        match event {
            RunnerEvent::Began {
                settings: Some(settings),
                ..
            } => {
                let weights = settings.options.get("weights").cloned();
                self.weights = weights.and_then(|weights| serde_json::from_value(weights).ok());
                let commit = settings.options.get("commit").cloned();
                self.commit = commit.and_then(|commit| serde_json::from_value(commit).ok());
            }
            RunnerEvent::Agent {
                agent,
                round,
                group,
                ..
            } => self.agents.push((agent, (*round, *group), false)),
            RunnerEvent::Message { agent, message } => {
                if messages::calls(&messages::parse(message)?, "decide") {
                    self.deciding.entry(agent).or_default().calls_decide = true;
                }
            }
            // The tokens in the next line can have helper requests too.
            RunnerEvent::Compared { agent, .. } => self.deciding.entry(agent).or_default().end(),
            RunnerEvent::Tokens { agent, count } => {
                self.deciding.entry(agent).or_default().count(*count);
                let mut agents = self.agents.iter_mut();
                if let Some(found) = agents.find(|(name, ..)| name == agent) {
                    found.2 = true;
                }
            }
            RunnerEvent::GroupEnded {
                round,
                group,
                reason,
            } => {
                self.ended.insert((*round, *group), reason);
            }
            RunnerEvent::BudgetStopped | RunnerEvent::ReserveUsed => self.end = End::Budget,
            RunnerEvent::Stopped { reason } => self.end = End::Stopped(reason),
            RunnerEvent::Failed { agent, .. } => self.trouble(0, agent)?,
            RunnerEvent::Lost { agent, .. } => self.trouble(1, agent)?,
            RunnerEvent::TooLong { agent } => self.trouble(2, agent)?,
            RunnerEvent::Replaced { agent, .. } => self.trouble(3, agent)?,
            // `progress` reads those that the report needs.
            RunnerEvent::Began { settings: None, .. }
            | RunnerEvent::Round { .. }
            | RunnerEvent::Place { .. }
            | RunnerEvent::RoundClosed { .. }
            | RunnerEvent::Session { .. }
            | RunnerEvent::CountUncertain { .. }
            | RunnerEvent::Wait { .. }
            | RunnerEvent::Paused { .. }
            | RunnerEvent::Unpaused
            | RunnerEvent::Silence { .. }
            | RunnerEvent::LimitNear { .. }
            | RunnerEvent::Reminded { .. }
            | RunnerEvent::BudgetDivided { .. }
            | RunnerEvent::Finishing { .. } => {}
        }
        Ok(())
    }

    /// `kind` is an index in [`TROUBLES`].
    fn trouble(&mut self, kind: usize, agent: &'a str) -> Result<(), String> {
        let mut agents = self.agents.iter();
        let found = agents.find(|(name, ..)| *name == agent);
        let (_, place, _) = found.ok_or("an unknown agent")?;
        self.troubles.entry(*place).or_default()[kind].insert(agent);
        Ok(())
    }

    /// The programs with the rules of the start and with those of the end. `None` if the log
    /// does not have the numbers.
    fn programs(&self) -> Option<Result<Vec<ComparedProgram>, String>> {
        let Some(first) = self.first else {
            // Nothing was compared, so nothing was accepted either.
            let names = self.start.programs.iter().flatten();
            let programs = names.zip(&self.start.numbers).map(|(name, levels)| {
                let same = |result: &ProgramResult| [result.clone(), result.clone()];
                ComparedProgram {
                    name: name.clone(),
                    group: None,
                    levels: levels.each_ref().map(same),
                }
            });
            let programs: Vec<_> = programs.collect();
            return (!programs.is_empty() && self.changes.is_empty()).then_some(Ok(programs));
        };
        let mut now = first.to_vec();
        for program in &mut now {
            for [old, new] in &mut program.levels {
                new.clone_from(old);
            }
        }
        for Changed {
            title, compared, ..
        } in &self.changes
        {
            let next = compared.map(|compared| &compared.programs);
            let fits = next.is_some_and(|next| {
                next.len() == now.len()
                    && now.iter().zip(next).all(|(now, next)| {
                        let mut levels = now.levels.iter().zip(&next.levels);
                        now.name == next.name && levels.all(|(now, next)| now[1] == next[0])
                    })
            });
            let Some(next) = next.filter(|_| fits) else {
                return Some(Err(format!(
                    "The numbers of {title} do not begin where those before it end, so nothing \
                     can be said about all changes together."
                )));
            };
            for (now, next) in now.iter_mut().zip(next) {
                for (now, next) in now.levels.iter_mut().zip(&next.levels) {
                    now[1].clone_from(&next[1]);
                }
            }
        }
        Some(Ok(now))
    }

    /// The means of the changes by these at both levels, new divided by old. Each change was
    /// compared with the rules right before it, and geometric means can be multiplied.
    fn means(&self, by: &[ChangedBy]) -> [Option<LevelRatios>; 2] {
        [0, 1].map(|level| {
            let nothing = LevelRatios {
                cycles: 1.0,
                bytes: 1.0,
            };
            let mut changes = self.changes.iter().filter(|one| by.contains(&one.by));
            changes.try_fold(nothing, |all, one| {
                let one = mean(one.compared?, level)?;
                Some(LevelRatios {
                    cycles: all.cycles * one.cycles,
                    bytes: all.bytes * one.bytes,
                })
            })
        })
    }

    fn head(&self, f: &mut Formatter) -> fmt::Result {
        let Optimizes { isa, run, from, .. } = self.start;
        for (line, program) in &self.wrong_results {
            writeln!(
                f,
                "WRONG RESULT: {program}. All rules are proved, so the tool has a mistake. See line \
                 {} of the log.",
                line + 1
            )?;
        }
        if self.is_contradicted {
            writeln!(
                f,
                "THE RESULT DOES NOT COUNT, because two answers about a rule contradict each other."
            )?;
        }
        writeln!(
            f,
            "The optimization {} of the run {run}, for {isa}.",
            self.name
        )?;
        if let Some(from) = from {
            writeln!(
                f,
                "It started with the rules that the optimization {from} had accepted, so its result \
                 does not count in comparisons. The start below is with these rules."
            )?;
        }
        writeln!(f, "{}.", self.start.about_shares())?;
        if let Some(again) = &self.start.searched_again {
            writeln!(
                f,
                "{}. The reason: {}. The old rule was proved with {}, and is refused with {}. An \
                 earlier \"proved\" in the log of the run from another version than the second one \
                 does not count for the old rule.",
                again.summary(run),
                again.reason,
                again.old_prover,
                again.prover
            )?;
        }
        match self.end {
            End::Unknown | End::Finished if self.note.is_some() && self.report.is_some() => {
                writeln!(
                    f,
                    "The orchestrator has ended it, and the final report is written."
                )?;
            }
            End::Finished => writeln!(f, "It has ended.")?,
            End::Budget => writeln!(f, "The budget is used up, so it stopped.")?,
            End::Stopped(reason) => writeln!(f, "It was stopped, and can go on: {reason}")?,
            End::Unknown => writeln!(f, "The log does not say that it has ended or stopped.")?,
        }
        if let Some((folder, is_old)) = &self.written {
            let folder = folder.display();
            match is_old {
                true => writeln!(
                    f,
                    "{folder} has its rules with their proofs from before the last change, and not \
                     those of now."
                )?,
                false => writeln!(f, "Its rules are in {folder}, with their proofs.")?,
            }
            if self.is_incomplete {
                writeln!(
                    f,
                    "They are INCOMPLETE. {INCOMPLETE} there says what is missing."
                )?;
            }
        }
        writeln!(
            f,
            "Time from the first to the last line, with all stops: {}. Commit of the tool: {}.",
            minutes(self.milliseconds),
            match &self.commit {
                Some(commit) => commit.to_string(),
                None => NOT_IN_LOG.into(),
            }
        )?;
        if !self.start.not_checked.is_empty() {
            list(f, "Not checked before the start:", &self.start.not_checked)?;
        }
        if !self.start.left_out.is_empty() {
            let title = "Programs that cannot be measured on this ISA";
            some(f, title, self.start.left_out.clone())?;
        }
        Ok(())
    }

    fn results(&self, f: &mut Formatter) -> fmt::Result {
        writeln!(f, "\n## Programs\n")?;
        let programs = match self.programs() {
            None => {
                return writeln!(
                    f,
                    "The numbers are {NOT_IN_LOG}, because it has no comparison with the rules of \
                     the start."
                );
            }
            Some(Err(why)) => return writeln!(f, "{why}"),
            Some(Ok(programs)) => programs,
        };
        let both = [ChangedBy::Tool, ChangedBy::Agent];
        let all: &[(&str, &[ChangedBy])] = &[
            ("from the start to the end", &both),
            (
                "only the removals by the tool before the agents began",
                &both[..1],
            ),
            ("only the changes by agents", &both[1..]),
        ];
        // Without removals, all three would say the same.
        let shown = if self.start.tries_start_rules { 3 } else { 1 };
        for (what, by) in &all[..shown] {
            writeln!(f, "Geometric means over the groups, {what}:")?;
            for (level, mean) in ["-O2", "-Os"].iter().zip(self.means(by)) {
                writeln!(f, "- {level}: {}", change(mean))?;
            }
        }
        writeln!(
            f,
            "\n| Program | Cycles at -O2 | Bytes at -O2 | Cycles at -Os | Bytes at -Os |\n\
             |---|---|---|---|---|"
        )?;
        for ComparedProgram { name, levels, .. } in &programs {
            write!(f, "| {name} |")?;
            for level in levels {
                let [old, new] = level.each_ref().map(numbers);
                for number in [0, 1] {
                    let [old, new] = [&old, &new].map(|one| match one {
                        Ok(numbers) => numbers[number].to_string(),
                        Err(problem) => problem.clone(),
                    });
                    write!(f, " {old} -> {new} |")?;
                }
            }
            writeln!(f)?;
        }
        Ok(())
    }

    /// What the tool tried before the agents began. Only the last try of an operation counts,
    /// because those before it were about other rules.
    fn start_rules(&self, f: &mut Formatter) -> fmt::Result {
        writeln!(f, "\n## Rules of the start\n")?;
        if !self.start.tries_start_rules {
            return writeln!(f, "The tool did not try to remove any.");
        }
        if !self.are_all_tried {
            writeln!(
                f,
                "The tool has not tried all of them, or the log ends before."
            )?;
        }
        let mut last = BTreeMap::new();
        for (line, tried) in &self.tried_without {
            last.insert(&tried.entries, (*line, *tried));
        }
        let mut last: Vec<_> = last.into_values().collect();
        last.sort_by_key(|(line, _)| *line);
        let (removed, kept): (Vec<_>, Vec<_>) = last
            .into_iter()
            .partition(|(line, _)| self.removed.contains(line));
        let describe = |(line, tried): &(u64, &TriedWithout)| {
            let compared = match &tried.result {
                WithoutRules::Measured(Measurement::Compared(compared)) => Some(&**compared),
                _ => None,
            };
            let means = compared.map(|compared| {
                let [speed, size] = [0, 1].map(|level| change(mean(compared, level)));
                format!(" Without them, -O2: {speed}. -Os: {size}.")
            });
            let uncovered = match &tried.uncovered[..] {
                [] => String::new(),
                all => format!(
                    " These have no rule without them either: {}.",
                    all.join(", ")
                ),
            };
            format!(
                "{} (rules {}), line {}.{}{uncovered}",
                tried.entries.join(", "),
                tried.rules.join(", "),
                line + 1,
                means.unwrap_or_default()
            )
        };
        let title = "Removed by the tool, in this order";
        some(f, title, removed.iter().map(describe).collect())?;
        let kept = kept.iter().map(|one| {
            let why = why_rules_stay(one.1);
            let why = why.unwrap_or("both means get better, but nothing was decided yet".into());
            format!("{} The reason: {why}.", describe(one))
        });
        some(f, "Tried and not removed", kept.collect())
    }

    fn submissions(&self, f: &mut Formatter) -> fmt::Result {
        writeln!(f, "\n## Submissions\n")?;
        let accepted = self.accepted.iter().map(|call| {
            let one = &self.submissions[call];
            let means = [0, 1].map(|level| change(one.mean(level)));
            format!("{}. -O2: {}. -Os: {}", one.line(*call), means[0], means[1])
        });
        some(f, "Accepted", accepted.collect())?;
        let of = |wanted: Fate| -> Vec<_> {
            let all = self.submissions.iter();
            let all = all.filter(|(_, one)| one.fate() == wanted);
            all.map(|(call, one)| format!("{}: {}", one.line(*call), one.why()))
                .collect()
        };
        some(f, "Refused", of(Fate::Refused))?;
        some(f, "Not accepted before their round ended", of(Fate::Over))?;
        some(f, "Waiting", of(Fate::Waiting))?;
        let calls = self.not_submitted.iter();
        let calls = calls.map(|(reason, count)| format!("{reason}: {count}"));
        some(
            f,
            "Reasons why calls of the tool became no submission",
            calls.collect(),
        )
    }

    fn left(&self, f: &mut Formatter) -> fmt::Result {
        writeln!(f, "\n## What is left\n")?;
        let waiting = self.submissions.values();
        let waiting = waiting.filter(|one| one.fate() == Fate::Waiting).count();
        writeln!(f, "Waiting submissions: {waiting}.")?;
        let places = self.agents.iter().map(|(_, place, _)| *place);
        let open: BTreeSet<_> = places
            .filter(|place| !self.ended.contains_key(place))
            .map(|place| format!("{} (round {})", self.work(place), place.0 + 1))
            .collect();
        some(
            f,
            "Work whose end is not in the log",
            open.into_iter().collect(),
        )?;
        if self.report.is_none() {
            writeln!(f, "Nobody has written the final report.")?;
        }
        Ok(())
    }

    fn areas(&self, f: &mut Formatter) -> fmt::Result {
        writeln!(f, "\n## Areas\n")?;
        if !self.start.has_areas {
            return writeln!(f, "The areas were off.");
        }
        let all = || self.submissions.iter();
        let refused = |by| all().filter(|(_, one)| one.outside == Some(by)).count();
        let is_allowed = |call: u64| {
            self.asked.iter().any(|asked| {
                matches!(asked.about, Asked::RefusedIdea { submission } if *submission == call)
                    && matches!(asked.answered, Some((_, true)))
            })
        };
        let outside = all().filter(|(_, one)| one.outside.is_some());
        let allowed = outside.clone().filter(|(call, _)| is_allowed(**call));
        writeln!(
            f,
            "Submissions outside of the area: {} because of a list, {} because the orchestrator had \
             refused the idea. After an agent asked, the orchestrator overruled this for {}.",
            refused(By::List),
            refused(By::Orchestrator),
            allowed.count()
        )?;
        let given_up: BTreeSet<_> = outside
            .filter(|(call, one)| {
                let is_later = |(other, two): (&u64, &Submission)| {
                    other > call && (two.owner, two.note) == (one.owner, one.note)
                };
                !one.is_accepted && !is_allowed(**call) && !all().any(is_later)
            })
            .map(|(_, one)| (one.owner, one.note))
            .collect();
        writeln!(
            f,
            "Ideas given up after that, so that no submission with the same note followed: {}.",
            given_up.len()
        )?;
        let mut decided: BTreeMap<_, [usize; 2]> = BTreeMap::new();
        for (about, is_allowed) in self.decided.values() {
            decided.entry(about).or_default()[usize::from(!is_allowed)] += 1;
        }
        let is_open = |number: &&u64| !self.decided.contains_key(number);
        let open = self.shown.iter().filter(is_open).count();
        let decided = decided.iter();
        let decided = decided.map(|(about, [yes, no])| format!("{about}: {yes} yes, {no} no"));
        some(
            f,
            "Decisions of the orchestrator, by the kind of the question",
            decided.collect(),
        )?;
        writeln!(
            f,
            "Questions that the orchestrator saw and did not answer, also because no answer was \
             needed any more: {open}."
        )?;
        let waited = all().map(|(_, one)| one.waited).sum();
        writeln!(
            f,
            "Time that submissions waited for the orchestrator, together and without the stops of \
             the program: {}.",
            minutes(waited)
        )?;
        // Each accepted change compares all submissions that wait again, and nothing limits this.
        let (comparisons, milliseconds) = self.comparisons;
        writeln!(
            f,
            "Comparisons of costs by the server: {comparisons}, {} together.",
            minutes(milliseconds)
        )?;
        let answered = self.asked.iter().filter_map(|asked| asked.answered);
        writeln!(
            f,
            "Questions that agents asked by themselves: {}, with an answer: {}, after {} together.",
            self.asked.len(),
            answered.clone().count(),
            minutes(answered.map(|(waited, _)| waited).sum())
        )?;
        let large = self.asked.iter();
        let large = large.filter(|asked| matches!(asked.about, Asked::AreaTooLarge));
        let complaints = self.reports.iter();
        let complaints = complaints.filter(|(_, kind, _)| *kind == ReportKind::Areas);
        writeln!(
            f,
            "Questions that say that an area is too large: {}. Reports below that complain about \
             areas: {}.",
            large.count(),
            complaints.count()
        )?;
        let leaders = || {
            let agents = self.agents.iter();
            agents.filter(|(_, place, _)| self.leads(*place))
        };
        let deciding = || leaders().filter_map(|(name, ..)| self.deciding.get(name));
        let answers: usize = deciding().map(|one| one.answers).sum();
        writeln!(
            f,
            "Tokens of the orchestrator for everything that it did: {}. For its {answers} answers \
             that call `decide`, with the conversation that they read from the cache: {}.",
            self.spent(leaders()),
            match answers == 0 && !self.decided.is_empty() {
                true => NOT_IN_LOG.into(),
                false => self.weighted(leaders(), |name| {
                    self.deciding
                        .get(name)
                        .map(|one| one.tokens)
                        .unwrap_or_default()
                }),
            }
        )?;
        let edits = self.accepted.iter();
        let edits = edits.map(|call| self.submissions[call].areas);
        // An edit always has a decision, so without any, an old log does not say it.
        let needed = match edits.clone().any(<[_]>::is_empty) || self.accepted.is_empty() {
            true => NOT_IN_LOG.to_owned(),
            false => {
                let needed = edits.flatten().filter(|decision| {
                    let needed = [Allowed::Needed, Allowed::NeededButDenied];
                    matches!(decision, Decision::InScope(why) if needed.contains(why))
                });
                needed.count().to_string()
            }
        };
        writeln!(
            f,
            "Edits of accepted submissions that were allowed only because a rule in scope needed \
             them: {needed}."
        )
    }

    fn tokens(&self, f: &mut Formatter) -> fmt::Result {
        writeln!(f, "\n## Tokens\n")?;
        writeln!(f, "Together: {}.", self.spent(self.agents.iter()))?;
        writeln!(f, "{}", kinds(self.progress.tokens(|_| true)))?;
        if self.progress.uncertain_ends > 0 {
            writeln!(f, "{}.", uncertain_ends(self.progress.uncertain_ends))?;
        }
        let agents = self.agents.iter().map(|agent| {
            let (name, place, _) = *agent;
            let last = self.agents.iter().rfind(|(_, other, _)| *other == place);
            // The reason in the log is about the place, so it belongs to its last agent.
            let end = match last.is_some_and(|(last, ..)| *last == name) {
                true => self.ended.get(&place).copied(),
                false => Some("Another agent went on with its work."),
            };
            format!(
                "{name}, {} (round {}): {}. {}",
                self.work(place),
                place.0 + 1,
                self.spent([agent].into_iter()),
                end.unwrap_or("Its end is not in the log.")
            )
        });
        some(f, "Agents, and why their work ended", agents.collect())?;
        let troubles = self.troubles.iter().map(|(place, troubles)| {
            let counts = troubles.iter().zip(TROUBLES);
            let counts = counts.map(|(agents, what)| format!("{what}: {}", agents.len()));
            let counts: Vec<_> = counts.collect();
            let (work, round) = (self.work(*place), place.0 + 1);
            format!("{work} (round {round}): {}", counts.join(", "))
        });
        some(
            f,
            "Places with agents that stopped before their work was done. How many of them did \
             what, and one can count several times",
            troubles.collect(),
        )
    }

    fn reports(&self, f: &mut Formatter) -> fmt::Result {
        writeln!(f, "\n## Reports of agents\n")?;
        if self.reports.is_empty() {
            writeln!(f, "None.")?;
        }
        for (agent, kind, text) in &self.reports {
            writeln!(f, "{agent}, {}:\n{}\n", word(kind), quoted(text))?;
        }
        if let Some(note) = self.note {
            writeln!(f, "\n## Last note of the orchestrator\n\n{}", quoted(note))?;
        }
        if let Some(report) = self.report {
            writeln!(f, "\n## Final report of an agent\n\n{}", quoted(report))?;
        }
        Ok(())
    }

    /// What the agents of this place do.
    fn work(&self, place: (usize, usize)) -> &str {
        let added = self.progress.added(place);
        added.map_or(NOT_IN_LOG, |added| &added.text)
    }

    /// Whether this is the place of the orchestrator, the only other one that no round counts.
    fn leads(&self, place: (usize, usize)) -> bool {
        let added = self.progress.added(place);
        added.is_some_and(|added| added.is_outside && !added.is_report)
    }

    /// The weighted tokens of these agents.
    fn spent<'b>(&self, agents: impl Iterator<Item = &'b (&'a str, (usize, usize), bool)>) -> String
    where
        'a: 'b,
    {
        self.weighted(agents, |name| self.progress.agent(name).count.total)
    }

    /// The same for only these tokens of each agent.
    fn weighted<'b>(
        &self,
        agents: impl Iterator<Item = &'b (&'a str, (usize, usize), bool)>,
        tokens: impl Fn(&str) -> Tokens,
    ) -> String
    where
        'a: 'b,
    {
        let (mut sum, mut missing, mut count) = (0.0, 0, 0);
        for (name, _, has_tokens) in agents {
            count += 1;
            missing += usize::from(!has_tokens);
            sum += self.weights.map_or(0.0, |weights| weights.of(tokens(name)));
        }
        match missing {
            _ if self.weights.is_none() || missing == count => NOT_IN_LOG.into(),
            0 => format!("{sum:.0} weighted tokens"),
            _ => format!(
                "{sum:.0} weighted tokens, without {missing} agents whose tokens are {NOT_IN_LOG}"
            ),
        }
    }
}

impl Display for OptimizationReport<'_> {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        self.head(f)?;
        self.results(f)?;
        self.start_rules(f)?;
        self.submissions(f)?;
        self.left(f)?;
        self.areas(f)?;
        self.tokens(f)?;
        self.reports(f)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Fate {
    Accepted,
    Refused,
    /// It was still possible when its round ended.
    Over,
    Waiting,
}

impl<'a> Submission<'a> {
    fn fate(&self) -> Fate {
        match self.state {
            _ if self.is_accepted => Fate::Accepted,
            State::Refused { .. } => Fate::Refused,
            _ if self.is_over => Fate::Over,
            _ => Fate::Waiting,
        }
    }

    /// It does not wait for the orchestrator any more.
    fn go_on(&mut self, now: u64) {
        if let Some(since) = self.waits_since.take() {
            self.waited += now.saturating_sub(since);
        }
    }

    fn compared(&self) -> Option<&'a ComparedRules> {
        match self.measured? {
            Measurement::Compared(compared) => Some(compared),
            Measurement::NotBuilt | Measurement::ToolFailed { .. } => None,
        }
    }

    fn mean(&self, level: usize) -> Option<LevelRatios> {
        mean(self.compared()?, level)
    }

    fn title(&self) -> String {
        let from = match self.owner == self.author {
            true => String::new(),
            false => format!(", first of {}", self.author),
        };
        format!("submission {} of {}{from}", self.number, self.owner)
    }

    /// The line has its rules.
    fn line(&self, call: u64) -> String {
        format!("{}, `{}`, line {}", self.title(), self.note, call + 1)
    }

    /// Why it is not accepted, or how far it is.
    fn why(&self) -> String {
        let state = match (self.state, self.measured) {
            (State::Refused { refused, why, .. }, _) => {
                let reasons: Vec<_> = refused.iter().map(word).collect();
                return format!("{} ({})", why.join(" "), reasons.join(", "));
            }
            (State::Checking | State::Checked { .. }, _) => "in the checks",
            (State::Asking { .. }, _) => "waits for the orchestrator",
            (State::Waiting { held, .. }, _) if *held == Some(Held::Questions) => {
                "waits without a proof, until fewer questions are open"
            }
            (State::Waiting { held, .. }, _) if held.is_some() => {
                "waits without a proof, because the tool had a problem when it looked again"
            }
            (State::Waiting { .. }, _) => "waits without a proof, because of its costs",
            (State::Proving, _) => "in the proof",
            (State::Proved { .. }, None) => "proved, without a measurement",
            (State::Proved { .. }, Some(Measurement::Compared(_))) => "proved and measured",
            (State::Proved { .. }, Some(Measurement::NotBuilt)) => {
                "proved, but LLVM could not be built with it"
            }
            (State::Proved { .. }, Some(Measurement::ToolFailed { .. })) => {
                "proved, but the tool failed in the measurement"
            }
        };
        let means = self.compared().map(|_| {
            let [speed, size] = [0, 1].map(|level| change(self.mean(level)));
            format!(". -O2: {speed}. -Os: {size}")
        });
        let why = self
            .not_accepted
            .map(|why| format!(". `accept` said: {why}"));
        [Some(state.into()), means, why]
            .into_iter()
            .flatten()
            .collect()
    }
}

/// If one of its rules fits the list of another area, this is because of the list.
fn refused_by(decisions: &[Decision]) -> By {
    let is_list = |decision: &Decision| {
        matches!(
            decision,
            Decision::Refused(Refused::OtherArea(_))
                | Decision::IfNeeded(Some(Refused::OtherArea(_)))
        )
    };
    match decisions.iter().any(is_list) {
        true => By::List,
        false => By::Orchestrator,
    }
}

/// As the answers for the orchestrator name it.
fn word_of(about: &Asked) -> &'static str {
    match about {
        Asked::RefusedIdea { .. } => "refused_idea",
        Asked::AreaTooLarge => "area_too_large",
    }
}

/// Of all groups, at the level with this index.
fn mean(compared: &ComparedRules, level: usize) -> Option<LevelRatios> {
    compared.totals[level].as_ref()?.all
}

/// The cycles and the bytes, or what went wrong.
fn numbers(result: &ProgramResult) -> Result<[u64; 2], String> {
    match result {
        ProgramResult::Numbers { cycles, bytes, .. } => Ok([*cycles, *bytes]),
        ProgramResult::Failed { problem, .. } => Err(word(problem)),
    }
}

fn change(ratios: Option<LevelRatios>) -> String {
    let percent = |ratio: f64| format!("{:+.2} %", (ratio - 1.0) * 100.0);
    match ratios {
        None => "no mean, because a program failed or no group has one".into(),
        Some(LevelRatios { cycles, bytes }) => {
            format!("cycles {}, bytes {}", percent(cycles), percent(bytes))
        }
    }
}

fn minutes(milliseconds: u64) -> String {
    format!("{:.1} minutes", milliseconds as f64 / 60_000.0)
}

/// So that no line of an agent looks like one of the report.
fn quoted(text: &str) -> String {
    let lines: Vec<_> = text.lines().map(|line| format!("> {line}")).collect();
    lines.join("\n")
}

/// The list with its length, also if it is empty.
fn some(f: &mut Formatter, title: &str, lines: Vec<String>) -> fmt::Result {
    match lines.is_empty() {
        true => writeln!(f, "{title}: none."),
        false => list(f, &format!("{title} ({}):", lines.len()), &lines),
    }
}

#[cfg(test)]
mod tests;
