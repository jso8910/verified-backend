//! The log of a run: one line of JSON for each event, in one file.
//!
//! It is also the only state of a run on disk. A change of the rules is one line,
//! so it is there completely or not at all, whenever the program is killed.
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    iter::Sum,
    ops::Add,
    path::Path,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use programs::measure::LEVELS;
use proofs::Origin;
use prover::{Method, Times};
use rules::{Rule, test::About};
use search::{Compared, Found, Versions};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::{
    areas::{Area, Decision, Part},
    proved::{Change, NotProved},
    tools::{Call, Note, RuleWarning},
    worthwhile::ComparedSides,
};

/// The name of the file in the folder of a run.
pub const FILE: &str = "log.jsonl";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Line {
    /// Counts from 0. A call is known by the number of its line.
    pub number: u64,
    /// Since 1970.
    pub milliseconds: u64,
    pub event: Event,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Event {
    Started {
        isa: String,
        proof_seconds: f64,
        /// For each question to the solver about the work list.
        question_seconds: f64,
        /// What gives all answers about rules until the next such line, because one program
        /// writes all of them. Only the search says it again, for its saved result. `None`
        /// in an old log.
        #[serde(default)]
        prover: Option<Versions>,
    },
    /// The first line of an optimization, instead of [`Self::Started`].
    Optimizes(Box<Optimizes>),
    /// Only in an optimization.
    Optimization(OptimizationEvent),
    /// The program started again, and proved all rules again.
    Continued {
        proof_seconds: f64,
        question_seconds: f64,
        /// As in [`Self::Started`], also for the answers in this line.
        #[serde(default)]
        prover: Option<Versions>,
        #[serde(flatten)]
        questions: Questions,
    },
    /// From now on, the agent works on exactly these entries of the work list.
    Assigned {
        agent: String,
        entries: Vec<String>,
    },
    Called {
        agent: String,
        call: Call,
    },
    /// A call that is not one of a tool.
    Malformed {
        agent: String,
        tool: String,
        /// JSON as text, because an agent can nest it deeper than a line may be nested.
        arguments: String,
        /// What the agent got.
        error: String,
        refused: BTreeSet<Reason>,
    },
    /// A call that is over one of the limits of the run. Its text is not here, because it
    /// could be huge.
    Refused {
        agent: String,
        tool: String,
        /// What the agent got.
        error: String,
        refused: BTreeSet<Reason>,
        limit: Limit,
    },
    /// The search for rules without an LLM is complete, and its result is saved beside the
    /// log. Its rules get the number of this line.
    Searched(Searched),
    /// The rules of the search are proved again, and the ones that the compiler can use
    /// together are chosen. They are in the next [`Self::Changed`].
    SearchChecked(SearchChecked),
    /// The run had ended, and a later part of it has better rules from a new search without an
    /// LLM (Q607). Its rules get the number of this line, and the next [`Self::Changed`] has
    /// them. Without that line, nothing has happened. After it, no agent can change anything.
    BetterRules(Box<BetterRules>),
    /// All rules are proved again, because the run is about to end, or stops before that.
    ProvedAgain(Questions),
    /// The rules changed. Only [`crate::proved`] writes this.
    Changed(Change),
    /// The prover or the random tester has a mistake: they contradict each other, or an
    /// answer from before. The run never continues after this. All that is known at this
    /// moment is in one line, so that a stop of the program cannot lose a part of it. An
    /// old log can have several lines, each with only one.
    Contradicted(#[serde(deserialize_with = "one_or_all")] Vec<Contradiction>),
    /// All rules are proved again, and these files are about to be written to the folder of
    /// finished runs: the rules with their proofs, and perhaps what is missing. Later files
    /// can replace them if the run goes on, or if the program is killed before the run has
    /// ended. Only files that such a line names are ever replaced, and no others.
    Writing {
        files: emit::Files,
    },
    /// All rules are proved again, and are about to be written to the folder of finished
    /// runs. From here on, they do not change any more, even if the program is killed
    /// before the next line. Only if they cannot be written, another change can follow.
    Ending,
    /// The rules are in the folder of finished runs, and do not change any more.
    Finished,
    Answered {
        /// The line of the call.
        call: u64,
        /// What the agent got.
        answer: Result<Value, String>,
        milliseconds: u64,
        #[serde(flatten)]
        questions: Questions,
        /// Why the rules did not change. Empty if they did, and for a tool that never
        /// changes them.
        refused: BTreeSet<Reason>,
        /// If the call is over a limit that only its rules show, also of `check`.
        limit: Option<Limit>,
    },
    /// The warnings that no tool shows: they say that a rule is never used, but without it, the
    /// work list would be worse. Each was checked when it was new, so another change can make
    /// this outdated. It replaces the last such line, and comes just before the change of the
    /// rules. An older log has none, and then all warnings are shown.
    NeededRules {
        warnings: Vec<RuleWarning>,
    },
    /// Why `compile` did not work, although the agent did nothing wrong. No tool shows it,
    /// because it can have paths of this computer. The agent only hears that it is so.
    CompilerFailed {
        /// The line of the call. None for what happens before the agents start or after
        /// the end.
        call: Option<u64>,
        why: String,
        /// The sample program that did something else than it should, if that is what
        /// happened. The run stops then, and can continue later.
        wrong_program: Option<String>,
    },
    /// `compile` worked, but somebody should look at this after the run. No tool shows it.
    CompilerNoted {
        /// The line of the call. None for what happens before the agents start.
        call: Option<u64>,
        note: CompilerNote,
    },
    /// Only the program that starts the agents writes and reads this. No tool shows it.
    Runner(RunnerEvent),
}

impl Event {
    /// What the prover was asked, if this line has it.
    pub fn questions(&self) -> Option<&Questions> {
        match self {
            Self::Continued { questions, .. }
            | Self::ProvedAgain(questions)
            | Self::SearchChecked(SearchChecked { questions, .. })
            | Self::Answered { questions, .. }
            | Self::Optimization(OptimizationEvent::Moved { questions, .. }) => Some(questions),
            Self::Optimizes(start) => Some(&start.questions),
            Self::BetterRules(better) => Some(&better.questions),
            _ => None,
        }
    }
}

/// What an optimization starts from. One line has all of it, so that it has started completely
/// or not at all.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Optimizes {
    pub isa: String,
    /// The finished run of the selection harness.
    pub run: String,
    /// The stopped optimization of the same run whose accepted rules this one starts with.
    /// **Then it does not count in comparisons.**
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    pub proof_seconds: f64,
    pub question_seconds: f64,
    pub prover: Versions,
    /// Everything that can change a measurement, by its name. The optimization does not
    /// continue with another one.
    pub versions: BTreeMap<String, String>,
    pub has_areas: bool,
    /// The rules of the run, or those of `from`. All of them have the number of this line, which
    /// no call has.
    pub rules: Vec<StartRule>,
    /// The steps that must prove some of them again, as in [`Change`].
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub steps: BTreeMap<String, String>,
    /// The programs that every submission is measured with, by group and name. All of them
    /// passed with these rules. `None` if this optimization measures nothing.
    #[serde(default)]
    pub programs: Option<Vec<String>>,
    /// What each of them needs with these rules, at `-O2` and `-Os`.
    #[serde(default)]
    pub numbers: Vec<[ProgramResult; 2]>,
    /// Why other programs cannot be measured on this ISA.
    #[serde(default)]
    pub left_out: Vec<String>,
    /// What nobody has checked before the start, although it is needed.
    pub not_checked: Vec<String>,
    /// If a rule of the run is not in `rules`, because the prover refuses it now and a search
    /// found another one (Q569). Also if `from` has done this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub searched_again: Option<SearchedAgain>,
    /// Whether the tool looks for rules of the start that make the programs worse, before the
    /// agents begin. Logs from before it could do this do not say it, so these never do.
    #[serde(default)]
    pub tries_start_rules: bool,
    /// Whether agents and the orchestrator see which share of the cycles each rule takes, and in
    /// how many places it is used, see [`crate::Options::shows_shares`]. Logs from before this line said it never show them.
    #[serde(default)]
    pub shows_shares: bool,
    #[serde(flatten)]
    pub questions: Questions,
}

impl Optimizes {
    /// One sentence about [`Self::shows_shares`] for people, without its end.
    pub fn about_shares(&self) -> &'static str {
        match self.shows_shares {
            true => {
                "Agents and the orchestrator had `time_shares` and the shares and numbers of uses \
                 in `list_rules` (`--with-shares`)"
            }
            false => {
                "Nobody had `time_shares` or the shares and numbers of uses in `list_rules`, \
                 because it started without `--with-shares`"
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartRule {
    pub text: String,
    /// The line in the log of the run where it was submitted or found, or in the log of
    /// `optimization`.
    pub line: u64,
    /// The optimization of the run in which an agent wrote it, or whose start found it
    /// ([`SearchedAgain`]). `None` if it is a rule of the run itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub optimization: Option<String>,
}

/// The one rule of a run that another version of the prover refuses, and the rule that a
/// search without an LLM found for the same pattern. What the log of the run says about the old
/// rule counts less then, see [`crate::answers::Answers::without_refused`]: in an optimization
/// whose start did this, or in the run itself if a later part of it did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchedAgain {
    /// Whose start did this, or the later part of the run. It is not the optimization with this
    /// log if that started from another one.
    pub optimization: String,
    pub old_name: String,
    pub old: StartRule,
    /// An example for which the old rule is wrong, from the prover.
    pub reason: String,
    /// What proved the old rule last, and what refuses it. No "proved" of the run about the old
    /// rule from before that counts any more, except one from `prover`.
    pub old_prover: Versions,
    pub prover: Versions,
    /// How many lines the log of the run had then.
    pub lines_of_run: u64,
    pub new_name: String,
    /// The text of the new rule, which is proved like all others.
    pub new: String,
}

impl SearchedAgain {
    /// For people. `run` is the run of the optimization.
    pub fn summary(&self, run: &str) -> String {
        let origin = Origin::Search(format!("{run}/{}", self.optimization));
        format!(
            "One rule of the run was replaced before the start: the prover refuses `{}` now, and a \
             search without an LLM found `{}` instead. Its origin is `{origin}`",
            self.old_name, self.new_name
        )
    }
}

/// A later part of a finished run, see [`Event::BetterRules`].
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BetterRules {
    /// The origin of the new rules is `search:RUN/PART`.
    pub part: String,
    /// The finished run with only a search that has found them.
    pub search: String,
    /// A hash of its log.
    pub search_log: String,
    pub proof_seconds: f64,
    pub question_seconds: f64,
    /// What gives all answers from here on, as in [`Event::Started`].
    pub prover: Versions,
    pub replaced: Vec<BetterRule>,
    /// Another rule that the prover refuses now, and the one that the run has instead (Q623).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub searched_again: Option<SearchedAgain>,
    /// The warnings about rules that the compiler never uses any more, although it did before.
    pub never_used: Vec<String>,
    /// About all rules that the run has afterwards.
    #[serde(flatten)]
    pub questions: Questions,
}

impl BetterRules {
    /// The name of each old rule, and the text of what the run has instead.
    pub fn changes(&self) -> impl Iterator<Item = (&String, &String)> {
        let again = self.searched_again.iter();
        let again = again.map(|again| (&again.old_name, &again.new));
        again.chain(self.replaced.iter().map(|one| (&one.old_name, &one.new)))
    }
}

/// One rule that was replaced, and the better one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BetterRule {
    pub old_name: String,
    pub old: String,
    /// The line of this log that the old rule is from.
    pub old_line: u64,
    /// Several old rules can have the same new one.
    pub new_name: String,
    pub new: String,
    /// The costs of both, for people: first those of the new rule.
    pub costs: String,
}

/// What happens in an optimization. A submission is known by the line of its call, because
/// its number is only one of its agent.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OptimizationEvent {
    /// Before any agent began, the tool tried the rules without those of one operation. If it
    /// removes them, an [`Event::Changed`] names this line. Which ones it removes always follows
    /// from these lines.
    TriedWithout(Box<TriedWithout>),
    /// No rules of another operation have to go, so the agents can begin.
    StartRulesTried,
    AreasSet {
        areas: Vec<Area>,
    },
    /// The agent with this name works now.
    Began {
        agent: String,
        /// `None` for the orchestrator.
        area: Option<String>,
        /// The lines of the submissions that it gets from agents of earlier rounds. They get the
        /// numbers from 1 on.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        ideas: Vec<u64>,
    },
    /// The new agent begins, with the area, the notes and the submissions of the old one,
    /// which keep their numbers.
    TookOver {
        old: String,
        new: String,
    },
    /// The process of this agent has stopped. The answers to its calls before this line arrive
    /// nowhere, so they tell the agent nothing.
    ProcessStopped {
        agent: String,
        /// The agent had nothing more to do, so it has read the refusal to end the run.
        #[serde(default)]
        by_itself: bool,
    },
    RoundEnded {
        by: RoundEndedBy,
    },
    /// The orchestrator wants an agent for a new area. The runner adds a place for it, also if
    /// it stopped in between.
    AgentWanted {
        area: Area,
        /// The weighted tokens of all agents of the area together.
        limit: u64,
    },
    /// The orchestrator wants to end the run early. The tool refuses this once, and names what is
    /// left (Q647).
    EndRefused {
        agent: String,
    },
    /// The orchestrator says that no more agents come.
    RunEnded {
        /// For the agent that writes the final report.
        note: String,
    },
    /// This agent writes the final report. Another one can take over from it.
    ReportBegan {
        agent: String,
    },
    ReportWritten {
        agent: String,
        text: String,
    },
    NoteWritten {
        /// Its line has the text.
        call: u64,
        agent: String,
        name: String,
    },
    /// The submission has a number, and its checks begin. The call has its rules.
    Submitted {
        call: u64,
        agent: String,
        number: u64,
        /// The rules that it replaces or removes, as they were.
        replaced: Vec<Version>,
        /// As it was.
        note: Note,
    },
    /// A submission has another state.
    Moved {
        submission: u64,
        to: Progress,
        /// Who gets it now, if it became worthwhile after its round and is proved.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        heir: Option<Heir>,
        /// Which of its new rules outside of the area are allowed because another one needs
        /// them. None if that is as before.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        needed: Option<Vec<Needed>>,
        #[serde(flatten)]
        questions: Questions,
    },
    /// What a check of its costs took, only for the report. Submissions that wait are compared
    /// again after each change of the accepted rules.
    Compared {
        submission: u64,
        comparisons: usize,
        milliseconds: u64,
    },
    /// A proved submission was measured, or nobody can measure it.
    Measured {
        submission: u64,
        result: Measurement,
    },
    /// Its agent wants to accept it, but the rules or the areas have changed since its checks.
    /// So they come again, and the measurement too if the rules have changed. The rules only
    /// change during a call of `accept`, so an interrupted one leaves nothing to do but this.
    Renewed {
        submission: u64,
        has_new_rules: bool,
    },
    /// It has waited because of its costs and is proved now, with the rules at this line, and its
    /// agent has called `accept`. So it is measured (Q511).
    MeasurementWanted {
        submission: u64,
    },
    /// The answer to this call shows the newest result of a submission, and its agent may not
    /// know it yet. It only counts together with the line of the answer.
    Shown {
        call: u64,
        submission: u64,
    },
    /// The answer to this call says why a submission is not accepted. It only counts together
    /// with the line of the answer. For an accepted one, there is a change of the rules instead.
    NotAccepted {
        call: u64,
        submission: u64,
    },
    /// An agent asks the orchestrator something by itself.
    Asked {
        call: u64,
        agent: String,
        about: Asked,
        text: String,
    },
    /// The orchestrator answers a question.
    ///
    /// Other questions need no answer any more, and no line says so. A question about a rule
    /// ends with the next [`Self::Moved`] of its submission, and every question ends with the
    /// round.
    Decided {
        question: u64,
        about: DecidedAbout,
        is_allowed: bool,
        /// Only for people.
        reason: String,
    },
    /// The agent got all news up to this line.
    Heard {
        agent: String,
        line: u64,
        /// Of the questions that this line asked, it only got those up to this one. The others
        /// did not fit into the same answer.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        question: Option<u64>,
    },
}

/// A `combine` rule of a submission is worthwhile with this new rule of it, and not without.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Needed {
    pub rule: String,
    pub by: String,
}

/// The agent that gets a submission of an earlier round, and the number that it has there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Heir {
    pub agent: String,
    pub number: u64,
}

/// A rule at one moment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Version {
    pub name: String,
    pub number: u64,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoundEndedBy {
    Orchestrator,
    /// The program that runs the agents.
    Runner,
}

/// Which question of the log an answer is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DecidedAbout {
    /// A part of an edit, from [`Progress::Asking`].
    Rule {
        submission: u64,
        edit: usize,
        part: Part,
    },
    /// What an agent asked in this line, which is an [`OptimizationEvent::Asked`].
    Asked { line: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Asked {
    /// The submission was refused because of its area.
    RefusedIdea {
        submission: u64,
    },
    AreaTooLarge,
}

/// The state of a submission in the log.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Progress {
    /// Its checks begin, or begin again. No line has to say so: this follows from the others.
    Checking,
    /// It waits for the orchestrator, for these parts of its edits.
    Asking {
        parts: Vec<(usize, Part)>,
    },
    /// It passed all checks, but at least one of its rules is not worth a proof with the
    /// accepted rules, or nobody knows. **Nothing is proved.** It is looked at again whenever
    /// the accepted rules, the areas or the open questions change.
    Waiting {
        /// Those that are not cheaper. Empty if only `held` is the reason.
        costs: Vec<ComparedSides>,
        /// Why it could not go on when it was looked at again. It is not refused for that.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        held: Option<Held>,
    },
    /// Everything except the proofs is right.
    Checked {
        /// Whether both sides of each rule were compared.
        are_costs_compared: bool,
        /// Why the areas let each of its edits through. For an accepted submission, the last
        /// such line counts.
        #[serde(default)]
        areas: Vec<Decision>,
    },
    Proving,
    /// This says nothing after the program has started again: then it is proved again.
    Proved {
        /// What the agent sees, for each rule.
        rules: Value,
    },
    Refused {
        refused: BTreeSet<Reason>,
        /// What the agent sees.
        why: Vec<String>,
        rules: Value,
        /// If the areas refused it.
        areas: Option<Vec<Decision>>,
    },
}

/// Why a submission keeps waiting, apart from its costs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Held {
    /// The tool failed or had no answer, for this reason.
    Tool(String),
    /// The orchestrator would get too many questions.
    Questions,
}

/// The accepted rules without all rules of one operation that LLVM can replace.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TriedWithout {
    /// How often the accepted rules had changed.
    pub version: u64,
    /// The entries of the work list whose rules these are. Several can have the same ones.
    pub entries: Vec<String>,
    /// The names of the rules, in their order.
    pub rules: Vec<String>,
    /// The other entries that were covered, and are not without these rules. LLVM can replace
    /// all of them.
    pub uncovered: Vec<String>,
    pub result: WithoutRules,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WithoutRules {
    /// Nothing was measured, because the compiler would fail without these rules, for these
    /// reasons.
    Needed(Vec<String>),
    /// Never [`Measurement::NotBuilt`]. It is only [`Measurement::ToolFailed`] if there was a
    /// wrong result too.
    Measured(Measurement),
}

/// What the programs say about a submission.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Measurement {
    Compared(Box<ComparedRules>),
    /// LLVM could not be built with the new pseudo-instructions of the submission. The line
    /// `compiler_failed` before this says why.
    NotBuilt,
    /// A problem of the tool or of this computer. The line `compiler_failed` before this says
    /// which one. These are all programs that failed, because a wrong result must not get lost
    /// if another program has no result.
    ToolFailed {
        failures: Vec<ProgramFailure>,
    },
}

impl Measurement {
    /// See [`ComparedRules::wrong_results`].
    pub fn wrong_results(&self) -> Vec<String> {
        match self {
            Self::Compared(compared) => compared.wrong_results(),
            Self::ToolFailed { failures } => wrong_among(failures, SUBMISSION),
            Self::NotBuilt => vec![],
        }
    }
}

impl TriedWithout {
    /// See [`ComparedRules::wrong_results`]. Such rules stay.
    pub fn wrong_results(&self) -> Vec<String> {
        let rules = format!("without the rules of {}", self.entries.join(", "));
        match &self.result {
            WithoutRules::Measured(Measurement::Compared(compared)) => {
                wrong_among(&compared.failures(), &rules)
            }
            WithoutRules::Measured(Measurement::ToolFailed { failures }) => {
                wrong_among(failures, &rules)
            }
            WithoutRules::Measured(Measurement::NotBuilt) | WithoutRules::Needed(_) => vec![],
        }
    }
}

const SUBMISSION: &str = "with the submission";

/// `new` says which rules are new.
fn wrong_among(failures: &[ProgramFailure], new: &str) -> Vec<String> {
    let failures = failures.iter();
    let wrong = failures.filter(|failure| failure.problem == ProgramProblem::WrongResult);
    let wrong = wrong.map(|failure| {
        let rules = match failure.is_new {
            true => new,
            false => "with the accepted rules",
        };
        format!("{} at {} {rules}", failure.program, failure.level)
    });
    wrong.collect()
}

/// The accepted rules, and the same with the submission, on all programs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ComparedRules {
    /// How often the accepted rules had changed.
    pub version: u64,
    pub programs: Vec<ComparedProgram>,
    pub groups: Vec<ComparedGroup>,
    /// The geometric means at `-O2` and `-Os`. `None` if a program failed there.
    pub totals: [Option<MeanRatios>; 2],
    /// At `-O2`, at `-Os` and together.
    pub changed: [ChangedFiles; 3],
    /// Whether one of the two compilers has a register class that the final one would not
    /// have. See [`CompilerNote::UnneededClasses`].
    pub has_unneeded_classes: bool,
    /// The library functions that compile with the accepted rules, and not with the
    /// submission. `accept` refuses such a submission (Q439).
    pub broken_functions: Vec<BrokenFunction>,
    /// The library functions for which the compiler reaches its limit of combining steps with
    /// the submission, also if it does with the accepted rules. `accept` refuses it.
    #[serde(default)]
    pub limited_functions: Vec<BrokenFunction>,
    /// The rules whose share of the cycles changed most, if the submission makes the programs
    /// slower and the shares are wanted (Q646). The largest change comes first. `None` if they
    /// were not measured, and empty if no change is large enough to show.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed_shares: Option<Vec<ChangedShare>>,
    /// Only for people.
    pub notes: Vec<String>,
    /// How often a program ran, and how often a stored result was enough.
    pub ran: usize,
    pub stored: usize,
    pub milliseconds: MeasuringTimes,
}

/// The part of all cycles at `-O2` that come from the instructions of this rule. It is 0 if the
/// rule is not there.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChangedShare {
    pub rule: String,
    /// The submission has another rule with the same name.
    pub is_replaced: bool,
    pub accepted: f64,
    pub submission: f64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrokenFunction {
    pub name: String,
    /// It can have paths.
    pub why: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComparedProgram {
    pub name: String,
    /// The index in [`ComparedRules::groups`].
    pub group: Option<usize>,
    /// At `-O2` and `-Os`, first with the accepted rules and then with the submission.
    pub levels: [[ProgramResult; 2]; 2],
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ProgramResult {
    Numbers {
        cycles: u64,
        instructions: u64,
        /// Of all instructions, with those of the library functions.
        bytes: u64,
    },
    Failed {
        problem: ProgramProblem,
        /// Only for people, because it can have paths.
        why: String,
    },
}

/// As [`programs::measure::Problem`], and whose fault it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProgramProblem {
    /// The rules do not support something that the program needs.
    NotBuilt,
    TooLong,
    /// All rules are proved, so the tool has a mistake.
    WrongResult,
    NoNumbers,
    /// Rules undo each other, so the compiler reached its limit of combining steps.
    StepLimit,
    /// The compiler crashed or was stopped, or fails for another reason that is not the rules.
    /// Only in [`Measurement::ToolFailed`].
    ToolFailed,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ComparedGroup {
    pub name: String,
    pub is_floating_point: bool,
    pub levels: [Option<LevelRatios>; 2],
}

/// New divided by old.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LevelRatios {
    pub cycles: f64,
    pub bytes: f64,
}

/// Over groups. `None` if there is no such group.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct MeanRatios {
    pub integer: Option<LevelRatios>,
    pub floating_point: Option<LevelRatios>,
    pub all: Option<LevelRatios>,
}

/// How many linked files are different with the submission.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangedFiles {
    pub files: usize,
    /// Of so many.
    pub compared: usize,
    pub groups: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeasuringTimes {
    /// For both sets of rules: the library, and the functions that programs call.
    pub prepare: u64,
    /// 0 if the numbers of the accepted rules were known from another submission.
    pub accepted: u64,
    pub submission: u64,
}

impl ComparedRules {
    /// Each program that did something wrong, with its level and the rules. Such a submission
    /// can never be accepted.
    pub fn wrong_results(&self) -> Vec<String> {
        wrong_among(&self.failures(), SUBMISSION)
    }

    pub fn failures(&self) -> Vec<ProgramFailure> {
        let mut failures = vec![];
        for program in &self.programs {
            for (level, sides) in LEVELS.iter().zip(&program.levels) {
                for (is_new, side) in [false, true].into_iter().zip(sides) {
                    if let ProgramResult::Failed { problem, why } = side {
                        failures.push(ProgramFailure {
                            program: program.name.clone(),
                            level: (*level).to_owned(),
                            is_new,
                            problem: *problem,
                            why: why.clone(),
                        });
                    }
                }
            }
        }
        failures
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProgramFailure {
    pub program: String,
    pub level: String,
    /// With the submission, or without the rules that the tool has left out.
    pub is_new: bool,
    pub problem: ProgramProblem,
    /// Only for people, because it can have paths.
    pub why: String,
}

/// Also reads the line of an old log, which has one contradiction and no list.
fn one_or_all<'d, D: Deserializer<'d>>(from: D) -> Result<Vec<Contradiction>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Read {
        One(Box<Contradiction>),
        All(Vec<Contradiction>),
    }
    Ok(match Read::deserialize(from)? {
        Read::One(one) => vec![*one],
        Read::All(all) => all,
    })
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompilerNote {
    /// This sample program reached the limit of instructions, so nobody compared its output.
    /// With its options.
    Stopped(String),
    /// The compiler of the run has a register class that the final one does not have with
    /// these rules, so the number of instructions may differ. Once for each set of rules.
    UnneededClasses {
        /// Which rules: how often they have changed.
        version: u64,
        warning: String,
    },
}

/// The numbers of a search. The saved file has the rest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Searched {
    /// A hash of the saved file, so that a changed one is noticed. `None` in an old log,
    /// which fits no file.
    #[serde(default)]
    pub file: Option<String>,
    pub versions: Versions,
    /// For the solver and one candidate.
    pub limit_seconds: u64,
    /// For the solver and all proofs of one pattern together. `None` in an old log: at that
    /// time, there was no such limit.
    #[serde(default)]
    pub pattern_limit_seconds: Option<u64>,
    /// Of the patterns with one operation.
    #[serde(flatten)]
    pub operations: Counts,
    /// Of the patterns with several operations. `None` in an old log: at that time, a run
    /// did not take their rules.
    #[serde(default)]
    pub larger: Option<Counts>,
    /// `None` if the program was killed right after it had saved the result. Then nobody
    /// knows the time any more.
    pub milliseconds: Option<u64>,
}

/// What a search has found for some patterns.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    pub patterns: usize,
    pub proved: usize,
    pub undecided: usize,
}

impl Counts {
    fn new(all: &[Compared]) -> Self {
        Self {
            patterns: all.len(),
            proved: all.iter().map(|compared| compared.proved.len()).sum(),
            undecided: all.iter().map(|compared| compared.undecided.len()).sum(),
        }
    }
}

impl Searched {
    pub fn new(found: &Found, file: &str, milliseconds: Option<u64>) -> Self {
        Self {
            file: Some(file.into()),
            versions: found.versions.clone(),
            limit_seconds: found.limit_seconds,
            pattern_limit_seconds: Some(found.pattern_limit_seconds),
            operations: Counts::new(&found.compared),
            larger: Some(Counts::new(&found.larger)),
            milliseconds,
        }
    }

    /// Of all patterns whose rules the run could take.
    pub fn all(&self) -> Counts {
        let Self {
            operations, larger, ..
        } = self;
        larger.iter().fold(*operations, |sum, more| Counts {
            patterns: sum.patterns + more.patterns,
            proved: sum.proved + more.proved,
            undecided: sum.undecided + more.undecided,
        })
    }
}

fn is_zero(number: &usize) -> bool {
    *number == 0
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SearchChecked {
    pub left_out: Vec<LeftOut>,
    /// How many rules for larger patterns were not even tried, because whoever started or
    /// continued the run chose that ([`crate::LargerRules::LeaveOut`]).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub larger_left_out: usize,
    #[serde(flatten)]
    pub questions: Questions,
    /// The limit for each proof.
    pub proof_seconds: f64,
    /// For the proofs and the choice.
    pub milliseconds: u64,
    /// The state of each entry with the rules that are taken, by its name and in the words
    /// of the answers to agents. No answer says it, because no agent asked. Older logs do
    /// not have it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub states: Option<BTreeMap<String, String>>,
}

/// A rule of the search that is not in the run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeftOut {
    /// Its text.
    pub rule: String,
    pub reason: String,
}

/// Two answers about a rule that cannot both be right.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Contradiction {
    /// For the designer, with both answers.
    pub reason: String,
    /// The text of the rule.
    pub rule: String,
    /// Whether only the question about the stack pointer has two answers. An old log does not
    /// say it. The rule then counts as wrong, which refuses more.
    #[serde(default)]
    pub only_stack_pointer: bool,
    /// If the first of the two answers is one in this log.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub earlier: Option<Earlier>,
    /// What gave the last answer. It can be another version than in the line before, because
    /// a run that continues writes this line first. `None` in an old log.
    #[serde(default)]
    pub prover: Option<Versions>,
}

/// An answer in the log.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Earlier {
    /// The number of the line.
    pub line: u64,
    /// `None` if the log was too old to say it.
    pub prover: Option<Versions>,
}

impl Contradiction {
    pub fn new(about: About, rule: &str, reason: String) -> Self {
        Self {
            reason,
            rule: rule.into(),
            only_stack_pointer: about == About::StackPointer,
            earlier: None,
            prover: Some(Versions::current()),
        }
    }

    /// Whether both are about the same question and the same text.
    pub fn is_same(&self, other: &Self) -> bool {
        (&self.rule, self.only_stack_pointer) == (&other.rule, other.only_stack_pointer)
    }

    /// Which question has two answers.
    pub fn about(&self) -> About {
        match self.only_stack_pointer {
            true => About::StackPointer,
            false => About::Rule,
        }
    }

    /// Says where the first answer is, and which version of the prover gave each one. `run`
    /// has the log with this line, if it is another log.
    pub fn against(mut self, earlier: Earlier, run: Option<&str>) -> Self {
        let now = self.prover.clone().unwrap_or_else(Versions::current);
        let versions = match &earlier.prover {
            Some(before) if *before == now => {
                format!("The same version of the prover gave both answers: {now}")
            }
            Some(before) => format!(
                "Two versions of the prover gave them. The earlier answer: {before}. The answer \
                 now: {now}"
            ),
            None => format!(
                "The log does not say which version of the prover gave the earlier answer. The \
                 answer now: {now}"
            ),
        };
        self.reason += &format!(
            ". The earlier answer is in line {} of the log{}. {versions}",
            earlier.line + 1,
            run.map_or(String::new(), |run| format!(" of the run {run}"))
        );
        self.earlier = run.is_none().then_some(earlier);
        self
    }
}

/// What the program that starts the agents has done. It continues from these lines.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunnerEvent {
    /// It started or continued.
    Began {
        /// Of Claude Code.
        version: String,
        model: String,
        /// How long the cache of an agent lasts: `5m` or `1h`.
        cache: String,
        /// The names of the environment variables that agents get, without their values.
        variables: Vec<String>,
        /// Absent in old logs. Contains only settings that are safe to write.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        settings: Option<RunnerSettings>,
    },
    /// Each group of entries goes to one agent. The second round has what the first one
    /// did not solve.
    Round {
        round: usize,
        groups: Vec<Vec<String>>,
        /// The optional entries that agents get because of what the search says about them,
        /// although the compiler works without them.
        #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
        optional: BTreeSet<String>,
    },
    /// A place for agents that was added while the round went on. The groups of such a round
    /// are empty, and the numbers of its places count from 0 like those of groups.
    Place {
        round: usize,
        group: usize,
        /// The weighted tokens of all its agents together.
        limit: f64,
        /// What the agents of this place should do, in the words of whoever added it.
        text: String,
        /// It does not count in the number of agents that work at once.
        is_outside: bool,
        /// Its agent writes the final report, and may use the reserve of the budget.
        is_report: bool,
    },
    /// This round gets no more places.
    RoundClosed { round: usize },
    /// A new agent for a group, and everything that it gets to read at the start.
    Agent {
        agent: String,
        round: usize,
        group: usize,
        system: String,
        first_message: String,
        tools: String,
    },
    /// A process of Claude Code started for this agent. A session that continues can get
    /// a new ID.
    Session { agent: String, session: String },
    /// A message of Claude Code, word for word. It is JSON as text, because the calls in it
    /// can be nested as deeply as an agent likes. Partial ones are left out, and so are
    /// the results of tools, because the log has the answers already.
    Message { agent: String, message: String },
    /// The tokens of an agent until now.
    Tokens { agent: String, count: Count },
    /// At the end of a process: its tokens according to its answers, and according to its
    /// last message, which includes helper requests.
    Compared {
        agent: String,
        counted: Tokens,
        reported: Tokens,
        /// Otherwise, the last message has less than its answers. It never reduces the
        /// count.
        is_possible: bool,
    },
    /// At the end of a process that did not say all of its tokens in a way that the runner could
    /// read. So the count of this agent is not exact: it may be too low, or too high if it has an
    /// estimate. With each reason.
    CountUncertain { agent: String, why: Vec<String> },
    /// The agent sent nothing to the LLM for more than 5 minutes.
    Wait {
        agent: String,
        milliseconds: u64,
        /// The tokens that were written to the cache again after that, and that a cache
        /// of 1 hour would still have had.
        again: u64,
    },
    /// The conversation of this agent is too long. It is only asked for a note any more, and
    /// then another agent takes over, whatever happens to this one.
    TooLong { agent: String },
    /// The agent gets no more calls, because its conversation is too long. The next agent
    /// for the group gets the note.
    Replaced { agent: String, note: Option<String> },
    /// The process of this agent crashed or was stuck.
    Failed { agent: String, reason: String },
    /// The session of this agent cannot be continued.
    Lost { agent: String, reason: String },
    /// No agent works on this group in this round any more.
    GroupEnded {
        round: usize,
        group: usize,
        reason: String,
    },
    /// All agents wait for a rate limit until then, in milliseconds since 1970.
    Paused {
        until: u64,
        /// Nobody said when the limit ends. One agent tries again first.
        is_guess: bool,
    },
    /// The wait is over.
    Unpaused,
    /// The longest silence of this agent through the end of this process.
    Silence { agent: String, milliseconds: u64 },
    /// The agents of this place have used this share of its limit. The next process for it
    /// gets the text, and no later one.
    LimitNear {
        round: usize,
        group: usize,
        share: f64,
        text: String,
    },
    /// An agent of this place stopped although its work is not done. The next process gets this
    /// text, once for each place.
    Reminded {
        round: usize,
        group: usize,
        text: String,
    },
    /// Agents start in a run that keeps a part of its budget back.
    BudgetDivided {
        /// In weighted tokens, with the reserve.
        budget: f64,
        /// Only for the final report.
        reserve: f64,
        /// A round starts only if so much is left without the reserve.
        for_a_round: f64,
    },
    /// The budget stopped the run, which can go on with a larger one. If there is a reserve,
    /// this is the budget without it.
    BudgetStopped,
    /// The same for the whole budget, while an agent wrote the final report.
    ReserveUsed,
    /// All agents were stopped before their work was done.
    Stopped { reason: String },
    /// No agent starts any more. What remains is to end the run.
    Finishing {
        /// Otherwise, agents worked on all groups.
        is_budget_used: bool,
    },
}

/// The budget and other settings at the start of a runner invocation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RunnerSettings {
    pub budget: f64,
    /// Present only when the designer raised the budget at this start.
    pub previous_budget: Option<f64>,
    pub options: Value,
}

/// What is known about the tokens of an agent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Count {
    pub total: Tokens,
    /// The part of `total` that is an estimate for summaries of the conversation, because no
    /// exact number has replaced it. Logs from before 2 January 2027 do not have it.
    #[serde(default)]
    pub estimated: Tokens,
    /// What Claude Code said about the whole session when a process last ended.
    pub reported: Tokens,
    /// When the last answer began, in milliseconds since 1970.
    pub answered_at: u64,
    /// What the cache had after that answer.
    pub cached: u64,
}

impl Count {
    /// Without the estimates for summaries.
    pub fn without_estimates(&self) -> Tokens {
        self.total.zip(self.estimated, u64::saturating_sub)
    }
}

/// Numbers of tokens, by what they cost.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tokens {
    /// New input that is not written to the cache.
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    /// Written to the cache, which keeps it for 5 minutes.
    pub cache_write_5_minutes: u64,
    pub cache_write_1_hour: u64,
}

impl Tokens {
    pub fn cache_write(&self) -> u64 {
        self.cache_write_5_minutes + self.cache_write_1_hour
    }

    /// Combines each number with the same one of `other`.
    pub fn zip(self, other: Self, combine: impl Fn(u64, u64) -> u64) -> Self {
        Self {
            input: combine(self.input, other.input),
            output: combine(self.output, other.output),
            cache_read: combine(self.cache_read, other.cache_read),
            cache_write_5_minutes: combine(self.cache_write_5_minutes, other.cache_write_5_minutes),
            cache_write_1_hour: combine(self.cache_write_1_hour, other.cache_write_1_hour),
        }
    }
}

impl Add for Tokens {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        self.zip(other, u64::saturating_add)
    }
}

impl Sum for Tokens {
    fn sum<I: Iterator<Item = Self>>(all: I) -> Self {
        all.fold(Self::default(), Add::add)
    }
}

/// Why `submit_rule` or `remove_rule` changed nothing. The answer says it in words, and
/// this is for counting. One call can have several reasons.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// Nobody can read the arguments of the call.
    Arguments,
    /// The call is over one of the limits of the run.
    Limit,
    /// Nobody can read the rules, one of them does not fit the ISA, or there is none.
    Format,
    /// [`NotProved::Wrong`].
    Wrong,
    /// [`NotProved::Unknown`]: usually, the time was not enough.
    Unknown,
    /// [`NotProved::Unsupported`].
    Unsupported,
    /// [`NotProved::Error`], or [`NotProved::Contradicted`], which also stops the run.
    ProofError,
    /// A rule needs a copy of a register, and no rule makes one that fits.
    MissingCopy,
    /// `vb generate` refuses the rules together for another reason.
    RuleSet,
    /// The solver did not say in time what the rules cover together. This says nothing
    /// about them.
    NoAnswer,
    /// An entry would break, or rewrites would surely lead back to each other.
    Breaks,
    /// A covered entry would be open or undecided.
    Uncovers,
    /// The name of a new rule is taken, or a rule is replaced twice.
    Names,
    /// The rule is for none of the entries of the agent.
    NotYours,
    /// There is no rule with the name of a replaced or removed one.
    NoSuchRule,
    /// The replaced or removed rule has changed.
    Outdated,
    /// The run has ended.
    Ended,
    /// The tool failed or crashed.
    ToolFailed,
    /// The program was stopped in the middle of the call.
    Stopped,
    /// A submission names no note of its agent.
    NoNote,
    /// The rule is not in the area of the agent.
    OutsideArea,
    /// Too many submissions of the agent are not ready yet.
    TooMany,
    /// The agent would have too many open questions to the orchestrator.
    TooManyQuestions,
    /// It uses something that is planned.
    NotBuilt,
    /// The submission is accepted already.
    AcceptedAlready,
    /// The submission waits because of its costs.
    NotWorthwhile,
    /// The submission has no result yet, or nobody can measure it.
    NotMeasured,
    /// A program failed in its measurement.
    ProgramFailed,
    /// A library function would not compile any more.
    LostFunction,
    /// The compiler reaches its limit of combining steps.
    StepLimit,
    /// There is no mean to compare.
    NoMean,
    /// More cycles.
    Slower,
    /// The same cycles, but a larger code.
    Larger,
    /// It got worse because of other accepted rules.
    WorseThanSeen,
    /// The submission comes from another agent, and this one has not seen its numbers yet.
    NotSeen,
    /// No program notices it, and the costs do not show that it is right.
    NotNoticed,
    /// A new rule that a program notices, without an improvement.
    NotBetter,
}

impl From<&NotProved> for Reason {
    fn from(why: &NotProved) -> Self {
        match why {
            NotProved::Wrong(_) => Self::Wrong,
            NotProved::Unknown(_) => Self::Unknown,
            NotProved::Unsupported(_) => Self::Unsupported,
            NotProved::Error(_) | NotProved::Contradicted(_) => Self::ProofError,
        }
    }
}

/// A limit of the run, with the name that it has in [`crate::Settings`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Limit {
    CallBytes,
    SubmissionBytes,
    SubmissionRules,
    RuleSteps,
    RuleStepsBytes,
    RunInstructions,
    ReportCharacters,
    CallsAtOnce,
    NoteCharacters,
    QuestionCharacters,
    Submissions,
    OpenQuestions,
    ShownCharacters,
}

/// What the prover was asked about rules. No tool may show this.
/// Older logs do not have all of it.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Questions {
    #[serde(default)]
    pub proofs: Vec<Proof>,
    #[serde(default)]
    pub stack_pointer: Vec<StackPointer>,
}

/// What only the log says about a call.
#[derive(Default)]
pub struct Notes {
    pub questions: Questions,
    pub refused: BTreeSet<Reason>,
    pub limit: Option<Limit>,
}

/// What only the log says about a proof. An agent must not see the time, because it
/// would show whether an answer was stored.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Proof {
    pub rule: String,
    /// The text of the rule, as in [`StackPointer::text`]. `None` in an old log.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// `None` if there was no sure answer, and in an old log.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<Verdict>,
    /// With the random inputs.
    pub milliseconds: u64,
    /// Older logs do not have it.
    #[serde(default)]
    pub solver: Solver,
    /// Each helper fact of the agent that the solver was asked about, in this order. The rule
    /// itself is only asked if all of them are proved.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub facts: Vec<FactTimes>,
    /// What the random inputs showed.
    pub tested: String,
    /// If the rule passed only near its own numbers, a sentence about that. The agent
    /// gets it too.
    #[serde(default)]
    pub only_near: Option<String>,
    /// The steps and facts of the proof helper (B11). No agent may ever see them, so
    /// they must not go anywhere else. An answer only says that there are some.
    #[serde(default)]
    pub hidden_steps: Vec<String>,
}

impl Proof {
    /// The names of the facts that are proved for sure. The rule is only asked if all of them
    /// are. Otherwise, the last one that was tried may have failed.
    pub fn proved_facts(&self) -> impl Iterator<Item = &str> {
        let is_sure = self.solver.bits_milliseconds.is_some()
            || self.solver.whole_numbers_milliseconds.is_some();
        let count = self.facts.len() - usize::from(!is_sure && !self.facts.is_empty());
        self.facts[..count].iter().map(|fact| &*fact.name)
    }

    /// For an attempt that began at `start`, without the solver.
    pub fn since(start: Instant, rule: &Rule, text: &str, tested: String) -> Self {
        Self {
            rule: rule.name.clone(),
            text: Some(text.into()),
            milliseconds: milliseconds(start.elapsed()),
            tested,
            ..Self::default()
        }
    }
}

/// Whether a rule is right, if this is sure. One of each kind about the same rule is a
/// contradiction (Q355).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Proved,
    /// There is an example, from the solver or the random inputs.
    Wrong,
}

impl Verdict {
    pub fn of<T>(result: &Result<T, NotProved>) -> Option<Self> {
        match result {
            Ok(_) => Some(Self::Proved),
            Err(NotProved::Wrong(_)) => Some(Self::Wrong),
            Err(
                NotProved::Unknown(_)
                | NotProved::Unsupported(_)
                | NotProved::Error(_)
                | NotProved::Contradicted(_),
            ) => None,
        }
    }
}

/// The question whether a rule may move the stack pointer, if there was one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StackPointer {
    pub rule: String,
    /// The text of the rule, so that a later answer about the same rule can be compared,
    /// also in another call. `None` in an old log.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    pub answer: MovesSp,
    /// The answer is `No` only because the prover does not support the rule with its result
    /// there, and not because it found an example. An old log does not say it, so a `No`
    /// there counts as one with an example, to be safe.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_unsupported: bool,
    pub solver: Solver,
}

impl StackPointer {
    /// Whether both cannot be right. No answer in time contradicts nothing, and neither does
    /// a rule that is not supported (Q319): another version of the prover can support more.
    /// This is the only place that decides it.
    pub fn contradicts(&self, other: &Self) -> bool {
        !self.is_unsupported
            && !other.is_unsupported
            && matches!(
                (self.answer, other.answer),
                (MovesSp::Yes, MovesSp::No) | (MovesSp::No, MovesSp::Yes)
            )
    }
}

/// The rule counts as one that may not move it for both `No` and `TimedOut`, but only
/// `No` is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MovesSp {
    Yes,
    No,
    /// The solver had no answer in time.
    TimedOut,
}

/// How the solver answered one question about a rule.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Solver {
    /// What gave the answer, or was tried last if there is none. `None` if the solver was
    /// not asked, or failed.
    pub method: Option<Method>,
    /// `None` for a method that was not used.
    pub bits_milliseconds: Option<u64>,
    pub whole_numbers_milliseconds: Option<u64>,
    /// Why there is no answer, with the limit and the method. An agent only gets
    /// [`prover::Open::for_agents`].
    pub open: Option<String>,
}

impl Solver {
    pub fn new(times: &Times, answer: &prover::Answer) -> Self {
        Self {
            method: times.method(),
            bits_milliseconds: times.bits.map(milliseconds),
            whole_numbers_milliseconds: times.whole_numbers.map(milliseconds),
            open: match answer {
                prover::Answer::Unknown(open) => Some(open.reason.clone()),
                _ => None,
            },
        }
    }
}

/// How long the proof of a helper fact took.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FactTimes {
    pub name: String,
    pub method: Option<Method>,
    pub bits_milliseconds: Option<u64>,
    pub whole_numbers_milliseconds: Option<u64>,
}

impl FactTimes {
    pub fn new((name, times): &(String, Times)) -> Self {
        Self {
            name: name.clone(),
            method: times.method(),
            bits_milliseconds: times.bits.map(milliseconds),
            whole_numbers_milliseconds: times.whole_numbers.map(milliseconds),
        }
    }
}

pub fn milliseconds(time: Duration) -> u64 {
    time.as_millis() as u64
}

/// Milliseconds since 1970.
pub fn now() -> u64 {
    let time = SystemTime::now().duration_since(UNIX_EPOCH);
    time.map_or(0, milliseconds)
}

/// How the log writes a value from a fixed list.
pub fn word(value: &impl Serialize) -> String {
    let value = serde_json::to_value(value).expect("the log can write it");
    value.as_str().expect("it is a word").into()
}

/// Without the last line, if the program was killed while it wrote it.
pub fn complete(bytes: &[u8]) -> &[u8] {
    let end = bytes.iter().rposition(|byte| *byte == b'\n');
    &bytes[..end.map_or(0, |i| i + 1)]
}

/// Reads complete lines. The error names the first one that is damaged.
pub fn parse(complete: &[u8]) -> Result<Vec<Line>, String> {
    let lines = (0..).zip(complete.split_inclusive(|byte| *byte == b'\n'));
    let lines = lines.map(|(number, line)| {
        let damaged = |what: String| format!("line {}: {what}", number + 1);
        let line: Line = serde_json::from_slice(line).map_err(|e| damaged(e.to_string()))?;
        match line.number == number {
            true => Ok(line),
            false => Err(damaged("a line is missing or was added".into())),
        }
    });
    lines.collect()
}

pub struct Log {
    file: File,
    next: u64,
    /// Nobody knows what is in the file after an error.
    is_broken: bool,
}

impl Log {
    /// Opens the log of a run, or creates an empty one, and returns its lines. Only one
    /// program at a time can have it open.
    ///
    /// The last line can be incomplete if the program was killed. Nobody got an answer
    /// that depends on it, so it is removed.
    pub fn open(folder: &Path) -> Result<(Self, Vec<Line>), String> {
        Self::lock(folder)?.read(folder)
    }

    /// Opens the file, without reading it.
    fn lock(folder: &Path) -> Result<Self, String> {
        let path = folder.join(FILE);
        let explain = |error| format!("{}: {error}", path.display());
        fs::create_dir_all(folder).map_err(explain)?;
        let options = OpenOptions::new()
            .read(true)
            .append(true)
            .create(true)
            .open(&path);
        let file = options.map_err(explain)?;
        file.try_lock().map_err(|error| {
            format!("{}: another program uses this run: {error}", path.display())
        })?;
        // From here on, dropping it unlocks the file, also after an error.
        Ok(Self {
            file,
            next: 0,
            is_broken: false,
        })
    }

    /// Reads the lines of a log that was just opened.
    fn read(mut self, folder: &Path) -> Result<(Self, Vec<Line>), String> {
        let path = folder.join(FILE);
        let explain = |error| format!("{}: {error}", path.display());
        let mut bytes = vec![];
        self.file.read_to_end(&mut bytes).map_err(explain)?;
        let complete = complete(&bytes);
        if complete.len() < bytes.len() {
            let end = complete.len() as u64;
            self.file.set_len(end).map_err(explain)?;
        }
        let lines = parse(complete).map_err(|error| format!("{}: {error}", path.display()))?;
        // The name of a new file must be on the disk too.
        File::open(folder)
            .and_then(|folder| folder.sync_all())
            .map_err(explain)?;
        self.next = lines.len() as u64;
        Ok((self, lines))
    }

    /// A log that cannot be written any more.
    #[cfg(test)]
    pub(crate) fn broken(folder: &Path) -> Self {
        let (mut log, _) = Self::open(folder).unwrap();
        log.is_broken = true;
        log
    }

    /// Adds a line, and returns its number when it is on the disk.
    pub fn append(&mut self, event: Event) -> Result<u64, String> {
        if self.is_broken {
            return Err(
                "the log could not be written before, so the run must be continued again".into(),
            );
        }
        let line = Line {
            number: self.next,
            milliseconds: now(),
            event,
        };
        let text = serde_json::to_string(&line).map_err(|e| e.to_string())? + "\n";
        // Otherwise, nobody could continue the run. `serde_json` writes more than it reads.
        serde_json::from_str::<Line>(&text)
            .map_err(|error| format!("a line of the log could not be read again: {error}"))?;
        let written = self.file.write_all(text.as_bytes());
        written
            .and_then(|()| self.file.sync_data())
            .map_err(|error| {
                self.is_broken = true;
                format!("cannot write the log: {error}")
            })?;
        self.next += 1;
        Ok(line.number)
    }
}

/// Closing the file is not enough. If another thread starts a process at that moment, the
/// process has all open files of this one until its program starts, and with them the lock.
impl Drop for Log {
    fn drop(&mut self) {
        // If this fails, the lock ends as soon as nobody has the file open any more.
        let _ = self.file.unlock();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::folder;

    /// A second handle has the same lock, as in a process that another thread starts.
    #[test]
    fn a_closed_log_is_free_although_a_new_process_has_it_open() {
        let folder = folder("closed");
        let (log, _) = Log::open(&folder).unwrap();
        let of_a_process = log.file.try_clone().unwrap();
        let error = Log::open(&folder).err().unwrap();
        assert!(error.contains("another program uses this run"), "{error}");
        drop(log);
        drop(Log::open(&folder).unwrap());
        drop(of_a_process);
        // The same if the log cannot be read.
        fs::write(folder.join(FILE), "damaged\n").unwrap();
        let log = Log::lock(&folder).unwrap();
        let of_a_process = log.file.try_clone().unwrap();
        for result in [log.read(&folder), Log::open(&folder)] {
            let error = result.err().unwrap();
            assert!(error.contains("line 1: "), "{error}");
        }
        drop(of_a_process);
    }

    /// The other lines stay as they are, and more can follow.
    #[test]
    fn no_line_is_written_that_nobody_can_read() {
        let folder = folder("unreadable");
        let (mut log, _) = Log::open(&folder).unwrap();
        let answered = |depth| {
            let answer = (0..depth).fold(Value::Null, |inner, _| Value::Array(vec![inner]));
            Event::Answered {
                call: 0,
                answer: Ok(answer),
                milliseconds: 0,
                questions: Questions::default(),
                refused: BTreeSet::new(),
                limit: None,
            }
        };
        assert_eq!(log.append(answered(1)), Ok(0));
        let error = log.append(answered(500)).unwrap_err();
        assert!(error.contains("could not be read again"), "{error}");
        assert_eq!(log.append(answered(1)), Ok(1));
        drop(log);
        assert_eq!(Log::open(&folder).unwrap().1.len(), 2);
    }
}
