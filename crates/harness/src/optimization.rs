//! An optimization: agents look for better rules than those of a finished run of the selection
//! harness. It takes their submissions, checks and proves them, and keeps their notes and the
//! questions to the orchestrator. It measures what is proved, and accepts what is good enough
//! if its agent asks for it.
//!
//! Everything that must outlast the program is in the log, and [`Work`] follows from its lines.
//! A proof is only in the memory: after a restart, what was proved is proved again.
mod leading;
pub(crate) mod search_again;
mod shares;
mod start_rules;

use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    fs,
    io::ErrorKind,
    mem,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    slice,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use model::TargetModel;
use proofs::Origin;
use rules::{
    Rule, RuleSet,
    cases::KnownCases,
    outline::Outline,
    steps,
    work_list::{Warning, WorkList, never_made},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    accepting::{Case, No, decide, is_slower, is_unnoticed, slower},
    answers::Answers,
    areas::{self, Area, Areas, Decision, Edit, Heard, Owner, Part, Refused},
    calculations::Calculations,
    compiler::{self, Failed, Side, Trials, WAIT, Which},
    costs::{NOT_YET, UNKNOWN},
    in_steps::{
        AllSteps, HIDDEN_STEPS, blocks, fact_list, hide_steps, proved_facts, with_settings,
    },
    log::{
        self, Asked, BrokenFunction, ComparedRules, Contradiction, DecidedAbout, Event, Heir, Held,
        Limit, Line, Log, Measurement, Needed, Notes, OptimizationEvent as Happened, Optimizes,
        ProgramFailure, ProgramProblem, Progress, Questions, Reason, RoundEndedBy, SearchedAgain,
        StartRule, Version,
    },
    measuring::{self, Measurer, Measuring, stopped},
    origins::{LogOf, ReadLog, Source, full_name, source_of, start_origins},
    proved::{
        Logged, Marked, NotAgain, NotChanged, NotProved, ProvedRule, Rules, View, preview, prove,
        prove_longer, rules_after, rules_of_run, set_of,
    },
    review::{endless, missing, objections, review, selection},
    run::is_no_part,
    shared::{
        COMPILER, Harness, Settings, Shared, State, Step, also, contradictions_in, current,
        files_of, first_part, fitting, folder_of, log_of, no_longer_than, not_again, not_stored,
        proofs_in, reason_of, seen, shown_length, store, store_in,
    },
    texts::{answer as text, fill},
    tools::{
        self, AcceptArguments, Accepted, AllNotes, Answer, AskAbout, AskOrchestratorArguments,
        Call, Done, ListAllRulesArguments, ListAreasArguments, ListRulesArguments, ListedAreas,
        ListedNotes, ListedRule, ListedRules, ListedSubmissions, Note, NoteOf, PatternIsIn,
        ProvedFact, ReadAllNotesArguments, ReadNotesArguments, RuleCost, RuleId, SlowerProgram,
        SubmissionDetails, SubmissionLine, SubmissionState, SubmissionsArguments,
        SubmitChangeArguments, Tool, WholeSubmission, WithNews, WriteNotesArguments,
    },
    unnoticed::{Unnoticed, cost_objections},
    worthwhile::{
        ComparedSides, Costs, KnownCosts, Need, ShownCosts, compare, costs_of_sides, is_combine,
        is_rewrite, lost_costs, need,
    },
};

pub use leading::{Job, LIMIT_USED, Leading, Wanted, Worker};
use search_again::search_again;
pub use start_rules::why_rules_stay;

/// How long to wait before the next look whether LLVM is built.
const MEASURE_AGAIN: Duration = Duration::from_millis(500);

/// How long one answer of `list_rules` calculates the costs of `combine` rules. One comparison
/// that has started is not stopped.
const COSTS_IN_A_LIST: Duration = Duration::from_secs(10);

/// An optimization of the rules of one run.
pub type Optimization<'m> = Shared<'m, Improvement<'m>>;

/// What the caller chooses besides [`Settings`]. None of it has a default.
#[derive(Clone)]
pub struct Options {
    /// Everything that can change a measurement, by its name: the compiler, LLVM, the
    /// simulator, the cost tables and the programs. An optimization never continues with
    /// another version of one of them.
    pub versions: BTreeMap<String, String>,
    /// Whether each agent may only change the rules of its area.
    pub has_areas: bool,
    /// The name of the only rule of the run that the start may replace, see [`search_again`].
    /// Only for a start from the run itself. To continue, it is not needed.
    pub search_again: Option<String>,
    /// How many submissions of one agent can be checked, proved or measured at a time. Those
    /// that wait for the orchestrator do not count.
    pub unfinished: usize,
    /// How many questions of one agent to the orchestrator can be open at a time. 5 in a real
    /// run (Q425).
    pub open_questions: usize,
    pub note_characters: usize,
    /// Of the text of `ask_orchestrator`. 10,000 in a real run, as for a report (Q421).
    pub question_characters: usize,
    /// **A real run must always set it.** Only tests may leave it out: then nothing is
    /// measured, and the log says that nobody has checked the programs. An optimization cannot
    /// change this later.
    pub measuring: Option<Measuring>,
    /// Whether all rules of the start stay until an agent changes them. Otherwise, a new
    /// optimization that measures, and starts from the run itself, needs
    /// [`Optimization::try_start_rules`] before its agents. To continue, it is not needed.
    pub keeps_start_rules: bool,
    /// Whether agents and the orchestrator see which share of the cycles each rule takes, and
    /// in how many places it is used. If not, nobody hears of it, and nothing is measured in the background. Only the answer to a
    /// slower submission still shows which shares changed. To continue, it is not needed,
    /// because the first line of the log says it, see [`Optimization::shows_shares`].
    pub shows_shares: bool,
}

/// What the optimization harness keeps beside its state.
#[derive(Default)]
pub struct Improvement<'m> {
    /// Set as soon as the optimization is open.
    options: Option<Options>,
    /// The same.
    place: Option<Place>,
    /// The same, if it measures.
    measurer: Option<Measurer<'m>>,
    /// The same. Where the rules of the start are from, by their text.
    origins: BTreeMap<String, Origin>,
    outside: Mutex<leading::Outside>,
    /// The costs of the accepted `combine` rules, for `list_rules`.
    sides: ShownCosts,
    /// It does not follow from the log, so it is measured again after a restart.
    shares: shares::Newest,
    /// **A real run must always set it.** Without it, no check has a limit.
    calculations: Option<Arc<Calculations<'m>>>,
    /// See [`Optimization::not_told`].
    not_told: Mutex<Vec<String>>,
}

/// Everything here follows from the lines of the log, except what says otherwise.
pub struct Work<'m> {
    /// Belongs to the accepted rules.
    list: Arc<WorkList>,
    start_rules: start_rules::Tries,
    areas: Areas,
    /// Counts everything that can change whether a rule is in scope.
    generation: u64,
    agents: BTreeMap<String, Agent>,
    /// By the agent and the name.
    notes: BTreeMap<(String, String), String>,
    /// The calls without an answer that change something. Their lines have the texts.
    calls: BTreeMap<u64, Call>,
    /// Who made each change of the rules, in their order, if the log says so. So the first one
    /// is that of the rules with the number 1.
    added_by: Vec<Option<Source>>,
    /// The lines of all calls that can change the rules.
    accept_calls: BTreeMap<u64, Source>,
    /// The calls of `accept` without an answer, and which submission each one is about.
    accepts: BTreeMap<u64, u64>,
    /// The calls without an answer that will tell the agent something about a submission.
    telling: BTreeMap<u64, Telling>,
    /// Who made each call that has no answer yet.
    callers: BTreeMap<u64, String>,
    /// By the line of the call, so in the order in which they arrived.
    submissions: BTreeMap<u64, Submission>,
    /// The open ones, with the line that asked. Each rule has its own, and [`Work::together`]
    /// says which ones the orchestrator sees as one.
    questions: BTreeMap<u64, (u64, Question)>,
    /// How many there were.
    asked: u64,
    /// The proofs of this program, by submission. This does not follow from the log.
    proofs: BTreeMap<u64, Proofs<'m>>,
    lead: leading::Lead,
    /// The rules of the submissions that passed the questions about the stack pointer, with the
    /// answers. So nobody asks for these again, neither for the proofs nor whenever the accepted
    /// rules change, and the work list and the proved rules have the same marks. "No answer in
    /// time" is an answer too. This does not follow from the log.
    marked: BTreeMap<u64, Vec<Marked<'m>>>,
    /// The submissions that a thread works on. This does not follow from the log.
    busy: BTreeMap<u64, Stage>,
    /// The submissions that threads may work on, the next one first. The others of an agent
    /// wait until it has a place, see [`Work::fill_queue`]. This does not follow from the log,
    /// so after a restart, they get in again in the order in which they arrived.
    queue: Vec<u64>,
    /// Whether submissions are measured after their proofs.
    measures: bool,
    /// While LLVM is being built, nobody tries to measure before this. It does not follow from
    /// the log.
    not_before: Option<Instant>,
    /// The submissions whose measurement failed without a result, and comes once more. It does
    /// not follow from the log, so after a restart, it can come twice more.
    measured_again: BTreeSet<u64>,
}

#[derive(Clone)]
struct Proofs<'m> {
    /// Only these are measured, and accepting the submission will need them.
    rules: Vec<ProvedRule<'m>>,
    /// See [`Progress::Proved`].
    shown: Value,
}

struct Agent {
    /// `None` for the orchestrator, and for the agent of the final report.
    area: Option<String>,
    is_reporter: bool,
    /// The first one of those that took over from each other. An idea keeps its name.
    first: String,
    /// The answer to every call, if it works no more.
    gone: Option<&'static str>,
    /// How many submissions it has numbered.
    submissions: u64,
    /// With the line of the log.
    news: Vec<(u64, Item)>,
    /// It got all news up to this one, but nobody knows yet whether they arrived. This does
    /// not follow from the log.
    given: NewsOrder,
    /// What answers told it since its last call. This only counts from the next call on: until
    /// then, nobody knows whether they arrived.
    answered: Vec<Telling>,
    /// The line where its last process stopped, or 0. Nobody reads the answers to calls
    /// before it, so these tell the agent nothing.
    stopped: u64,
}

/// Where something new is in the order of the news: its line, and which question it is. One line
/// can ask several.
type NewsOrder = (u64, u64);

fn place((line, item): &(u64, Item)) -> NewsOrder {
    match item {
        Item::Question(question) => (*line, *question),
        _ => (*line, 0),
    }
}

impl Agent {
    fn new(name: &str, area: Option<String>, is_reporter: bool) -> Self {
        Self {
            area,
            is_reporter,
            first: name.into(),
            gone: None,
            submissions: 0,
            news: vec![],
            given: (0, 0),
            answered: vec![],
            stopped: 0,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Check,
    Proof,
    /// At most one submission of the whole optimization has it at a time.
    Measure,
}

#[derive(Clone)]
struct Submission {
    agent: String,
    number: u64,
    area: String,
    /// See [`areas::Submission::idea`].
    idea: String,
    text: String,
    new: Vec<(String, Rule)>,
    /// The steps for these rules, as the agent wrote them.
    proofs: Option<String>,
    /// The same, read. Every proof of the rules must use them.
    blocks: Vec<steps::Proof>,
    /// The facts in them that any program has proved.
    facts: Vec<ProvedFact>,
    replaced: Vec<Version>,
    /// The same rules.
    old: Vec<Rule>,
    note: Note,
    state: Progress,
    /// The generation of [`Work`] and the version of the rules for which this program has
    /// checked it. This does not follow from the log.
    checked_for: Option<(u64, u64)>,
    /// Unlike a proof, this also counts for the next program.
    measured: Option<Measurement>,
    /// The last result that an answer has shown to its agent. A newer one must not be worse. If
    /// there was none when the agent wanted to accept it, the first result that got outdated.
    seen: Option<Measurement>,
    /// Its agent has it from another one, by a take-over or from an earlier round (Q479, Q493,
    /// Q494), or has asked for its measurement with `accept` (Q511). Then `accept` is refused
    /// once if the agent has not seen the current numbers.
    must_see: bool,
    /// Why it may have rules outside of the area, from its last check.
    needed: Vec<Needed>,
    /// The rewrites that the last check could not follow to their end (Q622). This does not
    /// follow from the log. The next program checks only submissions again that still go on, so
    /// one that is accepted already has none there.
    undecided: Vec<Warning>,
    /// Whether any measurement had a wrong result of a program, also an outdated one.
    had_wrong_result: bool,
    /// It has waited because of its costs. If it is proved afterwards, nobody measures it until
    /// its agent asks for that with `accept` (Q399, Q511).
    has_waited: bool,
    /// The orchestrator does not know yet that it no longer waits.
    is_waking: bool,
    /// Its agent read its news while it did not wait for a moment, so it has not heard that it
    /// waits. This does not follow from the log: after a restart, that news is lost.
    is_unheard: bool,
    /// Its agent has asked for its first measurement with `accept`.
    is_wanted: bool,
    /// Whether any program has proved its rules, also if it is checked again now.
    was_proved: bool,
    is_accepted: bool,
    /// Its round is over.
    is_over: bool,
    /// It still waited for the orchestrator then.
    was_asking: bool,
    /// If its agent has it from an earlier round: who had it first.
    first_agent: Option<String>,
}

/// What comparing the costs of a submission took.
#[derive(Default)]
struct Spent {
    comparisons: usize,
    time: Duration,
}

impl Spent {
    /// Compares these rules with these selection rules.
    fn compare(
        &mut self,
        limit: &CheckLimit,
        selection: &RuleSet,
        rules: &[&Rule],
    ) -> Result<Vec<ComparedSides>, (Reason, String)> {
        let start = Instant::now();
        let own = selection.clone();
        let all: Vec<Rule> = rules.iter().map(|rule| (*rule).clone()).collect();
        let compared =
            limit.within(move |cases| compare(cases, &own, &all.iter().collect::<Vec<_>>()));
        self.time += start.elapsed();
        self.comparisons += rules.iter().filter(|rule| !is_rewrite(rule)).count();
        compared
    }
}

/// What the calculations about all rules together have in one check.
struct CheckLimit<'r, 'm> {
    calculations: Option<&'r Calculations<'m>>,
    cases: &'r Arc<KnownCases<'m>>,
    until: Instant,
    /// The same for exactly the same change.
    about: String,
    /// The name of the text for the agent if there is no time left.
    late: &'static str,
}

impl<'m> CheckLimit<'_, 'm> {
    /// The result of `work`, which owns all that it needs, because nobody can end it. After the
    /// limit, this is an error that says nothing about the rules.
    fn within<T: Send + 'm>(
        &self,
        work: impl FnOnce(&Arc<KnownCases<'m>>) -> Result<T, (Reason, String)> + Send + 'm,
    ) -> Result<T, (Reason, String)> {
        let Some(calculations) = self.calculations else {
            return work(self.cases);
        };
        let cases = Arc::clone(self.cases);
        let result = calculations.within(self.until, &self.about, move || work(&cases));
        result.unwrap_or_else(|| Err(self.is_late()))
    }

    /// An error if the same was given up before and still goes on. So nobody can fill the
    /// computer with one change.
    fn may_start(&self) -> Result<(), (Reason, String)> {
        match self.calculations {
            Some(all) if all.is_given_up(&self.about) => Err(self.is_late()),
            _ => Ok(()),
        }
    }

    fn is_late(&self) -> (Reason, String) {
        (Reason::NoAnswer, text(self.late).into())
    }
}

#[derive(Default)]
struct Needs {
    needed: Vec<Needed>,
    /// Where nobody knows it, for the agent.
    unknown: Vec<String>,
}

/// What the answer to a call will tell the agent about this submission. If the program stops
/// before the answer, the agent was told nothing.
struct Telling {
    submission: u64,
    /// The result that it shows.
    result: Option<Measurement>,
    /// It says what became of the submission, so the news up to this line are not needed.
    end: Option<u64>,
}

#[derive(Clone)]
enum Question {
    /// Whether this part of an edit is in scope.
    Rule {
        submission: u64,
        edit: usize,
        part: Part,
    },
    /// The agent asked it by itself.
    Asked {
        agent: String,
        about: Asked,
        text: String,
        /// The list of its area then.
        entries: Vec<String>,
    },
}

/// Something new for an agent. The text is made when it is read.
#[derive(Clone)]
enum Item {
    /// See [`Submission::end`].
    Ended(u64),
    /// It waits because of its costs, and the call that submitted it did not say so.
    Waits(u64),
    /// It is from an agent of an earlier round, has just become worthwhile, and is its own now.
    Handed(u64),
    Decided {
        submission: u64,
        rules: Vec<String>,
        is_allowed: bool,
    },
    Appeal {
        submission: u64,
        is_allowed: bool,
    },
    Area,
    AreaStays,
    /// What it asked by itself gets no answer any more.
    NobodyAnswers,
    // Only for the orchestrator.
    Question(u64),
    /// This agent has reported a problem (Q524).
    Reported(String),
    /// No agent works on it any more.
    AreaEnded {
        area: String,
        reason: String,
    },
    Accepted(u64),
    /// It waited because of its costs, and is proved now.
    Worthwhile(u64),
}

/// What an agent hears that it did not ask for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum News {
    Text(String),
    /// Only for the orchestrator.
    Question(Box<OpenQuestion>),
}

/// A submission from an earlier round, for the agent whose area it belongs to now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Idea {
    pub submission: u64,
    /// The text of the note that explains it.
    pub note: String,
}

/// A question that the orchestrator answers with yes or no.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct OpenQuestion {
    pub question: u64,
    pub agent: String,
    pub area: String,
    #[serde(flatten)]
    pub subject: Subject,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "about", rename_all = "snake_case")]
pub enum Subject {
    /// Whether new rules that fit no list belong to the idea of the note. All of them have the
    /// same outermost operation, and one answer holds for all (Q523).
    NewRule {
        rules: Vec<String>,
        note: Note,
    },
    /// Whether the idea may replace or remove this accepted rule.
    OldRule {
        rule: String,
        wants_to: OldRuleChange,
        note: Note,
    },
    /// The agent thinks that its submission was refused by mistake. For a yes, the areas must
    /// allow it first.
    RefusedIdea {
        rules: String,
        replaces: Vec<String>,
        /// The names of the rules that were refused.
        outside: Vec<String>,
        note: Note,
        text: String,
    },
    AreaTooLarge {
        text: String,
    },
}

/// What the idea wants to do with an accepted rule (Q434).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OldRuleChange {
    Replace,
    Remove,
}

impl<'m> Harness<'m> for Improvement<'m> {
    const TAKES_COMBINES: bool = true;
    type Own = Work<'m>;

    fn own(cases: &Arc<KnownCases>, rules: &Rules) -> Result<Work<'m>, String> {
        let (list, _) = review(cases, &rules.marked()).map_err(|(_, error)| error)?;
        if let Some(reason) = &list.refused {
            return Err(format!("`vb generate` refuses these rules: {reason}"));
        }
        Ok(Work {
            list: Arc::new(list),
            start_rules: start_rules::Tries::default(),
            areas: Areas::new(cases.model, true, vec![])?,
            generation: 0,
            agents: BTreeMap::new(),
            notes: BTreeMap::new(),
            calls: BTreeMap::new(),
            added_by: vec![],
            accept_calls: BTreeMap::new(),
            accepts: BTreeMap::new(),
            telling: BTreeMap::new(),
            callers: BTreeMap::new(),
            submissions: BTreeMap::new(),
            questions: BTreeMap::new(),
            asked: 0,
            proofs: BTreeMap::new(),
            marked: BTreeMap::new(),
            lead: leading::Lead::default(),
            busy: BTreeMap::new(),
            queue: vec![],
            measures: false,
            not_before: None,
            measured_again: BTreeSet::new(),
        })
    }

    fn add(own: &mut Work<'m>, model: &TargetModel, number: u64, event: &Event) {
        own.add(model, number, event);
    }

    fn missing(own: &Work) -> Vec<String> {
        missing(&own.list)
    }

    fn origin(&self, own: &Work, rule: &View, name: &str) -> Result<Origin, String> {
        let Some(change) = rule.number.checked_sub(1) else {
            let origin = self.origins.get(rule.text).cloned();
            return origin
                .ok_or_else(|| "nobody knows where this rule of the start is from".into());
        };
        let source = usize::try_from(change).ok();
        let source = source.and_then(|change| own.added_by.get(change)?.as_ref());
        let source = source.ok_or_else(|| {
            format!(
                "the log does not say who added it with the change {}",
                rule.number
            )
        })?;
        Ok(source.origin(name))
    }

    fn tools(&self, own: &Work, agent: &str) -> Vec<Tool> {
        let all = match own.agents.get(agent) {
            Some(Agent {
                is_reporter: true, ..
            }) => tools::REPORTER,
            Some(Agent { area: None, .. }) => tools::ORCHESTRATOR,
            _ => tools::AGENT,
        };
        tools::offered(all, self.options().shows_shares)
    }

    fn answer(
        run: &Optimization<'m>,
        number: u64,
        agent: &str,
        call: Call,
        notes: &mut Notes,
    ) -> Result<Answer, String> {
        if let Err(error) = run.hear(agent) {
            if call.is_change() {
                notes.refused.insert(Reason::Ended);
            }
            return Err(error);
        }
        let is_change = call.is_change();
        let leads = run.locked()?.own.agents[agent].area.is_none();
        let answer = run.answer_tool(number, agent, call, notes)?;
        run.reach(Step::Worked);
        if leads {
            // Only `wait_for_news` has news for it, so that no question is lost in between.
            return Ok(answer);
        }
        // The round can end during the call, also if its submission is already in the log.
        let news = match run.take_news(number, agent) {
            Ok(news) => news,
            // The rules have changed, and only this answer says so.
            Err(_) if matches!(&answer, Answer::Accept(accept) if accept.is_accepted) => vec![],
            Err(why) => {
                if is_change {
                    notes.refused.insert(Reason::Ended);
                }
                return Err(why);
            }
        };
        let news = news.into_iter();
        let news: Vec<_> = news.filter_map(News::text).collect();
        Ok(match news.is_empty() {
            true => answer,
            false => {
                let answer = serde_json::to_value(answer).map_err(|error| error.to_string())?;
                Answer::WithNews(Box::new(WithNews { answer, news }))
            }
        })
    }

    fn tell_others(&self, model: &TargetModel, new: &[Contradiction]) -> Vec<String> {
        let place = self.place.as_ref();
        place.map_or(vec![], |place| {
            place
                .tell(model, slice::from_ref(&place.name), new)
                .problems
        })
    }

    fn may_write(&self, model: &TargetModel, rules: &Rules) -> Result<(), String> {
        let place = self.place.as_ref();
        let old = place.map_or("", |place| place.nor_use_old_files(model));
        self.ask_others(model, rules, &format!("are not written{old}"))
    }

    fn may_use(&self, model: &TargetModel, rules: &Rules) -> Result<(), String> {
        let what = "are written, but nobody may use them";
        self.ask_others(model, rules, what)
    }

    fn is_short(&self, call: &Call) -> Result<(), (Limit, String)> {
        let options = self.options();
        let (limit, what, most, written) = match call {
            Call::WriteNotes(arguments) => {
                let most = options.note_characters;
                (Limit::NoteCharacters, "note", most, &arguments.text)
            }
            Call::AskOrchestrator(arguments) => {
                let most = options.question_characters;
                (Limit::QuestionCharacters, "question", most, &arguments.text)
            }
            _ => return Ok(()),
        };
        let length = written.chars().count();
        no_longer_than(most, length, (what, "characters"), text("shorter text"))
            .map_err(|error| (limit, error))
    }
}

impl Improvement<'_> {
    /// See [`Place::ask_others`]. `what` happens to the final rules if something is against them.
    fn ask_others(&self, model: &TargetModel, rules: &Rules, what: &str) -> Result<(), String> {
        let place = self.place.as_ref();
        let place = place.ok_or("nobody knows which other optimizations there are")?;
        let rules = rules.marked();
        let rules = rules.iter().map(|marked| marked.rule().without_names());
        let asked = place.ask_others(model, &rules.collect::<Vec<_>>());
        let name = full_name(&place.run, &place.name);
        let problems = asked
            .map_err(|why| why.explain(&format!("the final rules of {name} {what}")))?
            .problems;
        *self.not_told.lock().unwrap() = problems;
        Ok(())
    }

    fn options(&self) -> &Options {
        let options = self.options.as_ref();
        options.expect("they are set before anybody gets the optimization")
    }

    fn outside(&self) -> MutexGuard<'_, leading::Outside> {
        self.outside.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl News {
    fn text(self) -> Option<String> {
        match self {
            Self::Text(text) => Some(text),
            // Only the orchestrator gets them, with `wait_for_news`.
            Self::Question(_) => None,
        }
    }
}

/// `RUNS/RUN/NAME`: an optimization is a part of its run.
pub fn folder_in(runs: &Path, run: &str, name: &str) -> Result<PathBuf, String> {
    // The files of `compile` are there.
    if name == COMPILER {
        return Err("an optimization cannot be named `compiler`".into());
    }
    folder_of(&folder_of(runs, run)?, name)
}

/// How an optimization begins to work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Beginning<'a> {
    /// With the rules of the run, or with those of this stopped optimization of it.
    Start { from: Option<&'a str> },
    /// Where it stopped.
    Continue,
}

/// Whose rules an optimization starts with.
struct Base<'a> {
    /// The folder of all runs, and a finished run of the selection harness in it.
    runs: &'a Path,
    run: &'a str,
    /// A stopped optimization of this run. Otherwise, the rules are those of the run itself.
    from: Option<&'a str>,
    /// The folder for the files of all runs, because a contradiction must be written there
    /// too.
    finished: &'a Path,
}

impl Base<'_> {
    fn place(&self, name: &str) -> Place {
        Place {
            runs: self.runs.into(),
            finished: self.finished.into(),
            run: self.run.into(),
            name: name.into(),
        }
    }
}

/// An error if this log of `who` is for another ISA.
fn check_isa(lines: &[Line], isa: &str, who: &str) -> Result<(), String> {
    let other = match lines.first().map(|line| &line.event) {
        Some(Event::Started { isa, .. }) => isa,
        Some(Event::Optimizes(start)) => &start.isa,
        _ => return Ok(()),
    };
    match other == isa {
        true => Ok(()),
        false => Err(format!("{who} is for {other}, not {isa}")),
    }
}

/// The log of a finished run, and its lines.
pub(crate) fn read_run(isa: &str, folder: &Path, run: &str) -> Result<(Log, Vec<Line>), String> {
    let (log, lines) = Log::open(folder)?;
    check_isa(&lines, isa, &format!("the run {run}"))?;
    match lines.first().map(|line| &line.event) {
        Some(Event::Started { .. }) => {}
        _ => return Err(format!("{run} is no run of the selection harness")),
    }
    not_contradicted(&lines)?;
    let last = |is_it: fn(&Event) -> bool| lines.iter().rposition(|line| is_it(&line.event));
    let ended = last(|event| matches!(event, Event::Finished));
    if ended.is_none() || ended < last(|event| matches!(event, Event::Changed(_))) {
        return Err(format!("the run {run} is not finished"));
    }
    Ok((log, lines))
}

/// The log of an optimization that no other program has open, and its lines.
fn open_stopped(runs: &Path, (run, name): (&str, &str)) -> Result<(Log, Vec<Line>), String> {
    let folder = folder_in(runs, run, name)?;
    // Otherwise, opening the log would make the folder.
    if !folder.exists() {
        return Err(format!("the run {run} has no optimization {name}"));
    }
    Log::open(&folder)
}

/// The same as [`read_run`] for a stopped optimization of this run.
fn read_stopped(
    isa: &str,
    runs: &Path,
    (run, name): (&str, &str),
) -> Result<(Log, Vec<Line>), String> {
    let (log, lines) = open_stopped(runs, (run, name))?;
    started(&lines, isa, (run, name))?;
    not_contradicted(&lines)?;
    let mut events = lines.iter().map(|line| &line.event);
    // Only the designer can let it go on, with a larger budget (Q453).
    if events.any(|event| matches!(event, Event::Finished)) {
        return Err(format!(
            "the optimization {name} has ended normally, and only a stopped one can be a start"
        ));
    }
    Ok((log, lines))
}

/// If two answers about a rule contradict each other, nobody may use the rules of this log.
fn not_contradicted(lines: &[Line]) -> Result<(), String> {
    reason_of(&contradictions_in(lines)).map_or(Ok(()), Err)
}

/// The rules after these lines, each with the log and the line that it is from. `from` is the
/// optimization with this log, if it is not a run.
fn start_rules(
    rules: Vec<Logged>,
    lines: &[Line],
    from: Option<&str>,
) -> Result<Vec<StartRule>, String> {
    let earlier = match lines.first().map(|line| &line.event) {
        Some(Event::Optimizes(first)) => &first.rules[..],
        _ => &[],
    };
    let first = lines.first().map(|line| line.number);
    let rules = rules.into_iter().map(|rule| {
        // The optimization started with it, so it is from another log.
        if from.is_some() && Some(rule.changed) == first {
            let mut earlier = earlier.iter();
            let found = earlier.find(|earlier| earlier.text == rule.text);
            let found = found.ok_or_else(|| format!("nothing says where {} is from", rule.name));
            return found.cloned();
        }
        Ok(StartRule {
            text: rule.text,
            line: rule.call,
            optimization: from.map(Into::into),
        })
    });
    rules.collect()
}

/// Reads the logs that the start of an optimization of this run names, except those of `known`.
fn read_logs<'l>(
    runs: &'l Path,
    run: &'l str,
    known: &'l [(Option<&'l str>, &'l [Line])],
) -> impl Fn(Option<&str>) -> Result<Cow<'l, [Line]>, String> + 'l {
    move |wanted| {
        if let Some((_, lines)) = known.iter().find(|(name, _)| *name == wanted) {
            return Ok(Cow::Borrowed(*lines));
        }
        let folder = match wanted {
            Some(name) => folder_in(runs, run, name)?,
            None => folder_of(runs, run)?,
        };
        lines_in(&folder).map(Cow::Owned)
    }
}

/// Where the first rules of the optimization `name` are from, by their text: no two of them have
/// the same name. See [`start_origins`].
fn origins_by_text(
    model: &TargetModel,
    name: &str,
    (line, first): (u64, &Optimizes),
    read: &ReadLog,
) -> Result<BTreeMap<String, Origin>, String> {
    let origins = start_origins(model, name, (line, first), read)?;
    let texts = first.rules.iter().map(|rule| rule.text.clone());
    Ok(texts.zip(origins).collect())
}

/// An optimization, and where the logs and the files of its run are.
#[derive(Clone)]
pub(crate) struct Place {
    /// The folder of all runs, and the one for the files of all runs.
    pub runs: PathBuf,
    pub finished: PathBuf,
    pub run: String,
    pub name: String,
}

/// What [`Place::tell`] has found and done.
#[derive(Default)]
pub(crate) struct Told {
    /// All contradictions in the logs, and those about rules of the run.
    found: Vec<Contradiction>,
    of_run: Vec<Contradiction>,
    /// Those of `found`, each with the name of the optimization whose log has it.
    named: Vec<Contradiction>,
    /// Whether there can be others, because something could not be read.
    is_unsure: bool,
    /// What was not possible, for whoever started this.
    pub problems: Vec<String>,
    /// What is no mistake that somebody can correct. It follows the problems, after their hint.
    notes: Vec<String>,
    /// None if they could not be read.
    answers: Option<AnswersOfRun>,
    /// What the starts of these optimizations have refused, with their names.
    refused: Vec<(String, SearchedAgain)>,
}

/// Why nobody may use some rules, see [`Place::ask_others`].
pub(crate) struct Against {
    why: String,
    /// The contradictions about these rules.
    pub found: Vec<Contradiction>,
    /// As in [`Told`].
    problems: Vec<String>,
}

impl Against {
    /// `what` happens because of it.
    pub fn explain(self, what: &str) -> String {
        also(format!("{what}, because {}", self.why), self.problems)
    }
}

/// See [`Place::answers_of_run`].
struct AnswersOfRun {
    /// The whole log that they are from.
    log: Vec<u8>,
    answers: Answers,
}

impl Told {
    fn unsure(&mut self, error: String) {
        self.is_unsure = true;
        self.problems.push(error);
    }

    /// After the last problem, if there is one. Then the notes follow.
    fn hint(&mut self, next: &str) {
        if let Some(last) = self.problems.last_mut() {
            *last += &format!(". What to do next: {next}");
        }
        self.problems.append(&mut self.notes);
    }
}

impl Place {
    /// Q317: whoever has a rule with a contradiction must know it, and for the run also its
    /// proofs. All callers use this function. It looks at the logs of the optimizations
    /// `names`, at `new`, which this optimization has found, and at the log of the run, because
    /// the program can have been killed between any two of the files. An answer in one of
    /// `names` that contradicts one in the log of the run counts too. Names in a rule do not
    /// count, see [`Rule::without_names`]. Each file is written whatever happens to the others, and
    /// nothing twice.
    fn tell(&self, model: &TargetModel, names: &[String], new: &[Contradiction]) -> Told {
        let mut told = self.tell_without_hint(model, names, new);
        self.hint_at_start(&mut told);
        told
    }

    /// Says what to do about what was not possible: a start completes it.
    fn hint_at_start(&self, told: &mut Told) {
        let what = match told.of_run.is_empty() && !told.is_unsure {
            true => "This also writes what is missing",
            false => "That only writes what is missing, and then refuses",
        };
        told.hint(&format!(
            "remove the cause, and then start an optimization of {} under any name. {what}",
            self.run
        ));
    }

    /// [`Self::tell`], for a caller that says itself what to do next.
    fn tell_without_hint(
        &self,
        model: &TargetModel,
        names: &[String],
        new: &[Contradiction],
    ) -> Told {
        let mut told = Told::default();
        let folder = folder_of(&self.runs, &self.run);
        let of_run = folder.and_then(|folder| {
            let log = bytes_in(&folder)?;
            Ok((lines_of(&folder, &log)?, log))
        });
        let mut in_proofs = vec![];
        if let Ok((lines, _)) = &of_run {
            told.of_run = contradictions_in(lines);
            // Before this line, the run has no such file.
            let mut events = lines.iter().map(|line| &line.event);
            if events.any(|event| matches!(event, Event::Writing { .. })) {
                in_proofs.clone_from(&told.of_run);
            }
        }
        let known_to_run = told.of_run.len();
        let rules = of_run.and_then(|(lines, log)| {
            let rules = rules_of_run(model, &lines)?;
            let answers = Answers::read(model, &lines);
            let same = rules.iter().map(|rule| {
                let same = match answers.rule(&rule.text) {
                    Some(read) => vec![read.clone()],
                    None => without_names(model, &rule.text)?,
                };
                Ok((same, rule.text.clone()))
            });
            // Two of them can be the same rule.
            let same = same.collect::<Result<Vec<_>, String>>()?;
            let answers = answers.about(model, &self.run, &rules)?;
            Ok((same, lines, AnswersOfRun { log, answers }))
        });
        let (rules, lines, of_run) = match rules {
            Ok((rules, lines, of_run)) => (Some(rules), lines, Some(of_run)),
            Err(error) => {
                told.unsure(error);
                (None, vec![], None)
            }
        };
        let nothing = Answers::default();
        let answers = of_run.as_ref().map_or(&nothing, |of_run| &of_run.answers);

        let mut origins = BTreeMap::<_, Vec<_>>::new();
        for name in names {
            let lines = folder_in(&self.runs, &self.run, name).and_then(|folder| lines_in(&folder));
            let lines = lines
                .map_err(|error| told.unsure(error))
                .unwrap_or_default();
            let mut all = if *name == self.name {
                new.to_vec()
            } else {
                vec![]
            };
            add_new(&mut all, &contradictions_in(&lines));
            let known = all.len();
            let first = match lines.first().map(|line| &line.event) {
                Some(Event::Optimizes(first)) => Some(first),
                _ => None,
            };
            let again = first.and_then(|first| first.searched_again.as_ref());
            // A "proved" in this log contradicts the refusal too.
            let changed = again.map(|again| {
                told.refused.push((name.clone(), again.clone()));
                let mut answers = answers.without_refused(model, again);
                answers.add_refused(model, again, 0, None);
                answers
            });
            let answers = changed.as_ref().unwrap_or(answers);
            add_new(
                &mut all,
                &answers.contradictions(model, &answers.read_another(model, &lines)),
            );
            if all.len() > known {
                let own = origins.entry(name.clone()).or_default();
                own.extend_from_slice(&all[known..]);
            }
            let first = first.map_or(&[][..], |first| &first.rules);
            for why in &all {
                let same = without_names(model, &why.rule);
                if let Err(error) = &same {
                    told.unsure(format!("{error}. The rule: {}", why.rule));
                }
                let with = |rule: &str| Contradiction {
                    reason: format!(
                        "Found in the optimization {name}, whose log is meant if this names no \
                         other: {}",
                        why.reason
                    ),
                    rule: rule.into(),
                    // The number of a line in another log.
                    earlier: None,
                    ..why.clone()
                };
                told.named.push(with(&why.rule));
                for rule in first {
                    // The own log has it already, or gets it with `known` above.
                    if let Some(origin) = &rule.optimization
                        && origin != name
                        && same.is_ok()
                        && without_names(model, &rule.text) == same
                    {
                        let all = origins.entry(origin.clone()).or_default();
                        all.push(with(&rule.text));
                    }
                }
                match (&rules, &same) {
                    (Some(rules), Ok(same)) => {
                        let all = rules.iter().filter(|(rule, _)| rule == same);
                        told.of_run.extend(all.map(|(_, text)| with(text)));
                    }
                    // Its proofs say whether it has the rule.
                    _ => in_proofs.push(with(&why.rule)),
                }
            }
            told.found.extend(all);
        }
        add_new(&mut in_proofs, &told.of_run[known_to_run..]);

        for (origin, all) in origins {
            let folder = folder_in(&self.runs, &self.run, &origin);
            let who = format!("the optimization {origin}");
            told.problems.extend(append_new(folder, &who, &all));
        }
        let folder = folder_of(&self.runs, &self.run);
        let who = format!("the log of the run {}", self.run);
        told.problems.extend(append_new(folder, &who, &told.of_run));
        if !in_proofs.is_empty() {
            let isa = &model.machine.name;
            let proofs = proofs_in(&files_of(&self.finished, isa, &self.run), isa);
            let (replaced, others) = replaced_in(model, &lines, &in_proofs);
            if !others.is_empty() {
                told.problems.extend(store(model, &others, &proofs));
            }
            if !replaced.is_empty() {
                // If the program was killed before it wrote the new files, the old ones have it.
                let (errors, missing) = store_in(model, &replaced, &proofs);
                told.problems.extend(not_stored(&errors));
                told.notes.extend((!missing.is_empty()).then(|| {
                    format!(
                        "the run {} has better rules now instead of `{}`, so its files do not have \
                         this contradiction. An earlier optimization can have used the old rule, so \
                         the contradiction still counts, and nobody may start from this run",
                        self.run,
                        missing.join("`, `")
                    )
                }));
            }
        }
        add_new(&mut in_proofs, &told.of_run);
        add_new(&mut in_proofs, &told.found);
        let run = (&*self.runs, &*self.run);
        let marked = mark_optimizations(model, run, &self.finished, &in_proofs);
        told.problems.extend(marked);
        // Only now: an optimization from before a refusal can have a "proved" about the old rule,
        // as for `--search-again` at a start.
        told.answers = of_run.map(|AnswersOfRun { log, answers }| AnswersOfRun {
            log,
            answers: answers.with_refusals(model, &self.run, &lines),
        });
        told
    }

    /// Q594, Q604 and Q605: what [`Self::tell`] has done, or an error if the log of the run or of
    /// any of its optimizations has a contradiction about one of these rules, or cannot be read.
    /// The rules are [`Rule::without_names`].
    fn ask_others(&self, model: &TargetModel, rules: &[Rule]) -> Result<Told, Against> {
        let name = full_name(&self.run, &self.name);
        let next = format!(
            "repair or move this log, and then use `vb final-rules {name}` or `--continue`"
        );
        self.ask_others_then(model, rules, &next)
    }

    /// The same. `next` says what to do if a log cannot be read.
    pub fn ask_others_then(
        &self,
        model: &TargetModel,
        rules: &[Rule],
        next: &str,
    ) -> Result<Told, Against> {
        let unknown = |error| Against {
            why: format!("nobody knows which other optimizations there are: {error}"),
            found: vec![],
            problems: vec![],
        };
        let names = optimizations_of(&self.runs, &self.run).map_err(unknown)?;
        let mut told = self.tell_without_hint(model, &names, &[]);
        let mut all = vec![];
        add_new(&mut all, &told.of_run);
        add_new(&mut all, &told.named);
        // One that cannot be read can be about any of them.
        all.retain(|why| {
            let same = without_names(model, &why.rule);
            same.map_or(true, |same| same.iter().any(|rule| rules.contains(rule)))
        });
        let why = match reason_of(&all) {
            None if told.is_unsure => {
                told.hint(next);
                format!(
                    "nobody knows whether the prover contradicts itself about one of them: a log \
                     of {} cannot be read",
                    self.run
                )
            }
            reason => {
                self.hint_at_start(&mut told);
                match reason {
                    Some(reason) => format!("there is a contradiction about one of them: {reason}"),
                    None => return Ok(told),
                }
            }
        };
        Err(Against {
            why,
            found: all,
            problems: told.problems,
        })
    }

    /// What an error adds to "are not written" if files of an earlier end are there. They can
    /// say "proved", because nobody can mark them if a log cannot be read.
    fn nor_use_old_files(&self, model: &TargetModel) -> &'static str {
        let name = full_name(&self.run, &self.name);
        let folder = files_of(&self.finished, &model.machine.name, &name);
        // One that nobody may look at can be there.
        match folder.try_exists().unwrap_or(true) {
            true => ", and nobody may use the files that are there",
            false => "",
        }
    }

    /// Q605 and Q619: an error if another optimization has found a contradiction about a rule
    /// that this one has now, before anybody works on it. Then `what` happens. A rule that it has
    /// replaced or removed since does not count, as for a start (Q483).
    fn may_use_rules(&self, model: &TargetModel, what: &str) -> Result<Vec<String>, String> {
        let lines = lines_in(&folder_in(&self.runs, &self.run, &self.name)?)?;
        let mut rules = vec![];
        for rule in rules_after(model, &lines)? {
            rules.extend(without_names(model, &rule.text)?);
        }
        let asked = self.ask_others(model, &rules);
        let told = asked.map_err(|why| why.explain(what))?;
        // This one has replaced the rule, but the log of the run has it now, and Q475 is about
        // all rules of the run.
        match reason_of(&told.of_run) {
            Some(why) => Err(also(why, told.problems)),
            None => Ok(told.problems),
        }
    }

    /// What new answers of this optimization are also compared with, if its start has replaced
    /// no rule: see [`Answers::without_refused`]. `known` are those that [`Self::tell`] has
    /// read, and count only if the log is still the same.
    fn answers_of_run(
        &self,
        model: &TargetModel,
        known: Option<AnswersOfRun>,
    ) -> Result<Answers, String> {
        let folder = folder_of(&self.runs, &self.run)?;
        let log = bytes_in(&folder)?;
        match known {
            Some(known) if known.log == log => Ok(known.answers),
            _ => Answers::of_run(model, &self.run, &lines_of(&folder, &log)?),
        }
    }
}

/// All optimizations of the run, also those that cannot be read: whoever reads them then gets
/// the error.
pub(crate) fn optimizations_of(runs: &Path, run: &str) -> Result<Vec<String>, String> {
    let folder = folder_of(runs, run)?;
    let explain = |error| format!("{}: {error}", folder.display());
    let mut names = vec![];
    for entry in fs::read_dir(&folder).map_err(explain)? {
        let entry = entry.map_err(explain)?;
        // `exists` would be false for a folder that nobody may open.
        let has_none = match fs::metadata(entry.path().join(log::FILE)) {
            Ok(_) => false,
            Err(error) => {
                matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory)
            }
        };
        if !has_none {
            names.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    names.sort();
    Ok(names)
}

/// Q577: writes contradictions into the files of all optimizations of this run that have the
/// rule, with any names. Files that do not have it stay as they are. Returns what was not
/// possible.
pub fn mark_optimizations(
    model: &TargetModel,
    (runs, run): (&Path, &str),
    finished: &Path,
    all: &[Contradiction],
) -> Vec<String> {
    if all.is_empty() {
        return vec![];
    }
    let isa = &model.machine.name;
    let mark = |name: &String| {
        let lines = lines_in(&folder_in(runs, run, name)?)?;
        let mut events = lines.iter().map(|line| &line.event);
        // As for the run. Before this line, the files are not its own.
        if !events.any(|event| matches!(event, Event::Writing { .. })) {
            return Ok(());
        }
        let proofs = proofs_in(&files_of(finished, isa, &full_name(run, name)), isa);
        // It can have been killed before it wrote them.
        if !proofs.try_exists().map_err(|error| error.to_string())? {
            return Ok(());
        }
        let (errors, _) = store_in(model, all, &proofs);
        match errors.is_empty() {
            true => Ok(()),
            false => Err(errors.join("; ")),
        }
    };
    let names = match optimizations_of(runs, run) {
        Ok(names) => names,
        Err(error) => {
            return vec![format!(
                "nobody knows whether files of an optimization of {run} have a rule of this: {error}"
            )];
        }
    };
    let problems = names.iter().filter_map(|name| {
        let error = mark(name).err()?;
        Some(format!(
            "the files of the optimization {name} may not say this, so nobody may use its rules: \
             {error}"
        ))
    });
    problems.collect()
}

/// See [`Rule::without_names`]. The steps of its proof do not count: a contradiction is about the
/// rule.
fn without_names(model: &TargetModel, text: &str) -> Result<Vec<Rule>, String> {
    let rules = RuleSet::parse(model, text)?.rules;
    Ok(rules.iter().map(Rule::without_names).collect())
}

/// The same for what was not possible.
fn add_problems(all: &mut Vec<String>, others: Vec<String>) {
    for other in others {
        if !all.contains(&other) {
            all.push(other);
        }
    }
}

/// The contradictions about rules that a later part of this run has replaced with better ones, and
/// then the others. A rule that the run also has under another name is none of the first ones.
fn replaced_in(
    model: &TargetModel,
    lines: &[Line],
    all: &[Contradiction],
) -> (Vec<Contradiction>, Vec<Contradiction>) {
    // Whatever cannot be read counts as not replaced.
    let read = |rules: Result<Vec<Logged>, String>| {
        let rules = rules.unwrap_or_default().into_iter();
        let same = rules.filter_map(|rule| without_names(model, &rule.text).ok());
        same.collect::<Vec<_>>()
    };
    let (now, ever) = (
        read(rules_after(model, lines)),
        read(rules_of_run(model, lines)),
    );
    let is_replaced = |why: &Contradiction| {
        let same = without_names(model, &why.rule);
        same.is_ok_and(|same| ever.contains(&same) && !now.contains(&same))
    };
    all.iter().cloned().partition(is_replaced)
}

/// Adds those that are not there yet.
fn add_new(all: &mut Vec<Contradiction>, others: &[Contradiction]) {
    for other in others {
        if !all.iter().any(|known| known.is_same(other)) {
            all.push(other.clone());
        }
    }
}

/// Writes those contradictions into the log in this folder that it does not have. Returns why
/// this was not possible.
fn append_new(folder: Result<PathBuf, String>, who: &str, all: &[Contradiction]) -> Option<String> {
    let new = |lines: &[Line]| {
        let mut known = contradictions_in(lines);
        let count = known.len();
        add_new(&mut known, all);
        known.split_off(count)
    };
    let append = |folder: PathBuf| {
        // Nobody has to stop if there is nothing new. This also never makes a folder.
        if new(&lines_in(&folder)?).is_empty() {
            return Ok(());
        }
        let (mut log, lines) = Log::open(&folder)?;
        match new(&lines) {
            new if new.is_empty() => Ok(()),
            new => log.append(Event::Contradicted(new)).map(|_| ()),
        }
    };
    if all.is_empty() {
        return None;
    }
    let error = folder.and_then(append).err()?;
    let rules: Vec<_> = all.iter().map(|why| &*why.rule).collect();
    Some(format!(
        "{who} does not know this yet, so nobody may use its rules: {error}. The rules: {}",
        rules.join("\n")
    ))
}

/// The lines of a log. Nobody has to stop for this.
pub fn lines_in(folder: &Path) -> Result<Vec<Line>, String> {
    lines_of(folder, &bytes_in(folder)?)
}

/// The whole log in this folder.
pub(crate) fn bytes_in(folder: &Path) -> Result<Vec<u8>, String> {
    let file = folder.join(log::FILE);
    fs::read(&file).map_err(|error| format!("{}: {error}", file.display()))
}

/// The lines of this log, which is from this folder.
pub(crate) fn lines_of(folder: &Path, log: &[u8]) -> Result<Vec<Line>, String> {
    let explain = |error| format!("{}: {error}", folder.join(log::FILE).display());
    log::parse(log::complete(log)).map_err(explain)
}

/// [`not_again`] for the log of a finished run. Its files and those of its optimizations get the
/// contradictions too. Returns the error.
pub(crate) fn run_not_again(
    model: &TargetModel,
    log: &mut Log,
    (runs, run): (&Path, &str),
    finished: &Path,
    why: NotAgain,
) -> String {
    let isa = &model.machine.name;
    let found = why.contradictions().to_vec();
    let proofs = proofs_in(&files_of(finished, isa, run), isa);
    let (reason, problem) = not_again(model, log, Some(&proofs), why);
    let marked = mark_optimizations(model, (runs, run), finished, &found);
    also(reason, problem.into_iter().chain(marked))
}

/// The rules that the optimization `name` starts with, proved again, and where they are from, by
/// their text.
fn start_from<'m>(
    cases: &Arc<KnownCases<'m>>,
    name: &str,
    base: &Base,
    settings: &Settings,
    options: &Options,
    others: &Answers,
) -> Result<(Event, Rules<'m>, BTreeMap<String, Origin>), String> {
    let model = cases.model;
    let isa = &model.machine.name;
    let &Base {
        runs, run, from, ..
    } = base;
    // Also if its rules are not the start: it must be right too. While its log is open, nobody
    // can continue the run.
    let mut of_run = read_run(isa, &folder_of(runs, run)?, run)?;
    let stopped = match from {
        Some(name) => Some(read_stopped(isa, runs, (run, name))?),
        None => None,
    };
    let (_, lines) = stopped.as_ref().unwrap_or(&of_run);
    let rules = rules_after(model, lines)?;
    let mut answers = others.read_another(model, lines);
    let replacement = match &options.search_again {
        Some(old) => search_again(model, (run, name), (lines, &rules), old, &answers, settings)?,
        None => None,
    };
    let steps = rules
        .iter()
        .filter_map(|rule| Some((rule.name.clone(), rule.steps_text(model)?)));
    let steps = steps.collect();
    let earlier = match lines.first().map(|line| &line.event) {
        Some(Event::Optimizes(first)) => first.searched_again.clone(),
        _ => None,
    };
    let mut first = Optimizes {
        isa: isa.clone(),
        run: run.into(),
        from: from.map(Into::into),
        proof_seconds: settings.proof_limit.as_secs_f64(),
        question_seconds: model.question_limit.as_secs_f64(),
        prover: ::search::Versions::current(),
        versions: options.versions.clone(),
        has_areas: options.has_areas,
        rules: start_rules(rules, lines, from)?,
        steps,
        programs: options.measuring.as_ref().map(Measuring::names),
        numbers: vec![],
        left_out: options
            .measuring
            .as_ref()
            .map_or(vec![], |chosen| chosen.left_out.clone()),
        not_checked: match options.measuring {
            Some(_) => vec![],
            None => vec!["whether all programs are right with these rules".into()],
        },
        searched_again: earlier,
        tries_start_rules: options.measuring.is_some()
            && from.is_none()
            && !options.keeps_start_rules,
        shows_shares: options.shows_shares,
        questions: Questions::default(),
    };
    let is_replaced = replacement.is_some();
    if let Some(replacement) = replacement {
        replacement.put_into(&mut first);
    }
    let known = [(from, &lines[..]), (None, &of_run.1[..])];
    let origins = origins_by_text(model, name, (0, &first), &read_logs(runs, run, &known))?;
    let costs = "the costs of `rewrite` rules, and whether programs outside of the benchmark get \
                 slower if a rule is removed, because the tool does not compare that yet";
    first.not_checked.push(costs.into());
    let line = Line {
        number: 0,
        milliseconds: 0,
        event: Event::Optimizes(Box::new(first.clone())),
    };
    answers.extend(others.clone());
    let restored = Rules::restore(cases, &[line], &mut answers, settings);
    let (rules, questions) = restored.map_err(|why| {
        let found = why.contradictions().to_vec();
        let (Some((mut log, _)), Some(from)) = (stopped, from) else {
            return run_not_again(model, &mut of_run.0, (runs, run), base.finished, why);
        };
        // `tell` changes its file.
        let (reason, problem) = not_again(model, &mut log, None, why);
        // The next step opens it.
        drop(of_run);
        let told = base.place(from).tell(model, &[from.into()], &found);
        also(reason, problem.into_iter().chain(told.problems))
    })?;
    if let Some(old) = options.search_again.as_ref().filter(|_| !is_replaced) {
        return Err(format!(
            "the rule `{old}` is proved again, so nothing has to be searched. Start without \
             --search-again"
        ));
    }
    let (list, _) = review(cases, &rules.marked()).map_err(|(_, error)| error)?;
    let missing = missing(&list);
    if !missing.is_empty() {
        return Err(format!(
            "an optimization needs a run with all required rules: {}",
            missing.join("; ")
        ));
    }
    first.questions = questions;
    Ok((Event::Optimizes(Box::new(first)), rules, origins))
}

/// An error if the log has areas or submissions that this version of the tool cannot read.
fn readable(model: &TargetModel, lines: &[Line]) -> Result<(), String> {
    let mut calls = BTreeMap::new();
    let mut areas = vec![];
    for line in lines {
        let wrong = |line: u64, error: &str| format!("line {} of the log: {error}", line + 1);
        let explain = |error: &str| wrong(line.number, error);
        let read = |line: u64, text: &str| {
            RuleSet::split(model, text).map_err(|error| wrong(line, &String::from(error)))
        };
        match &line.event {
            Event::Called {
                call: Call::SubmitChange(arguments),
                ..
            } => {
                calls.insert(line.number, arguments);
            }
            Event::Optimization(Happened::Submitted { call, replaced, .. }) => {
                let submitted = calls.get(call);
                let submitted = submitted.ok_or_else(|| explain("it submits nothing"))?;
                // The rules and their steps are in the line of the call.
                let rules = read(*call, &submitted.rules)?;
                submitted
                    .blocks(model, &rules)
                    .map_err(|error| wrong(*call, &format!("`proofs`: {error}")))?;
                for old in replaced {
                    read(line.number, &old.text)?;
                }
            }
            Event::Optimization(happened) if leading::follow_areas(&mut areas, happened) => {
                Areas::new(model, true, areas.clone()).map_err(|error| explain(&error))?;
            }
            _ => {}
        }
    }
    Ok(())
}

/// The start of an optimization of this run, from the first line of its log.
fn started<'e>(
    lines: &'e [Line],
    isa: &str,
    (run, name): (&str, &str),
) -> Result<&'e Optimizes, String> {
    let start = match lines.first().map(|line| &line.event) {
        Some(Event::Optimizes(start)) => start,
        Some(_) => return Err(format!("{name} is no optimization")),
        None => return Err(format!("the optimization {name} has not started")),
    };
    check_isa(lines, isa, name)?;
    if start.run != run {
        return Err(format!("{name} belongs to the run {}", start.run));
    }
    Ok(start)
}

/// Why an optimization cannot continue from this log.
fn may_continue<'e>(
    lines: &'e [Line],
    isa: &str,
    (run, name): (&str, &str),
    options: &Options,
) -> Result<&'e Optimizes, String> {
    let start = started(lines, isa, (run, name))?;
    if start.has_areas != options.has_areas {
        return Err(format!(
            "{name} started {} areas, and this cannot change",
            if start.has_areas { "with" } else { "without" }
        ));
    }
    if let Some(wanted) = &options.search_again {
        let replaced = start.searched_again.as_ref().map(|again| &again.old_name);
        if replaced != Some(wanted) {
            let what = replaced.map_or("without --search-again".into(), |old| {
                format!("with --search-again {old}")
            });
            return Err(format!(
                "{name} started {what}, and this cannot change. Now it is --search-again {wanted}"
            ));
        }
    }
    if options.keeps_start_rules && start.tries_start_rules {
        return Err(format!(
            "{name} started without --keep-start-rules, and this cannot change"
        ));
    }
    if options.shows_shares && !start.shows_shares {
        return Err(format!(
            "{name} started without --with-shares, and this cannot change"
        ));
    }
    let programs = options.measuring.as_ref().map(Measuring::names);
    if start.programs != programs {
        let what = |programs: &Option<Vec<String>>| match programs {
            None => "without measuring".into(),
            Some(programs) => format!("with {}", programs.join(", ")),
        };
        return Err(format!(
            "{name} started {}, and this cannot change. Now it is {}",
            what(&start.programs),
            what(&programs)
        ));
    }
    let all: BTreeSet<_> = start
        .versions
        .keys()
        .chain(options.versions.keys())
        .collect();
    let changed = all.into_iter().filter_map(|what| {
        let version = |versions: &BTreeMap<String, String>| match versions.get(what) {
            Some(version) => version.clone(),
            None => "nothing".into(),
        };
        let (old, new) = (version(&start.versions), version(&options.versions));
        (old != new).then(|| format!("{what} was {old}, and is {new} now"))
    });
    let changed: Vec<_> = changed.collect();
    match changed.is_empty() {
        true => Ok(start),
        false => Err(format!(
            "{name} cannot continue, because its measurements would not fit together: {}",
            changed.join("; ")
        )),
    }
}

/// What measures in this folder, after somebody has locked its log.
fn measure_in<'m>(
    model: &'m TargetModel<'m>,
    folder: &Path,
    measuring: &Measuring,
) -> Result<(Trials<'m>, Measurer<'m>), String> {
    let compiler = measuring.compiler.clone();
    Ok((
        Trials::new(model, folder.join(COMPILER), compiler, true),
        Measurer::new(model, folder, measuring)?,
    ))
}

impl<'m> Optimization<'m> {
    /// Q317: tells the run about each contradiction that the logs already have, and completes
    /// what a stop of the program has left out. An error if this one can then not start, or not
    /// continue. Otherwise, it gives what could not be written, and the caller must show this. A
    /// start looks at all optimizations of the run. The functions below do this too, but do not
    /// show anything, and a caller that checks something else first must call it before that.
    pub fn tell_run(
        model: &TargetModel,
        runs: &Path,
        (run, name): (&str, &str),
        finished: &Path,
        beginning: Beginning,
    ) -> Result<Vec<String>, String> {
        let told = Self::tell_first(model, runs, (run, name), finished, beginning)?;
        Ok(told.problems)
    }

    /// The same, with everything that [`Place::tell`] has found.
    fn tell_first(
        model: &TargetModel,
        runs: &Path,
        (run, name): (&str, &str),
        finished: &Path,
        beginning: Beginning,
    ) -> Result<Told, String> {
        let base = Base {
            runs,
            run,
            from: None,
            finished,
        };
        let place = base.place(name);
        let is_continued = beginning == Beginning::Continue;
        let (names, folder, who) = if is_continued {
            (vec![name.into()], folder_in(runs, run, name)?, name.into())
        } else {
            log_of(runs, run)?;
            // Any of them can know what the run has not heard yet (Q483).
            (
                optimizations_of(runs, run)?,
                folder_of(runs, run)?,
                format!("the run {run}"),
            )
        };
        // Nobody can read the rules of another ISA. `tell` gives the error for a log that
        // cannot be read.
        if let Ok(lines) = lines_in(&folder) {
            check_isa(&lines, &model.machine.name, &who)?;
        }
        let mut told = place.tell(model, &names, &[]);
        let why = match is_continued && !told.found.is_empty() {
            true => reason_of(&told.found),
            // One about any rule of the run counts, also when this one continues (Q475).
            false => reason_of(&told.of_run),
        };
        let why = match why {
            Some(why) => why,
            // Q484. When one continues, `may_use_rules` says which log cannot be read.
            None if told.is_unsure && !is_continued => {
                format!("nobody knows whether the prover contradicts itself about a rule of {run}")
            }
            None => {
                let full = full_name(run, name);
                let more = match beginning {
                    Beginning::Continue => {
                        let old = place.nor_use_old_files(model);
                        let what = format!(
                            "{full} does not go on with its rules, and its final rules are not \
                             written{old}"
                        );
                        place.may_use_rules(model, &what)?
                    }
                    // If there is no such log, `read_stopped` says so.
                    Beginning::Start { from: Some(from) } if names.iter().any(|n| n == from) => {
                        let what = format!(
                            "{full} does not start with the rules of {}",
                            full_name(run, from)
                        );
                        base.place(from).may_use_rules(model, &what)?
                    }
                    Beginning::Start { .. } => vec![],
                };
                add_problems(&mut told.problems, more);
                return Ok(told);
            }
        };
        Err(also(why, told.problems))
    }

    /// Starts one from the finished run `run`. It becomes the folder `name` inside of that of
    /// the run. `finished` is the folder that [`crate::Run::finish`] got.
    ///
    /// If it measures, this builds LLVM and runs all programs with the rules of the run. It
    /// does not start if one of them fails.
    pub fn start(
        model: &'m TargetModel<'m>,
        runs: &Path,
        (run, name): (&str, &str),
        finished: &Path,
        settings: Settings,
        options: Options,
    ) -> Result<Self, String> {
        let base = Base {
            runs,
            run,
            from: None,
            finished,
        };
        Self::start_with(model, name, &base, settings, options)
    }

    /// The same, but it starts with the rules that the stopped optimization `from` of the same
    /// run has accepted. The log says so, because this one does not count in comparisons. This
    /// saves the work if `from` cannot continue, for example because of a corrected simulator.
    pub fn start_after(
        model: &'m TargetModel<'m>,
        runs: &Path,
        (run, from, name): (&str, &str, &str),
        finished: &Path,
        settings: Settings,
        options: Options,
    ) -> Result<Self, String> {
        if from == name {
            return Err(format!("{name} cannot start from itself"));
        }
        let base = Base {
            runs,
            run,
            from: Some(from),
            finished,
        };
        Self::start_with(model, name, &base, settings, options)
    }

    /// An error if the run does not have a rule with this name at its end. This is fast, so a
    /// caller can ask before everything else.
    pub fn has_rule(model: &TargetModel, runs: &Path, run: &str, rule: &str) -> Result<(), String> {
        let rules = rules_after(model, &lines_in(&folder_of(runs, run)?)?)?;
        match rules.iter().any(|known| known.name == rule) {
            true => Ok(()),
            false => Err(format!("the run {run} has no rule named `{rule}`")),
        }
    }

    fn start_with(
        model: &'m TargetModel<'m>,
        name: &str,
        base: &Base,
        settings: Settings,
        options: Options,
    ) -> Result<Self, String> {
        let folder = folder_in(base.runs, base.run, name)?;
        if let Some(rule) = &options.search_again {
            if base.from.is_some() {
                return Err("a rule is only searched again for a start from the run itself".into());
            }
            Self::has_rule(model, base.runs, base.run, rule)?;
        }
        // One that cannot be read gives its error below.
        if let Ok(lines) = lines_in(&folder_of(base.runs, base.run)?) {
            is_no_part(&lines, (base.run, name))?;
        }
        // Opening a log makes the folder, so this must know that there is a run.
        let names = (base.run, name);
        let beginning = Beginning::Start { from: base.from };
        let told = Self::tell_first(model, base.runs, names, base.finished, beginning)?;
        let mut of_run = base.place(name).answers_of_run(model, told.answers)?;
        for (other, again) in &told.refused {
            let log = format!("{}/{other}", base.run);
            of_run.add_refused(model, again, 0, Some(&log));
        }
        let mut measuring = None;
        let mut notes = vec![];
        let mut again = None;
        let mut origins = BTreeMap::new();
        let begin = |cases: &Arc<KnownCases<'m>>| {
            let (mut first, rules, from) =
                start_from(cases, name, base, &settings, &options, &of_run)?;
            origins = from;
            if let Some(chosen) = &options.measuring {
                let (trials, measurer) = measuring.insert(measure_in(model, &folder, chosen)?);
                let numbers = measurer.start(trials, &rules, &mut notes)?;
                if let Event::Optimizes(first) = &mut first {
                    first.numbers = numbers;
                }
            }
            if let Event::Optimizes(first) = &first {
                again.clone_from(&first.searched_again);
            }
            Ok((first, rules))
        };
        let mut opened = Self::open_with(
            model,
            folder.clone(),
            &full_name(base.run, name),
            settings.clone(),
            begin,
        )?;
        let of_run = match &again {
            Some(again) => of_run.without_refused(model, again),
            None => of_run,
        };
        // No agent has asked anything yet.
        opened.locked()?.answers.extend(of_run);
        opened.harness.options = Some(options);
        opened.harness.place = Some(base.place(name));
        opened.harness.origins = origins;
        opened.measure_with(measuring);
        opened.note_compiler(None, notes)?;
        Ok(opened)
    }

    /// Continues one, whenever it stopped. Its accepted rules are proved again here, and those
    /// of its submissions with [`Self::work`].
    pub fn resume(
        model: &'m TargetModel<'m>,
        runs: &Path,
        (run, name): (&str, &str),
        finished: &Path,
        settings: Settings,
        mut options: Options,
    ) -> Result<Self, String> {
        let mut shows_shares = false;
        let may_continue = |lines: &[Line]| {
            let start = may_continue(lines, &model.machine.name, (run, name), &options)?;
            shows_shares = start.shows_shares;
            Ok(())
        };
        let opened = Self::open_if(model, runs, (run, name), finished, settings, may_continue)?;
        options.shows_shares = shows_shares;
        opened.let_go_on(options)
    }

    /// Opens one only to write its rules with [`Self::finish`] or [`Self::write_unfinished`], if
    /// `may_end` has no reason against its log. Nobody can work on it, so nothing is measured, and
    /// it does not matter whether the compiler or the simulator has changed (Q576).
    pub fn reopen_at_end(
        model: &'m TargetModel<'m>,
        runs: &Path,
        names: (&str, &str),
        finished: &Path,
        settings: Settings,
        may_end: impl FnOnce(&[Line]) -> Result<(), String>,
    ) -> Result<Self, String> {
        Self::open_if(model, runs, names, finished, settings, may_end)
    }

    /// Opens the log of one that has started, and proves its accepted rules again.
    fn open_if(
        model: &'m TargetModel<'m>,
        runs: &Path,
        (run, name): (&str, &str),
        finished: &Path,
        settings: Settings,
        may_open: impl FnOnce(&[Line]) -> Result<(), String>,
    ) -> Result<Self, String> {
        let folder = folder_in(runs, run, name)?;
        let isa = &model.machine.name;
        let base = Base {
            runs,
            run,
            from: None,
            finished,
        };
        let place = base.place(name);
        let told = Self::tell_first(model, runs, (run, name), finished, Beginning::Continue)?;
        let mut origins = BTreeMap::new();
        let may_continue = |lines: &[Line]| {
            let start = started(lines, isa, (run, name))?;
            may_open(lines)?;
            let first = (lines[0].number, start);
            origins = origins_by_text(model, name, first, &read_logs(runs, run, &[]))?;
            readable(model, lines)?;
            let of_run = place.answers_of_run(model, told.answers)?;
            Ok(match &start.searched_again {
                Some(again) => of_run.without_refused(model, again),
                None => of_run,
            })
        };
        let tell = |new: &[Contradiction]| place.tell(model, &[name.into()], new).problems;
        let (mut opened, unanswered) = Self::open_again_if(
            model,
            folder,
            &full_name(run, name),
            finished,
            settings,
            may_continue,
            tell,
        )?;
        opened.harness.place = Some(place);
        opened.harness.origins = origins;
        opened.answer_rest(unanswered)?;
        Ok(opened)
    }

    /// Prepares what the agents need after [`Self::open_if`].
    fn let_go_on(mut self, options: Options) -> Result<Self, String> {
        let measuring = options.measuring.as_ref();
        let measuring = measuring.map(|chosen| measure_in(self.model, &self.folder, chosen));
        self.measure_with(measuring.transpose()?);
        self.harness.options = Some(options);
        if self.state()?.why_ended().is_some() {
            return Ok(self);
        }
        // The program can have stopped after an answer that did not arrive.
        let unsure: Vec<_> = {
            let state = self.state()?;
            let agents = state.own.agents.iter();
            let unsure = agents.filter(|(name, agent)| {
                !agent.answered.is_empty() || state.own.lead.is_refusal_unheard(name)
            });
            unsure.map(|(name, _)| name.clone()).collect()
        };
        unsure
            .iter()
            .try_for_each(|agent| self.process_stopped(agent, false))?;
        // It may have read a question without an answer to it.
        self.state()?.own.ask_again();
        Ok(self)
    }

    /// What the first line of its log says about [`Options::shows_shares`]. Whoever writes the
    /// instructions or lists the tools must ask this, so that they fit what the tools do.
    pub fn shows_shares(&self) -> bool {
        self.harness.options().shows_shares
    }

    /// What calculates for its checks, so that they have a limit. The same one for the whole
    /// program.
    pub fn calculate_with(&mut self, calculations: &Arc<Calculations<'m>>) {
        self.harness.calculations = Some(Arc::clone(calculations));
    }

    /// What could not be written about contradictions of other rules when the files were last
    /// written. The caller must show this.
    pub fn not_told(&self) -> Vec<String> {
        self.harness.not_told.lock().unwrap().clone()
    }

    /// How many calculations still go on that were given up. Only the end of the program ends
    /// them.
    pub fn given_up(&self) -> usize {
        let calculations = self.harness.calculations.as_ref();
        calculations.map_or(0, |all| all.given_up())
    }

    fn measure_with(&mut self, measuring: Option<(Trials<'m>, Measurer<'m>)>) {
        if let Some((trials, measurer)) = measuring {
            self.trials = Some(trials);
            self.harness.measurer = Some(measurer);
        }
    }

    /// The state for something that changes it.
    fn going_on(&self) -> Result<MutexGuard<'_, State<'m, Improvement<'m>>>, String> {
        let state = self.locked()?;
        match state.why_ended() {
            Some(why) => Err(why),
            None => Ok(state),
        }
    }

    /// The state for an agent that still works.
    fn working(&self, agent: &str) -> Result<MutexGuard<'_, State<'m, Improvement<'m>>>, String> {
        let state = self.going_on()?;
        let found = state.own.agents.get(agent);
        match found.ok_or(text("no agent"))?.gone {
            Some(why) => Err(why.into()),
            None => Ok(state),
        }
    }

    fn log(
        &self,
        state: &mut State<'m, Improvement<'m>>,
        happened: Happened,
    ) -> Result<u64, String> {
        state.record(self.model, Event::Optimization(happened))
    }

    // What the runner and the orchestrator do.

    /// An agent begins to work on this area, or without one as the orchestrator. Nobody had
    /// its name before. After a restart, it goes on without this.
    pub fn begin(&self, agent: &str, area: Option<&str>) -> Result<(), String> {
        let mut state = self.going_on()?;
        if state.own.start_rules.go_on() {
            return Err("the tool has not tried all rules of the start yet".into());
        }
        state.own.is_new(agent)?;
        match area {
            None if state.own.orchestrator().is_some() => {
                return Err("there is an orchestrator already".into());
            }
            Some(area) if !state.own.has_area(area) => {
                return Err(format!("there is no area named `{area}`"));
            }
            _ => {}
        }
        let ideas = area.map(|area| state.own.ideas_for(self.model, agent, area));
        let began = Happened::Began {
            agent: agent.into(),
            area: area.map(String::from),
            ideas: ideas.unwrap_or_default(),
        };
        self.log(&mut state, began)?;
        Ok(())
    }

    /// What this agent, or the one before it, got from earlier rounds, without what is accepted
    /// already.
    pub fn ideas(&self, agent: &str) -> Result<Vec<Idea>, String> {
        let state = self.state()?;
        let own = state.own.submissions.values();
        let handed = own
            .filter(|idea| idea.first_agent.is_some() && idea.agent == agent && !idea.is_accepted);
        let ideas = handed.map(|idea| Idea {
            submission: idea.number,
            note: idea.note.text.clone(),
        });
        let mut ideas: Vec<_> = ideas.collect();
        ideas.sort_by_key(|idea| idea.submission);
        Ok(ideas)
    }

    /// `new` begins, and continues the work of `old`, which works no more. It gets the area,
    /// the notes and the submissions with their numbers. A new orchestrator gets all open
    /// questions.
    pub fn take_over(&self, old: &str, new: &str) -> Result<(), String> {
        let mut state = self.working(old)?;
        state.own.is_new(new)?;
        let happened = Happened::TookOver {
            old: old.into(),
            new: new.into(),
        };
        self.log(&mut state, happened)?;
        Ok(())
    }

    /// The process of this agent has stopped, and perhaps another one continues. That one gets
    /// all news again whose arrival is not sure, and no call of the old one takes them.
    /// `by_itself`: the agent had nothing more to do, and nobody stopped it.
    pub fn process_stopped(&self, agent: &str, by_itself: bool) -> Result<(), String> {
        let mut state = self.state()?;
        if state.own.agents.contains_key(agent) {
            let agent = agent.into();
            self.log(&mut state, Happened::ProcessStopped { agent, by_itself })?;
            state.bell.ring();
        }
        Ok(())
    }

    /// Ends the work of all agents except the orchestrator. What is not proved by then is
    /// refused, except submissions that wait because of their costs.
    pub fn end_round(&self) -> Result<(), String> {
        let mut state = self.going_on()?;
        let by = RoundEndedBy::Runner;
        self.log(&mut state, Happened::RoundEnded { by })?;
        Ok(())
    }

    /// Replaces all areas. After an error, the old ones stay.
    pub fn change_areas(&self, areas: Vec<Area>) -> Result<(), String> {
        let mut state = self.going_on()?;
        self.set_areas(&mut state, areas)
    }

    fn set_areas(
        &self,
        state: &mut State<'m, Improvement<'m>>,
        areas: Vec<Area>,
    ) -> Result<(), String> {
        // This has the same checks, and following the log cannot fail.
        Areas::new(self.model, true, areas.clone())?;
        self.log(state, Happened::AreasSet { areas })?;
        Ok(())
    }

    /// All that the orchestrator has not answered, the oldest first.
    pub fn questions(&self) -> Result<Vec<OpenQuestion>, String> {
        let state = self.state()?;
        Ok(state.own.shown_questions(self.model))
    }

    /// The orchestrator answers one of them. The reason is only for the log.
    pub fn decide(&self, question: u64, is_allowed: bool, reason: &str) -> Result<(), String> {
        let mut state = self.going_on()?;
        let own = &state.own;
        let found = own.questions.get(&question);
        let found = found.ok_or_else(|| fill("no question", &[("number", &question)]))?;
        if let Question::Asked {
            about: Asked::RefusedIdea { submission },
            ..
        } = &found.1
            && is_allowed
        {
            // Also a rule that the orchestrator would be asked about next.
            let is_left = |decision: &Decision| decision.heard() != Some(Heard::InScope);
            let decisions = own.decisions(self.model, *submission);
            let left = own.submissions[submission].named(&decisions, is_left);
            if !left.is_empty() {
                let rules = quoted(&left);
                return Err(fill("change areas first", &[("rules", &rules)]));
            }
        }
        if let Question::Asked {
            about: Asked::AreaTooLarge,
            agent,
            entries,
            ..
        } = &found.1
            && is_allowed
            && own.entries_of(own.area_of(agent)) == entries
        {
            return Err(text("change list first").into());
        }
        let about = match found {
            (line, Question::Asked { .. }) => DecidedAbout::Asked { line: *line },
            (
                _,
                Question::Rule {
                    submission,
                    edit,
                    part,
                },
            ) => DecidedAbout::Rule {
                submission: *submission,
                edit: *edit,
                part: *part,
            },
        };
        let happened = Happened::Decided {
            question,
            about,
            is_allowed,
            reason: reason.into(),
        };
        self.log(&mut state, happened)?;
        Ok(())
    }

    /// The notes of all agents with their texts, also of earlier rounds. Only for the
    /// orchestrator.
    pub fn all_notes(&self) -> Result<Vec<NoteOf>, String> {
        let state = self.state()?;
        let notes = state.own.notes.iter().map(|((agent, name), text)| NoteOf {
            agent: agent.clone(),
            area: state.own.agents[agent].area.clone().unwrap_or_default(),
            name: name.clone(),
            text: Some(text.clone()),
        });
        Ok(notes.collect())
    }

    /// What has happened for this agent since the last time. Without anything new, this waits
    /// until there is something, at most this long. An error at once if the run stops or if
    /// another agent takes over.
    ///
    /// The next call of this or of a tool says that the agent got the news. If the program is
    /// killed before that, it gets them again.
    pub fn news(&self, agent: &str, wait: Duration) -> Result<Vec<News>, String> {
        self.hear(agent)?;
        self.wait_for(wait, || {
            let news = self.take_news(u64::MAX, agent)?;
            Ok((!news.is_empty()).then_some(news))
        })
        .map(Option::unwrap_or_default)
    }

    /// Asks again after each change, until there is an answer or this time is over. An error if
    /// the runner stops first.
    fn wait_for<T>(
        &self,
        most: Duration,
        mut ask: impl FnMut() -> Result<Option<T>, String>,
    ) -> Result<Option<T>, String> {
        let start = Instant::now();
        loop {
            let count = self.bell.count();
            let left = most.saturating_sub(start.elapsed());
            match ask()? {
                None if self.harness.outside().is_stopping && !left.is_zero() => {
                    return Err(text("stopping").into());
                }
                None if !left.is_zero() => self.bell.wait(count, left),
                answer => return Ok(answer),
            }
        }
    }

    /// The agent goes on, so it got the last news.
    fn hear(&self, agent: &str) -> Result<(), String> {
        let mut state = self.working(agent)?;
        let Agent { news, given, .. } = &state.own.agents[agent];
        let (line, question) = *given;
        let mut places = news.iter().map(place);
        if places.clone().any(|at| at <= *given) {
            let has_more = places.any(|at| at.0 == line && at > *given);
            let happened = Happened::Heard {
                agent: agent.into(),
                line,
                question: has_more.then_some(question),
            };
            self.log(&mut state, happened)?;
        }
        Ok(())
    }

    /// Nothing for a call, known by its line, of a process that has stopped since.
    fn take_news(&self, call: u64, agent: &str) -> Result<Vec<News>, String> {
        Ok(self.news_in(&mut *self.working(agent)?, call, agent))
    }

    /// As many of the news as fit into one answer, so the rest comes with the next call.
    fn news_in(&self, state: &mut State<'m, Improvement<'m>>, call: u64, agent: &str) -> Vec<News> {
        let own = &state.own;
        if call < own.agents[agent].stopped {
            return vec![];
        }
        let mut given = own.agents[agent].given;
        let (mut news, mut left) = (vec![], self.settings.shown_characters);
        let mut unheard = vec![];
        for new in own.unread(agent) {
            if let Some(shown) = own.show(self.model, &new.1) {
                // With a comma or a bracket.
                let length = shown_length(&shown) + 1;
                // None is longer alone, see `is_short_question`. But nothing may block the
                // others.
                if length >= left && !news.is_empty() {
                    break;
                }
                left = left.saturating_sub(length);
                news.push(shown);
            } else if let Item::Waits(submission) = new.1 {
                unheard.push(submission);
            }
            given = place(new);
        }
        if let Some(agent) = state.own.agents.get_mut(agent) {
            agent.given = given;
        }
        for submission in unheard {
            if let Some(submission) = state.own.submissions.get_mut(&submission) {
                submission.is_unheard = submission.is_waking;
            }
        }
        news
    }

    // The tools of the agents.

    fn answer_tool(
        &self,
        number: u64,
        agent: &str,
        call: Call,
        notes: &mut Notes,
    ) -> Result<Answer, String> {
        let (leads, is_reporter) = {
            let state = self.locked()?;
            let agent = &state.own.agents[agent];
            (agent.area.is_none(), agent.is_reporter)
        };
        Ok(match (leads, call) {
            (_, Call::FindInstructions(arguments)) if !is_reporter => {
                let list = Arc::clone(&self.state()?.own.list);
                self.find(&arguments, &list.instructions)?
            }
            // It is in the log. The number of its line would show how much others do.
            (_, Call::Report(_)) if !is_reporter => Answer::Done(Done { is_done: true }),
            (true, Call::Overview(arguments)) => self.overview(agent, is_reporter, &arguments)?,
            (true, Call::ListAllRules(ListAllRulesArguments { pattern, after })) => {
                self.list_rules(None, pattern.as_deref(), after.as_deref(), is_reporter)?
            }
            (_, Call::TimeShares(arguments)) if !is_reporter && self.shows_shares() => {
                self.time_shares(&arguments)?
            }
            (_, Call::PatternCycles(arguments)) if !is_reporter && self.shows_shares() => {
                self.pattern_cycles(&arguments)?
            }
            (true, Call::ReadAllNotes(arguments)) => self.read_all_notes(&arguments)?,
            (true, Call::WriteReport(arguments)) if is_reporter => {
                self.hand_in(agent, arguments)?
            }
            (true, Call::StartAgent(arguments)) if !is_reporter => {
                self.start_agent(agent, arguments)?
            }
            (true, Call::WaitForNews(_)) if !is_reporter => self.wait_for_news(number, agent)?,
            (true, Call::ChangeAreas(arguments)) if !is_reporter => {
                self.change_lists(agent, arguments)?
            }
            (true, Call::Decide(arguments)) if !is_reporter => self.answer_question(&arguments)?,
            (true, Call::EndRound(_)) if !is_reporter => self.leave_round(agent)?,
            (true, Call::EndRun(arguments)) if !is_reporter => {
                self.end_run(number, agent, arguments)?
            }
            (false, Call::Submissions(arguments)) => self.show(number, agent, &arguments)?,
            (false, Call::ListAreas(arguments)) => self.list_areas(agent, &arguments)?,
            (false, Call::ListRules(arguments)) => {
                let ListRulesArguments {
                    pattern,
                    after,
                    others,
                } = arguments;
                let agent = Some((agent, others));
                self.list_rules(agent, pattern.as_deref(), after.as_deref(), false)?
            }
            (false, Call::Check(arguments)) => self.check_or_run(arguments, notes)?,
            (false, Call::Compile(arguments)) => self.compile(number, &arguments)?,
            (false, Call::SubmitChange(arguments)) => {
                self.submit(number, agent, arguments, notes)?
            }
            (false, Call::Accept(AcceptArguments { submission, .. })) => {
                self.accept(number, agent, submission, WAIT, notes)?
            }
            (false, Call::WriteNotes(arguments)) => self.write_note(number, agent, arguments)?,
            (false, Call::ReadNotes(arguments)) => self.read_notes(agent, arguments)?,
            (false, Call::AskOrchestrator(arguments)) => {
                self.ask(number, agent, arguments, notes)?
            }
            // A call in JSON never gets here.
            (_, other) => {
                let tools = self.harness.tools(&self.locked()?.own, agent);
                return Err(tools::unknown(&tools, other.tool()));
            }
        })
    }

    fn show(
        &self,
        line: u64,
        agent: &str,
        arguments: &SubmissionsArguments,
    ) -> Result<Answer, String> {
        if arguments.facts {
            let state = self.working(agent)?;
            let submissions = state.own.submissions.values().rev();
            let seen = submissions.filter(|submission| submission.shows_steps_to(agent));
            let seen = seen.flat_map(|submission| &submission.facts);
            return Ok(Answer::Facts(fact_list(
                seen,
                self.settings.shown_characters,
            )));
        }
        let most = if arguments.wait { WAIT } else { Duration::ZERO };
        let Some(number) = arguments.submission else {
            self.wait_for(most, || {
                let state = self.working(agent)?;
                let own = &state.own;
                let nothing_comes = own.lead.is_abandoned() && own.unfinished(agent) == 0;
                let is_ready = nothing_comes || own.unread(agent).next().is_some();
                Ok(is_ready.then_some(()))
            })?;
            let state = self.working(agent)?;
            let own = state.own.submissions.iter();
            let own = own.filter(|(_, submission)| submission.agent == agent);
            let lines = own.map(|(call, submission)| SubmissionLine {
                submission: submission.number,
                note: submission.note.name.clone(),
                rules: submission.new_names(),
                state: state.own.shown(*call),
                question: state.own.lost_question(*call),
            });
            return Ok(Answer::Submissions(ListedSubmissions {
                submissions: lines.collect(),
            }));
        };
        let call = self.working(agent)?.own.submission(agent, number)?;
        self.wait_for(most, || {
            let own = &self.working(agent)?.own;
            let is_end = own.shown(call).is_end() || own.lost_question(call).is_some();
            Ok(is_end.then_some(()))
        })?;
        let mut state = self.working(agent)?;
        self.note_shown(&mut state, line, call)?;
        Ok(self.whole_submission(&state, agent, call))
    }

    fn whole_submission(
        &self,
        state: &State<'m, Improvement<'m>>,
        reader: &str,
        call: u64,
    ) -> Answer {
        let submission = &state.own.submissions[&call];
        let replaced = submission.replaced.iter().zip(&submission.old);
        let replaces = replaced.map(|(old, rule)| tools::CurrentRule {
            id: RuleId {
                name: old.name.clone(),
                number: old.number,
            },
            text: without_comments(self.model, rule),
        });
        Answer::WholeSubmission(Box::new(WholeSubmission {
            details: self.details_in(state, reader, call),
            rules: submission.text.clone(),
            proofs: match submission.shows_steps_to(reader) {
                true => submission.proofs.clone(),
                false => (!submission.blocks.is_empty()).then(|| HIDDEN_STEPS.into()),
            },
            replaces: replaces.collect(),
            note: submission.note.clone(),
        }))
    }

    /// What the answer to the call `line` of this agent says about a submission.
    fn details(&self, line: u64, agent: &str, call: u64) -> Result<SubmissionDetails, String> {
        let mut state = self.state()?;
        // Only what the answer shows, so in the same step.
        self.note_shown(&mut state, line, call)?;
        Ok(self.details_in(&state, agent, call))
    }

    /// Before the author of a submission gets an answer with its result. The orchestrator can
    /// look at a result without this.
    fn note_shown(
        &self,
        state: &mut State<'m, Improvement<'m>>,
        line: u64,
        call: u64,
    ) -> Result<(), String> {
        if state.own.shows_numbers(call) && state.own.is_new_result(call) {
            let submission = call;
            let happened = Happened::Shown {
                call: line,
                submission,
            };
            self.log(state, happened)?;
        }
        Ok(())
    }

    /// What `reader` may see of it. This is the only place that shows the results of the proofs.
    fn details_in(
        &self,
        state: &State<'m, Improvement<'m>>,
        reader: &str,
        call: u64,
    ) -> SubmissionDetails {
        let submission = &state.own.submissions[&call];
        let costs = submission.new.iter().filter_map(|(_, rule)| {
            Some(RuleCost {
                rule: rule.name.clone(),
                cost: self.catalog.costs.of_rule(rule)?,
            })
        });
        let (refused, mut results) = match &submission.state {
            Progress::Refused { why, rules, .. } => (why.clone(), rules.clone()),
            Progress::Proved { rules } if !state.own.is_proved_before(call) => {
                (vec![], rules.clone())
            }
            _ => (vec![], Value::Array(vec![])),
        };
        let not_worthwhile = match &submission.state {
            Progress::Waiting { costs, held } => state.own.why_it_waits(costs, held.as_ref()),
            _ => vec![],
        };
        if !submission.shows_steps_to(reader) {
            let in_steps = submission.blocks.iter().map(|block| &*block.rule);
            hide_steps(&mut results, &in_steps.collect());
        }
        // Like the proof, it only counts after this program has proved the rules.
        let result = submission.measured.as_ref();
        let result = result.filter(|_| !state.own.is_proved_before(call));
        let not_measured = result.and_then(|measured| match measured {
            Measurement::NotBuilt => Some(text("pseudo-instruction not built")),
            Measurement::ToolFailed { .. } => Some(text("not measured")),
            Measurement::Compared(_) => None,
        });
        // The author hears of a wrong result also if another program has none, and of the limit
        // of combining steps, because that is about the rules.
        let failed = match result {
            Some(Measurement::ToolFailed { failures }) => {
                let failures = failures.iter();
                let is_shown = |problem| {
                    matches!(
                        problem,
                        ProgramProblem::WrongResult | ProgramProblem::StepLimit
                    )
                };
                let shown = failures.filter(|failure| is_shown(failure.problem));
                shown.map(measuring::shown_failure).collect()
            }
            _ => vec![],
        };
        let measured = match result {
            Some(Measurement::Compared(compared)) => Some(measuring::shown(compared)),
            _ => None,
        };
        SubmissionDetails {
            submission: submission.number,
            state: state.own.shown(call),
            question: state.own.lost_question(call),
            refused,
            not_worthwhile,
            warnings: submission.warnings(&state.rules.marked()),
            not_measured,
            failed,
            measured,
            results,
            costs: costs.collect(),
            not_checked: text("no costs"),
        }
    }

    fn list_areas(&self, agent: &str, arguments: &ListAreasArguments) -> Result<Answer, String> {
        let pattern = arguments.pattern.as_ref();
        let pattern = pattern.map(|text| Outline::parse(self.model, text));
        let pattern = pattern.transpose()?;
        let state = self.working(agent)?;
        let own = &state.own;
        let area = own.area_of(agent);
        Ok(Answer::Areas(ListedAreas {
            yours: own.entries_of(area).to_vec(),
            all: own.areas.entries(self.model),
            pattern_is_in: pattern.map(|pattern| own.areas.owner(area, pattern.left_side()).into()),
        }))
    }

    /// What both sides of the accepted `combine` rules cost with the accepted rules, as far as
    /// it is known.
    fn costs_of_combining(&self) -> Result<KnownCosts, String> {
        let rules = || {
            let rules = Arc::new(self.state()?.rules.clone());
            let combining = rules.views().filter(|view| is_combine(view.rule));
            let combining = combining.map(|View { rule, number, .. }| {
                let id = (number, rule.name.clone());
                (id, (Arc::clone(&rules), rule.clone()))
            });
            Ok((rules.version(), combining.collect()))
        };
        self.harness
            .sides
            .look(COSTS_IN_A_LIST, rules, |(rules, rule)| {
                let selection = set_of(&selection(&rules.marked()));
                let costs = costs_of_sides(&self.cases, &selection, rule);
                costs.unwrap_or_else(|| UNKNOWN.into())
            })
    }

    /// For the orchestrator or for this agent, which can also want those of others. With
    /// `after`, only the rules that come after the one with this name.
    fn list_rules(
        &self,
        agent: Option<(&str, bool)>,
        pattern: Option<&str>,
        after: Option<&str>,
        is_reporter: bool,
    ) -> Result<Answer, String> {
        let pattern = pattern.map(|text| Outline::parse(self.model, text));
        let pattern = pattern.transpose()?;
        // Before the state is locked, because this can ask the solver.
        let sides = self.costs_of_combining()?;
        let state = self.state()?;
        let shares = self.harness.shares.look();
        let shows_shares = self.shows_shares();
        let own = &state.own;
        // A new version of a rule takes the place of the old one, so that the numbers do not
        // follow the order, but the name of a rule stays a good place to go on.
        let names = state.rules.views().map(|view| &*view.rule.name);
        let seen =
            seen(after, names).map_err(|name| fill("no rule to go on", &[("name", &name)]))?;
        let fits = |rule: &Rule| {
            let mut wanted = pattern.iter();
            wanted.all(|wanted| wanted.fits(&rule.pattern))
        };
        // None if nobody asked for a rule like this one, or else in whose area it is.
        let place = |rule: &Rule| -> Option<Option<PatternIsIn>> {
            let left_side = &rule.pattern;
            if !fits(rule) {
                return None;
            }
            let Some((agent, others)) = agent else {
                return Some(None);
            };
            let owner = own.areas.owner(own.area_of(agent), left_side);
            (owner == Owner::Yours || others).then(|| Some(owner.into()))
        };
        // Once is enough for those who read the whole list. Whoever asks for a pattern sees what
        // fits in all areas, so that nobody thinks that there never was such a rule.
        let (most, mut used) = (self.settings.listed_characters, 0);
        let removed = after.is_none().then(|| {
            let is_wanted =
                |rule: &Rule| fits(rule) && (pattern.is_some() || place(rule).is_some());
            own.start_rules.removed(is_wanted, most, &mut used)
        });
        let wanted = state.rules.views().skip(seen).filter_map(|view| {
            let is_in = place(view.rule)?;
            let is_author = agent.is_some_and(|(agent, _)| own.has_written(agent, view.text));
            let plain = without_comments(self.model, view.rule);
            let cost = self.catalog.costs.of_rule(view.rule);
            let cost = cost.or_else(|| {
                // Another rule can have been accepted a moment ago.
                let known = sides.of(state.rules.version(), view.number, &view.rule.name);
                let known = known.cloned();
                is_combine(view.rule).then(|| known.unwrap_or_else(|| NOT_YET.into()))
            });
            let known = shares.as_ref().ok();
            let share = known.map(|known| known.of(&view));
            let uses = known.map(|known| known.uses_of(&view));
            let mut rule = current(view);
            if !is_author {
                rule.text = plain;
            }
            Some(ListedRule {
                cost,
                share,
                uses,
                rule,
                is_in,
            })
        });
        let wanted: Vec<_> = wanted.collect();
        let count = wanted.len();
        let rules = first_part(wanted.into_iter(), most.saturating_sub(used));
        let left_out = count - rules.len();
        let uses = match shows_shares {
            true => shares::in_a_list(&shares, state.rules.version(), is_reporter),
            false => text("no uses").into(),
        };
        let note = match rules.last() {
            Some(last) if left_out > 0 => {
                let more = fill("more rules", &[("name", &last.rule.id.name)]);
                format!("{more}. {uses}")
            }
            _ => uses,
        };
        Ok(Answer::Rules(ListedRules {
            left_out,
            rules,
            note,
            removed_before_the_agents: removed.flatten(),
        }))
    }

    fn write_note(
        &self,
        call: u64,
        agent: &str,
        WriteNotesArguments { name, .. }: WriteNotesArguments,
    ) -> Result<Answer, String> {
        if !leading::is_plain_name(&name) {
            return Err(text("note name").into());
        }
        let mut state = self.working(agent)?;
        let agent = agent.into();
        self.log(&mut state, Happened::NoteWritten { call, agent, name })?;
        Ok(Answer::Done(Done { is_done: true }))
    }

    fn read_notes(
        &self,
        agent: &str,
        ReadNotesArguments { name }: ReadNotesArguments,
    ) -> Result<Answer, String> {
        let state = self.working(agent)?;
        let Some(name) = name else {
            let own = state.own.notes.keys().filter(|(author, _)| author == agent);
            return Ok(Answer::Notes(ListedNotes {
                notes: own.map(|(_, name)| name.clone()).collect(),
            }));
        };
        match state.own.notes.get(&(agent.into(), name.clone())) {
            Some(text) => Ok(Answer::Note(Note {
                text: text.clone(),
                name,
            })),
            None => Err(fill("no such note", &[("name", &name)])),
        }
    }

    /// Only the notes that somebody asks for by name have their texts.
    fn read_all_notes(&self, arguments: &ReadAllNotesArguments) -> Result<Answer, String> {
        let is_wanted = |wanted: &Option<String>, has: &String| {
            wanted.as_ref().is_none_or(|wanted| wanted == has)
        };
        let mut notes = self.all_notes()?;
        notes.retain(|note| {
            is_wanted(&arguments.agent, &note.agent) && is_wanted(&arguments.name, &note.name)
        });
        if arguments.name.is_none() {
            notes.iter_mut().for_each(|note| note.text = None);
        }
        let count = notes.len();
        let notes = fitting(notes.into_iter(), self.settings.shown_characters);
        Ok(Answer::AllNotes(AllNotes {
            left_out: count - notes.len(),
            notes,
        }))
    }

    fn ask(
        &self,
        call: u64,
        agent: &str,
        arguments: AskOrchestratorArguments,
        notes: &mut Notes,
    ) -> Result<Answer, String> {
        let mut state = self.working(agent)?;
        let own = &state.own;
        let about = match arguments.about {
            AskAbout::AreaTooLarge => {
                let is_same = |(_, question): &(u64, Question)| match question {
                    Question::Asked {
                        about: Asked::AreaTooLarge,
                        agent: asker,
                        ..
                    } => asker == agent,
                    _ => false,
                };
                if own.questions.values().any(is_same) {
                    return Err(text("asked about area").into());
                }
                Asked::AreaTooLarge
            }
            AskAbout::RefusedIdea => {
                let number = arguments.submission.ok_or(text("needs submission"))?;
                let call = own.submission(agent, number)?;
                let submission = &own.submissions[&call];
                let Progress::Refused {
                    areas: Some(decisions),
                    ..
                } = &submission.state
                else {
                    return Err(fill("not refused", &[("number", &number)]));
                };
                let is_by_list = |decision: &Decision| {
                    matches!(decision, Decision::Refused(Refused::OtherArea(_)))
                };
                if !decisions.iter().any(is_by_list) {
                    return Err(fill("decided already", &[("number", &number)]));
                }
                let denied =
                    submission.judged(|submission| own.areas.denied(self.model, submission));
                if !denied.is_empty() {
                    let rules = quoted(&denied.into_iter().collect::<Vec<_>>());
                    let values: [(&str, &dyn std::fmt::Display); 2] =
                        [("number", &number), ("rules", &rules)];
                    return Err(fill("appeal decided", &values));
                }
                if own.areas.has_appeal(&submission.idea) {
                    return Err(text("asked before").into());
                }
                Asked::RefusedIdea { submission: call }
            }
        };
        let (open, most) = (
            own.open_questions(self.model, agent),
            self.harness.options().open_questions,
        );
        if open >= most {
            notes.limit = Some(Limit::OpenQuestions);
            let wait = || fill("ask too many", &[("open", &open), ("most", &most)]);
            return Err(own.nobody_answers().map_or_else(wait, Into::into));
        }
        let question = own.asked_by(agent, about, &arguments.text);
        let checked = self.is_short_question(own, &[(own.asked + 1, &question)]);
        checked.inspect_err(|_| notes.limit = Some(Limit::ShownCharacters))?;
        let happened = Happened::Asked {
            call,
            agent: agent.into(),
            about,
            text: arguments.text,
        };
        self.log(&mut state, happened)?;
        Ok(match state.own.nobody_answers() {
            Some(question) => Answer::NobodyAnswers(tools::NobodyAnswers { question }),
            None => Answer::Done(Done { is_done: true }),
        })
    }

    /// Everything that is wrong before a submission has a number is an error.
    fn submit(
        &self,
        call: u64,
        agent: &str,
        arguments: SubmitChangeArguments,
        notes: &mut Notes,
    ) -> Result<Answer, String> {
        self.number(call, agent, &arguments, notes)
            .map_err(|problems| {
                let (reasons, texts): (Vec<_>, Vec<_>) = problems.into_iter().unzip();
                notes.refused.extend(reasons);
                texts.join(". Also, ")
            })?;
        // The stage of this thread, until the end of the checks.
        let working = Working { run: self, call };
        self.step(&working, Stage::Check).inspect_err(|_| {
            notes.refused.insert(Reason::ProofError);
        })?;
        drop(working);
        let details = self.details(call, agent, call)?;
        self.reach(Step::Described);
        Ok(Answer::Submission(Box::new(details)))
    }

    /// Gives a submission its number, or says why not. Then this thread works on it.
    fn number(
        &self,
        call: u64,
        agent: &str,
        arguments: &SubmitChangeArguments,
        notes: &mut Notes,
    ) -> Result<(), Vec<(Reason, String)>> {
        let is_switch =
            |line: &str| line.starts_with("switch off") || line.starts_with("switch_off");
        if arguments.rules.lines().any(is_switch) {
            return Err(vec![(Reason::NotBuilt, text("switch off").into())]);
        }
        let new = self
            .read(&arguments.rules, notes)
            .map_err(|why| vec![why])?;
        if new.is_empty() && arguments.replaces.is_empty() {
            return Err(vec![(Reason::Format, text("nothing submitted").into())]);
        }
        // The submission gets them from the log, with [`SubmitChangeArguments::blocks`].
        self.read_steps(arguments.proofs(), &new, notes)
            .map_err(|why| vec![why])?;
        let mut state = self
            .working(agent)
            .map_err(|why| vec![(Reason::Ended, why)])?;
        let own = &state.own;
        let mut problems = vec![];
        let note = own.notes.get(&(agent.into(), arguments.note.clone()));
        if note.is_none() {
            let error = fill("no note", &[("name", &arguments.note)]);
            problems.push((Reason::NoNote, error));
        }
        let (count, most) = (own.unfinished(agent), self.harness.options().unfinished);
        if count >= most {
            notes.limit = Some(Limit::Submissions);
            let error = fill("too many", &[("count", &count), ("most", &most)]);
            problems.push((Reason::TooMany, error));
        }
        let mut replaced: Vec<Version> = vec![];
        let mut left = self.settings.shown_characters;
        for id in &arguments.replaces {
            let name = &id.name;
            if replaced.iter().any(|old| old.name == *name) {
                problems.push((Reason::Names, fill("replaced twice", &[("name", name)])));
                continue;
            }
            let Some(view) = state.rules.views().find(|view| view.rule.name == *name) else {
                problems.push((Reason::NoSuchRule, fill("no rule", &[("name", name)])));
                continue;
            };
            if view.number != id.number {
                // Together, they could get very long.
                let text = without_comments(self.model, view.rule);
                let length = text.chars().count();
                let shown = if length <= left { &text } else { "..." };
                left = left.saturating_sub(length);
                let values: [(&str, &dyn std::fmt::Display); 3] =
                    [("name", name), ("number", &view.number), ("text", &shown)];
                problems.push((Reason::Outdated, fill("outdated", &values)));
            }
            replaced.push(Version {
                name: name.clone(),
                number: view.number,
                text: view.text.into(),
            });
        }
        for (_, rule) in &new {
            let name = &rule.name;
            if state.rules.number_of(name).is_some()
                && !arguments.replaces.iter().any(|id| id.name == *name)
            {
                problems.push((Reason::Names, fill("name taken", &[("name", name)])));
            }
        }
        let Some(note) = note.filter(|_| problems.is_empty()) else {
            return Err(problems);
        };
        let happened = Happened::Submitted {
            call,
            agent: agent.into(),
            number: own.agents[agent].submissions + 1,
            replaced,
            note: Note {
                name: arguments.note.clone(),
                text: note.clone(),
            },
        };
        self.log(&mut state, happened)
            .map_err(|error| vec![(Reason::ToolFailed, error)])?;
        state.own.busy.insert(call, Stage::Check);
        Ok(())
    }

    // Accepting a submission.

    /// Applies a submission to the accepted rules, exactly as it was measured, or says why
    /// not. **Nothing else changes the rules of an optimization.** If the rules or the areas
    /// have changed since, this checks it again first, and waits until it is measured again.
    /// After `most`, the measurement goes on, and the agent can call this again.
    fn accept(
        &self,
        line: u64,
        agent: &str,
        number: u64,
        most: Duration,
        notes: &mut Notes,
    ) -> Result<Answer, String> {
        let start = Instant::now();
        let mut refuse = |(reason, why): (Reason, String)| {
            notes.refused.insert(reason);
            why
        };
        let accepted = |why, rest: Accepted| {
            Ok(Answer::Accept(Box::new(Accepted {
                submission: number,
                why,
                ..rest
            })))
        };
        loop {
            let left = most.saturating_sub(start.elapsed());
            // The inner error belongs to this submission.
            let next = self.wait_for(left, || match self.next_of(line, agent, number) {
                Ok(next) => Ok(next.map(Ok)),
                Err(why) => Ok(Some(Err(why))),
            })?;
            let Some(next) = next else {
                let state = self.locked()?;
                let own = &state.own;
                let is_first = own.submission(agent, number).is_ok_and(|call| {
                    let submission = &own.submissions[&call];
                    submission.is_wanted
                        && submission.measured.is_none()
                        && matches!(submission.state, Progress::Proved { .. })
                });
                let what = match is_first {
                    true => "accept measures first",
                    false => "accept goes on",
                };
                let why = text(what).to_owned();
                return accepted(Some(why), Accepted::default());
            };
            let (call, version, after, unnoticed) = match next.map_err(&mut refuse)? {
                Next::Accept {
                    call,
                    version,
                    after,
                    unnoticed,
                } => (call, version, after, unnoticed),
                Next::Refuse(call, why) => {
                    let mut state = self
                        .working(agent)
                        .map_err(|why| refuse((Reason::Ended, why)))?;
                    let rest = self
                        .refused(&mut state, line, call)
                        .map_err(|why| refuse((Reason::ToolFailed, why)))?;
                    return accepted(Some(refuse(why)), rest);
                }
                Next::Check(call) => {
                    let working = Working { run: self, call };
                    let failed = |why| (Reason::ProofError, why);
                    let step = |stage| self.step(&working, stage).map_err(failed);
                    step(Stage::Check).map_err(&mut refuse)?;
                    let is_checked = {
                        let own = &self.locked()?.own;
                        let state = &own.submissions[&call].state;
                        matches!(state, Progress::Checked { .. }) && own.proofs.contains_key(&call)
                    };
                    // This takes no time, so it does not wait for a free thread.
                    if is_checked {
                        step(Stage::Proof).map_err(&mut refuse)?;
                    }
                    continue;
                }
            };
            // This can take a moment, so nothing is locked. An error refuses nothing: the
            // submission stays as it is.
            let limit = {
                let submission = &self.locked()?.own.submissions[&call];
                let removed = submission.removed();
                self.check_limit(&submission.new, &removed, "accept too long")
            };
            let looked = limit.may_start().and_then(|()| {
                let (list, _) = limit.within(move |cases| review(cases, &after))?;
                let objections = unnoticed
                    .map(|change| limit.within(move |cases| cost_objections(cases, &change)));
                Ok((list, objections.transpose()?))
            });
            let (list, objections) = looked.map_err(|(reason, why)| {
                let reason = match reason {
                    Reason::NoAnswer => reason,
                    _ => Reason::ToolFailed,
                };
                refuse((reason, why))
            })?;
            self.reach(Step::Described);
            let mut state = self
                .working(agent)
                .map_err(|why| refuse((Reason::Ended, why)))?;
            // The list also belongs to one version. The submission can have been checked and
            // measured again for the next one in the meantime.
            if state.rules.version() != version || !state.own.is_current(call, version) {
                continue;
            }
            self.reach(Step::Locked);
            let submission = &state.own.submissions[&call];
            let Some(Measurement::Compared(compared)) = submission.measured.clone() else {
                let why = fill("no result", &[("number", &number)]);
                return Err(refuse((Reason::NotMeasured, why)));
            };
            let is_unnoticed = is_unnoticed(&compared.programs);
            if is_unnoticed && objections.is_none() {
                // It was measured again in the meantime, and nobody has looked at the costs.
                continue;
            }
            let objections = objections.unwrap_or_default();
            let is_unseen = submission.must_see && submission.seen != submission.measured;
            let seen = match &submission.seen {
                _ if is_unseen => None,
                Some(Measurement::Compared(seen)) => Some(&seen.programs[..]),
                _ => None,
            };
            let missing = missing(&list);
            let decided = decide(&Case {
                programs: &compared.programs,
                has_new: !submission.new.is_empty(),
                missing: &missing,
                lost_functions: &compared.broken_functions,
                limited_functions: &compared.limited_functions,
                seen,
                is_right_by_costs: objections.is_empty(),
            });
            let decided = match decided {
                Err(why) => Err(not_accepted(why, &missing, &compared, &objections)),
                Ok(()) if is_unseen => Err((Reason::NotSeen, text("accept not seen").into())),
                Ok(()) => Ok(()),
            };
            if let Err(why) = decided {
                let why = refuse(why);
                let rest = self
                    .refused(&mut state, line, call)
                    .map_err(|why| refuse((Reason::ToolFailed, why)))?;
                return accepted(Some(why), rest);
            }
            let is_new_result = seen.is_some() && state.own.is_new_result(call);
            let measured = is_new_result.then(|| measuring::shown(&compared));
            let by = ChangedBy::Submission {
                call,
                measured_for: compared.version,
            };
            self.commit(&mut state, line, by).map_err(&mut refuse)?;
            state.own.list = Arc::new(list);
            let new = &state.own.submissions[&call].new;
            let rules = new.iter().filter_map(|(_, rule)| {
                let name = rule.name.clone();
                let number = state.rules.number_of(&name)?;
                Some(RuleId { name, number })
            });
            let slower = slower(&compared.programs).map(|(program, [old, new])| SlowerProgram {
                program: program.into(),
                cycles_at_o2: tools::OldNew(Some(old), Some(new)),
            });
            let rest = Accepted {
                is_accepted: true,
                rules: rules.collect(),
                slower_programs: slower.collect(),
                measured,
                not_checked: Some(text("no costs")),
                ..Accepted::default()
            };
            let why = is_unnoticed.then(|| text("accepted unnoticed").into());
            return accepted(why, rest);
        }
    }

    /// For the answer that a submission is not accepted. If it was measured again, it has the
    /// new result, unless the agent knows that one.
    fn refused(
        &self,
        state: &mut State<'m, Improvement<'m>>,
        line: u64,
        call: u64,
    ) -> Result<Accepted, String> {
        let own = &state.own;
        let submission = &own.submissions[&call];
        let measured = match &submission.measured {
            Some(Measurement::Compared(compared))
                if (submission.seen.is_some() || submission.must_see)
                    && own.shows_numbers(call)
                    && own.is_new_result(call) =>
            {
                Some(measuring::shown(compared))
            }
            _ => None,
        };
        let submission = call;
        let call = line;
        if measured.is_some() {
            self.log(state, Happened::Shown { call, submission })?;
        }
        self.log(state, Happened::NotAccepted { call, submission })?;
        Ok(Accepted {
            measured,
            ..Accepted::default()
        })
    }

    /// What `accept` has to do now, or `None` if it has to wait for somebody. If something has
    /// changed since the checks of the submission, the log says that they come again.
    fn next_of(
        &self,
        line: u64,
        agent: &str,
        number: u64,
    ) -> Result<Option<Next<'m>>, (Reason, String)> {
        let ended = |why| (Reason::Ended, why);
        let mut state = self.working(agent).map_err(ended)?;
        let (own, version) = (&state.own, state.rules.version());
        let call = own.submission(agent, number);
        let call = call.map_err(|why| (Reason::Arguments, why))?;
        let submission = &own.submissions[&call];
        let about = |reason, what| Err((reason, fill(what, &[("number", &number)])));
        if submission.is_accepted {
            return about(Reason::AcceptedAlready, "accepted already");
        }
        if !own.measures {
            return about(Reason::NotMeasured, "not measured yet");
        }
        if matches!(submission.state, Progress::Waiting { .. }) {
            return about(Reason::NotWorthwhile, "accept not worthwhile");
        }
        if let Progress::Refused { refused, why, .. } = &submission.state {
            let why = why.join(". Also, ");
            let reason = refused.first().copied().unwrap_or(Reason::ToolFailed);
            let values: [(&str, &dyn std::fmt::Display); 2] = [("number", &number), ("why", &why)];
            let why = fill("accept refused", &values);
            let happened = Happened::NotAccepted {
                call: line,
                submission: call,
            };
            let failed = |why| (Reason::ToolFailed, why);
            self.log(&mut state, happened).map_err(failed)?;
            return Err((reason, why));
        }
        // Q450: it stays refused, whatever a later measurement would say.
        if submission.had_wrong_result {
            let why = fill("accept wrong result", &[("number", &number)]);
            return Ok(Some(Next::Refuse(call, (Reason::ProgramFailed, why))));
        }
        // Only this starts the measurement of one that has waited because of its costs.
        // Before it is proved, it is like any other one without a result.
        let is_proved =
            matches!(submission.state, Progress::Proved { .. }) && !own.is_proved_before(call);
        if submission.has_waited && submission.measured.is_none() && is_proved {
            let (count, most) = (own.unfinished(agent), self.harness.options().unfinished);
            if count >= most {
                let error = fill("too many", &[("count", &count), ("most", &most)]);
                return Err((Reason::TooMany, error));
            }
            let happened = Happened::MeasurementWanted { submission: call };
            let failed = |why| (Reason::ToolFailed, why);
            self.log(&mut state, happened).map_err(failed)?;
            return Ok(None);
        }
        if submission.is_wanted && submission.measured.is_none() {
            return Ok(None);
        }
        // The agent decides because of a result, so it must have one.
        if submission.measured.is_none() && submission.seen.is_none() {
            return about(Reason::NotMeasured, "not measured yet");
        }
        if own.busy.contains_key(&call) || own.is_proved_before(call) {
            return Ok(None);
        }
        let (Progress::Proved { .. }, Some(measured)) = (&submission.state, &submission.measured)
        else {
            return Ok(None);
        };
        let Measurement::Compared(compared) = measured else {
            return about(Reason::NotMeasured, "no result");
        };
        if own.is_current(call, version) {
            let new = own.proofs[&call].rules.iter();
            let new: Vec<_> = new.map(|rule| rule.marked().clone()).collect();
            let (before, removed) = (state.rules.marked(), submission.removed());
            let after = preview(before.clone(), &removed, new.clone());
            let after = after.map_err(|why| (Reason::Names, why))?;
            let unnoticed = is_unnoticed(&compared.programs).then(|| Unnoticed {
                before,
                after: after.clone(),
                removed,
                new,
            });
            return Ok(Some(Next::Accept {
                call,
                version,
                after,
                unnoticed,
            }));
        }
        let (count, most) = (own.unfinished(agent), self.harness.options().unfinished);
        // An outdated one only needs its checks.
        if count >= most && submission.outdated(self.model, &state.rules).is_none() {
            let error = fill("too many", &[("count", &count), ("most", &most)]);
            return Err((Reason::TooMany, error));
        }
        let happened = Happened::Renewed {
            submission: call,
            has_new_rules: compared.version != version,
        };
        let failed = |why| (Reason::ToolFailed, why);
        self.log(&mut state, happened).map_err(failed)?;
        state.own.busy.insert(call, Stage::Check);
        Ok(Some(Next::Check(call)))
    }

    /// The only place that changes the rules of an optimization. The line in the log changes
    /// both the rules and what follows from them, now and whenever the optimization continues.
    /// `line` is what the change names.
    ///
    /// For a submission, the areas come first: if they refuse, nothing has happened. Without one,
    /// the tool can only remove rules of the start, before the first agent begins.
    fn commit(
        &self,
        state: &mut State<'m, Improvement<'m>>,
        line: u64,
        by: ChangedBy,
    ) -> Result<(), (Reason, String)> {
        let failed = |why: String| (Reason::ToolFailed, why);
        let own = &state.own;
        let (removed, new, measured_for) = match by {
            ChangedBy::Submission { call, measured_for } => {
                // The line of the change only names the call, so without this the areas would
                // not follow.
                if own.accepts.get(&line) != Some(&call) {
                    return Err(failed("the call does not belong to this submission".into()));
                }
                let submission = &own.submissions[&call];
                let decisions = own.decisions(self.model, call);
                let mut areas = own.areas.clone();
                submission
                    .judged(|submission| areas.record(self.model, submission, &decisions))
                    .map_err(failed)?;
                // Only what this program has proved, and only that was measured.
                let proofs = own.proofs.get(&call);
                let proofs = proofs.ok_or_else(|| failed("a proof is missing".into()))?;
                (submission.removed(), proofs.rules.clone(), measured_for)
            }
            ChangedBy::Tool => {
                // The log must lead to the same removal, and the rest only makes sure of it.
                let next = own.start_rules.next(&own.list, &state.rules);
                let tried = match next {
                    start_rules::Next::Remove(chosen, tried) if chosen == line => tried,
                    _ => return Err(failed("the log does not lead to this change".into())),
                };
                if !own.agents.is_empty() {
                    return Err(failed("an agent has begun already".into()));
                }
                (tried.rules.clone(), vec![], tried.version)
            }
        };
        let changed = state.commit(self.model, measured_for, line, &removed, new);
        changed.map_err(|why| match why {
            NotChanged::Outdated => failed("the rules have changed since the measurement".into()),
            NotChanged::Refused(why) => failed(why),
        })
    }

    // The work on the submissions.

    /// Checks, proves and measures submissions until `is_stopped`, which it asks at least once in a
    /// second, or until the run ends. Several threads can do this at the same time. An error
    /// if the whole run must stop.
    pub fn keep_working(&self, is_stopped: impl Fn() -> bool + Sync) -> Result<(), String> {
        loop {
            let count = self.bell.count();
            if is_stopped() || self.state()?.why_ended().is_some() {
                return Ok(());
            }
            if !self.work_until(&is_stopped)? {
                self.bell.wait(count, Duration::from_secs(1));
            }
        }
    }

    /// Does the next step for the first submission of the queue that can go on, and says
    /// whether there was one. The checks of a submission are one step, its proofs are another
    /// one, and measuring it is the last one. That step only waits a moment if LLVM must be
    /// built first. If no submission waits, this measures the shares of the rules, if they are
    /// wanted and older than the rules.
    pub fn work(&self) -> Result<bool, String> {
        self.work_until(&|| false)
    }

    /// The same. Only the shares stop as soon as `is_stopped`.
    fn work_until(&self, is_stopped: &(impl Fn() -> bool + Sync)) -> Result<bool, String> {
        let next = {
            let mut state = self.state()?;
            if state.why_ended().is_some() {
                return Ok(false);
            }
            let version = state.rules.version();
            state.own.claim(version, self.harness.options().unfinished)
        };
        let Some((call, stage)) = next else {
            return self.measure_shares(is_stopped);
        };
        let working = Working { run: self, call };
        self.reach(Step::Claimed);
        self.step(&working, stage)?;
        Ok(true)
    }

    /// An error only if the run cannot go on.
    fn step(&self, Working { call, .. }: &Working<'_, 'm>, stage: Stage) -> Result<(), String> {
        let mut questions = Questions::default();
        let work = || match stage {
            Stage::Check => self.check_submission(*call, &mut questions),
            Stage::Proof => self.prove_submission(*call, &mut questions),
            Stage::Measure => self.measure_submission(*call),
        };
        let done = catch_unwind(AssertUnwindSafe(work));
        if stage == Stage::Measure {
            // It asked no question, and the submission stays proved.
            return done.unwrap_or_else(|_| {
                let why = Failed::Tool("the measurement crashed".into());
                self.not_measured(*call, why, vec![])
            });
        }
        let mut state = self.locked()?;
        if done.is_err() && state.own.going_on(*call).is_some() {
            let to = refusal([(Reason::ToolFailed, text("crashed").into())]);
            let to = state.own.keeps_waiting(*call, to);
            // Otherwise, one that waits would be looked at again at once, and crash again.
            let now = (state.own.generation, state.rules.version());
            if let Some(submission) = state.own.submissions.get_mut(call) {
                submission.checked_for = Some(now);
            }
            return self.moved(&mut state, *call, to, &mut questions);
        }
        // The round or the whole run ended in the meantime. The log needs all answers of the
        // prover, because later ones are compared with them. The state stays the same.
        if !questions.proofs.is_empty() || !questions.stack_pointer.is_empty() {
            let to = state.own.submissions[call].state.clone();
            self.moved(&mut state, *call, to, &mut questions)?;
        }
        done.unwrap_or(Ok(()))
    }

    fn moved(
        &self,
        state: &mut State<'m, Improvement<'m>>,
        submission: u64,
        to: Progress,
        questions: &mut Questions,
    ) -> Result<(), String> {
        self.moved_with(state, submission, to, None, questions)
    }

    fn moved_with(
        &self,
        state: &mut State<'m, Improvement<'m>>,
        submission: u64,
        to: Progress,
        needed: Option<Vec<Needed>>,
        questions: &mut Questions,
    ) -> Result<(), String> {
        let happened = Happened::Moved {
            submission,
            heir: state.own.heir_of(self.model, submission, &to),
            to,
            needed,
            questions: mem::take(questions),
        };
        self.log(state, happened).map(|_| ())
    }

    /// Everything before the proofs.
    fn check_submission(&self, call: u64, questions: &mut Questions) -> Result<(), String> {
        // The answers do not depend on the other rules, so they are asked for only once.
        let mut marked = self.locked()?.own.marked.get(&call).cloned();
        let mut spent = Spent::default();
        loop {
            let (submission, rules, list, areas, checked_for) = {
                let state = self.locked()?;
                let own = &state.own;
                let Some(submission) = own.going_on(call) else {
                    return Ok(());
                };
                let checked_for = (own.generation, state.rules.version());
                (
                    submission.clone(),
                    state.rules.clone(),
                    Arc::clone(&own.list),
                    own.areas.clone(),
                    checked_for,
                )
            };
            let mut needed = submission.needed.clone();
            let mut undecided = submission.undecided.clone();
            let to = self.check_with(
                &submission,
                (&rules, &list),
                (&areas, &mut needed, &mut undecided, &mut spent),
                &mut marked,
                questions,
            )?;
            self.reach(Step::Checked);
            let mut state = self.locked()?;
            if state.why_ended().is_some() || state.own.going_on(call).is_none() {
                return Ok(());
            }
            if checked_for != (state.own.generation, state.rules.version()) {
                continue;
            }
            if let Some(submission) = state.own.submissions.get_mut(&call) {
                submission.undecided = undecided;
            }
            let own = &state.own;
            let to = match self.may_wait(own, call, &to) {
                Ok(()) => own.keeps_waiting(call, to),
                Err(why) => own.has_no_room(call, &to, self.harness.options(), why),
            };
            match (&to, &marked) {
                (Progress::Refused { .. }, _) | (_, None) => {
                    state.own.marked.remove(&call);
                }
                (_, Some(marked)) => {
                    state.own.marked.insert(call, marked.clone());
                }
            }
            if spent.comparisons > 0 {
                let happened = Happened::Compared {
                    submission: call,
                    comparisons: spent.comparisons,
                    milliseconds: spent.time.as_millis() as u64,
                };
                self.log(&mut state, happened)?;
            }
            let own = &state.own.submissions[&call];
            let needed = (own.needed != needed).then_some(needed);
            // If it still waits for the same reason, there is nothing to say.
            if own.state != to || needed.is_some() {
                self.moved_with(&mut state, call, to, needed, questions)?;
            }
            if let Some(submission) = state.own.submissions.get_mut(&call) {
                submission.checked_for = Some(checked_for);
            }
            return Ok(());
        }
    }

    /// Whether the orchestrator can get all questions of a submission that is about to wait for
    /// it (Q425).
    fn may_wait(&self, own: &Work, call: u64, to: &Progress) -> Result<(), (Reason, String)> {
        let Progress::Asking { parts } = to else {
            return Ok(());
        };
        let agent = &own.submissions[&call].agent;
        let new = parts.iter().map(|(edit, part)| Question::Rule {
            submission: call,
            edit: *edit,
            part: *part,
        });
        let new: Vec<_> = (own.asked + 1..).zip(new).collect();
        let open = own.open_questions(self.model, agent);
        let all = own
            .questions_of(agent)
            .map(|(number, question)| (*number, question));
        let all = all.chain(new.iter().map(|(number, question)| (*number, question)));
        let all = own.together(self.model, all);
        let (new, most) = (all.len() - open, self.harness.options().open_questions);
        // More rules for an open question are no new one.
        if new > 0 && open + new > most {
            let values: [(&str, &dyn std::fmt::Display); 3] =
                [("new", &new), ("open", &open), ("most", &most)];
            let wait = || fill("too many questions", &values);
            let why = own.nobody_answers().map_or_else(wait, Into::into);
            return Err((Reason::TooManyQuestions, why));
        }
        let has_new = |questions: &&Vec<(u64, &Question)>| {
            questions
                .last()
                .is_some_and(|(number, _)| *number > own.asked)
        };
        for questions in all.iter().filter(has_new) {
            self.is_short_question(own, questions)
                .map_err(|why| (Reason::Limit, why))?;
        }
        Ok(())
    }

    /// One that is too long alone could never be shown. Its text says how to make it shorter.
    fn is_short_question(&self, own: &Work, questions: &[(u64, &Question)]) -> Result<(), String> {
        let most = self.settings.shown_characters;
        let shown = own.shown_question(self.model, questions);
        // With the brackets around the news.
        let length = shown.map_or(0, |shown| {
            shown_length(&News::Question(Box::new(shown))) + 2
        });
        match length > most {
            true => Err(fill(
                "question too long",
                &[("length", &length), ("most", &most)],
            )),
            false => Ok(()),
        }
    }

    /// What the state of a submission would be with these rules and areas. The order is in
    /// "Costs before the proof" in docs/decisions.md. This also finds which rules are needed.
    fn check_with(
        &self,
        submission: &Submission,
        (rules, list): (&Rules<'m>, &WorkList),
        (areas, needed, undecided, spent): (
            &Areas,
            &mut Vec<Needed>,
            &mut Vec<Warning>,
            &mut Spent,
        ),
        marked: &mut Option<Vec<Marked<'m>>>,
        questions: &mut Questions,
    ) -> Result<Progress, String> {
        // Only a rule that passes the checks is compared. So a submission that no comparison
        // can allow is refused before them.
        let possible = submission.decided(self.model, areas, None);
        if !submission.outside(&possible).is_empty() {
            needed.clear();
            return Ok(self.is_outside(submission, areas, needed, vec![]));
        }
        if let Some(why) = submission.outdated(self.model, rules) {
            return Ok(refusal([why]));
        }
        let new = &submission.new;
        let marked = match marked {
            Some(marked) => marked,
            None => {
                let problems = self.test_all(new, &mut questions.proofs)?;
                if !problems.is_empty() {
                    return Ok(self.not_proved(new, "wrong", problems, questions));
                }
                match self.mark_all(new, &self.steps_of(submission), questions)? {
                    Ok(rules) => marked.insert(rules),
                    Err(problems) => {
                        return Ok(self.not_proved(new, "stack pointer", problems, questions));
                    }
                }
            }
        };
        let removed = submission.removed();
        // The questions above have a limit each, so the time only starts here.
        let limit = self.check_limit(new, &removed, "check too long");
        let check = || {
            limit.may_start()?;
            let all = preview(rules.marked(), &removed, marked.clone())
                .map_err(|error| (Reason::Names, error))?;
            let set = set_of(&selection(&all));
            let (after, reason) = limit.within(move |cases| review(cases, &all))?;
            let (new, numbers) = (set_of(marked).rules, rules.clone());
            let (mut reasons, undecided) = limit.within(move |cases| {
                endless(cases, &set, &new, |name: &str| numbers.number_of(name))
            })?;
            // An agent may leave an optional entry open again.
            let counts = |entry: &rules::work_list::Entry| entry.is_required || entry.is_error();
            reasons.extend(objections(list, (&after, reason), counts));
            Ok((reasons, undecided))
        };
        let reasons = match check() {
            Ok((reasons, found)) => {
                *undecided = found;
                reasons
            }
            Err(why) => vec![why],
        };
        if !reasons.is_empty() {
            return Ok(refusal(reasons));
        }
        // A rule that is not worthwhile waits, and nobody asks the orchestrator about it. The
        // submission's own selection rules count as accepted. `rewrite` rules are not compared yet.
        let all = preview(rules.marked(), &removed, marked.clone());
        let all = all.expect("the same worked before");
        let own: Vec<_> = new.iter().map(|(_, rule)| rule).collect();
        let costs = match spent.compare(&limit, &set_of(&selection(&all)), &own) {
            Ok(costs) => costs,
            Err(why) => return Ok(refusal([why])),
        };
        let found = match self.needs(submission, areas, (&all, &costs), (&limit, spent)) {
            Ok(found) => found,
            Err(why) => return Ok(refusal([why])),
        };
        let decisions = submission.decided(self.model, areas, Some(&found.needed));
        let outside = submission.outside(&decisions);
        // What was allowed before waits with the rule that needed it.
        let waits = |need: &&Needed| costs.iter().any(|one| one.rule == need.by && one.waits());
        let before: Vec<_> = needed.iter().filter(waits).collect();
        let was_allowed = |rule: &String| before.iter().any(|need| need.rule == *rule);
        if !outside.iter().all(was_allowed) {
            *needed = found.needed;
            return Ok(self.is_outside(submission, areas, needed, found.unknown));
        }
        if outside.is_empty() {
            *needed = found.needed;
        }
        // Q514: a `select` rule goes on if nobody knows whether it costs more.
        let is_known = |compared: &ComparedSides| !matches!(compared.costs, Costs::Unknown);
        let are_costs_compared =
            new.iter().all(|(_, rule)| !is_rewrite(rule)) && costs.iter().all(is_known);
        let mut costs: Vec<_> = costs.into_iter().filter(ComparedSides::waits).collect();
        match self.hidden_costs((&rules.marked(), &all), &removed, &own, (&limit, spent)) {
            Ok(hidden) => costs.extend(hidden),
            Err(why) => return Ok(refusal([why])),
        }
        if !costs.is_empty() {
            return Ok(Progress::Waiting { costs, held: None });
        }
        let asked = decisions.iter().enumerate().flat_map(|(edit, decision)| {
            let parts = match decision {
                Decision::Ask(parts) => &parts[..],
                _ => &[],
            };
            parts.iter().map(move |part| (edit, *part))
        });
        let parts: Vec<_> = asked.collect();
        Ok(match parts.is_empty() {
            false => Progress::Asking { parts },
            true => Progress::Checked {
                are_costs_compared,
                areas: decisions.to_vec(),
            },
        })
    }

    /// The limit for the calculations about this change, from now on.
    fn check_limit(
        &self,
        new: &[(String, Rule)],
        removed: &[String],
        late: &'static str,
    ) -> CheckLimit<'_, 'm> {
        let new: Vec<_> = new.iter().map(|(text, _)| text).collect();
        CheckLimit {
            calculations: self.harness.calculations.as_deref(),
            cases: &self.cases,
            until: Instant::now() + self.settings.check_limit,
            about: json!([late, new, removed]).to_string(),
            late,
        }
    }

    fn is_outside(
        &self,
        submission: &Submission,
        areas: &Areas,
        needed: &[Needed],
        unknown: Vec<String>,
    ) -> Progress {
        let decisions = submission.decided(self.model, areas, Some(needed));
        let outside = quoted(&submission.outside(&decisions));
        let why = fill("outside", &[("rules", &outside)]);
        Progress::Refused {
            refused: [Reason::OutsideArea].into(),
            why: [vec![why], unknown].concat(),
            rules: Value::Array(vec![]),
            areas: Some(decisions),
        }
    }

    /// Which new rules outside of the area a `combine` rule needs: with the whole submission it
    /// is worthwhile, and without this one it is not. `all` has the rules after the change, and
    /// `costs` compares the new ones with them. No other kind of rule needs one (Q549).
    fn needs(
        &self,
        submission: &Submission,
        areas: &Areas,
        (all, costs): (&[Marked<'m>], &[ComparedSides]),
        (limit, spent): (&CheckLimit, &mut Spent),
    ) -> Result<Needs, (Reason, String)> {
        let mut needs = Needs::default();
        if submission.is_over {
            return Ok(needs);
        }
        let is_worthwhile = |name: &str| costs.iter().any(|one| one.rule == name && !one.waits());
        let new = submission.new.iter().map(|(_, rule)| rule);
        let combining = new.filter(|rule| is_combine(rule) && is_worthwhile(&rule.name));
        let combining: Vec<_> = combining.collect();
        let decisions = submission.judged(|submission| areas.check(self.model, submission));
        let is_wanted = |decision: &Decision| matches!(decision, Decision::IfNeeded(_));
        for rule in submission.named(&decisions, is_wanted) {
            let is_other = |marked: &&Marked<'m>| marked.rule().name != rule;
            let without: Vec<_> = all.iter().filter(is_other).cloned().collect();
            let without = set_of(&selection(&without));
            let others = combining.iter().filter(|other| other.name != rule);
            let others: Vec<_> = others.copied().collect();
            for without in spent.compare(limit, &without, &others)? {
                let by = without.rule.clone();
                let mut with = costs.iter().filter(|one| one.rule == by);
                match with.next().map(|with| need(with, &without)) {
                    None | Some(Need::None) => {}
                    Some(Need::Shown) => needs.needed.push(Needed {
                        rule: rule.clone(),
                        by,
                    }),
                    Some(Need::Unknown(why)) => {
                        let (by, rule) = (format!("`{by}`"), format!("`{rule}`"));
                        let values: [(&str, &dyn std::fmt::Display); 3] =
                            [("by", &by), ("rule", &rule), ("why", &why)];
                        needs.unknown.push(fill("unknown need", &values));
                    }
                }
            }
        }
        Ok(needs)
    }

    /// The accepted `combine` rules whose costs a submission would hide (Q512).
    fn hidden_costs(
        &self,
        (before, after): (&[Marked], &[Marked]),
        removed: &[String],
        new: &[&Rule],
        (limit, spent): (&CheckLimit, &mut Spent),
    ) -> Result<Vec<ComparedSides>, (Reason, String)> {
        let is_removed = |rule: &Rule| removed.contains(&rule.name);
        let accepted = || before.iter().map(Marked::rule);
        let mut changed = accepted().filter(|rule| is_removed(rule));
        // Only selection rules change what other rules cost.
        if changed.all(is_combine) && new.iter().all(|rule| is_combine(rule)) {
            return Ok(vec![]);
        }
        let left = accepted().filter(|rule| is_combine(rule) && !is_removed(rule));
        let left: Vec<_> = left.collect();
        let sets = [before, after].map(|rules| set_of(&selection(rules)));
        let compare = |rules: &RuleSet, combines: &[&Rule]| spent.compare(limit, rules, combines);
        lost_costs(compare, [&sets[0], &sets[1]], &left)
    }

    /// What each question to the prover about the rules of this submission has to use.
    fn steps_of(&self, submission: &Submission) -> AllSteps {
        with_settings(&submission.blocks, self.settings.in_steps())
    }

    /// The refusal because of these answers about rules, which are the last ones in
    /// `questions`.
    fn not_proved(
        &self,
        new: &[(String, Rule)],
        why: &str,
        problems: Vec<NotProved>,
        questions: &Questions,
    ) -> Progress {
        let refused = problems.iter().map(Reason::from).collect();
        let results: Vec<_> = problems.into_iter().map(Err).collect();
        let first = questions.proofs.len() - results.len();
        Progress::Refused {
            refused,
            why: vec![text(why).into()],
            rules: self.shown_results(new, &questions.proofs[first..], &results),
            areas: None,
        }
    }

    fn shown_results(
        &self,
        new: &[(String, Rule)],
        proofs: &[log::Proof],
        results: &[Result<ProvedRule<'m>, NotProved>],
    ) -> Value {
        let results = self.results_of(new, proofs, results);
        serde_json::to_value(results).expect("an answer can always be written")
    }

    fn prove_submission(&self, call: u64, questions: &mut Questions) -> Result<(), String> {
        let (submission, proofs, marked) = {
            let mut state = self.locked()?;
            if state.own.going_on(call).is_none() {
                return Ok(());
            }
            let proofs = state.own.proofs.get(&call).cloned();
            // None after a restart.
            let marked = state.own.marked.get(&call).cloned();
            if matches!(state.own.submissions[&call].state, Progress::Checked { .. }) {
                self.moved(&mut state, call, Progress::Proving, questions)?;
            }
            (state.own.submissions[&call].clone(), proofs, marked)
        };
        let new = &submission.new;
        let is_proved_again = matches!(submission.state, Progress::Proved { .. });
        let ask = || {
            let marked = self.mark_all(new, &self.steps_of(&submission), questions)?;
            if let Ok(marked) = &marked {
                self.locked()?.own.marked.insert(call, marked.clone());
            }
            Ok::<_, String>(marked)
        };
        let (to, proofs) = match proofs {
            // The areas changed during the proofs, so there was another check.
            Some(proofs) => {
                let rules = proofs.shown.clone();
                (Progress::Proved { rules }, Some(proofs))
            }
            None => match marked.map_or_else(ask, |marked| Ok(Ok(marked)))? {
                Err(problems) => (
                    self.not_proved(new, "stack pointer", problems, questions),
                    None,
                ),
                Ok(marked) => {
                    let limit = self.settings.proof_limit;
                    let results = self.prove_all(new, &mut questions.proofs, |index| {
                        // What was proved before gets more time, as when a run continues.
                        Ok(match submission.was_proved {
                            true => prove_longer(limit, |limit| prove(&marked[index], limit)),
                            false => prove(&marked[index], limit),
                        })
                    })?;
                    let rules = self.shown_results(new, &questions.proofs, &results);
                    let problems = results.iter().filter_map(|result| result.as_ref().err());
                    let refused: BTreeSet<_> = problems.map(Reason::from).collect();
                    match refused.is_empty() {
                        true => {
                            let proofs = Proofs {
                                rules: results.into_iter().flatten().collect(),
                                shown: rules.clone(),
                            };
                            (Progress::Proved { rules }, Some(proofs))
                        }
                        false => {
                            let refused = Progress::Refused {
                                refused,
                                why: vec![text("not proved").into()],
                                rules,
                                areas: None,
                            };
                            (refused, None)
                        }
                    }
                }
            },
        };
        self.reach(Step::Proved);
        let mut state = self.locked()?;
        if state.why_ended().is_some() || state.own.going_on(call).is_none() {
            return Ok(());
        }
        let is_proved = proofs.is_some();
        match proofs {
            Some(proofs) => {
                state.own.proofs.insert(call, proofs);
            }
            None => {
                state.own.marked.remove(&call);
            }
        }
        let now = (state.own.generation, state.rules.version());
        if is_proved && !is_proved_again && submission.checked_for != Some(now) {
            // The checks come again, and then this, with the same proofs.
            return self.moved(&mut state, call, Progress::Proving, questions);
        }
        self.moved(&mut state, call, to, questions)
    }

    /// Compares the accepted rules with the same and this submission, on all programs. Nobody
    /// waits for this: the state is only locked before and afterwards.
    fn measure_submission(&self, call: u64) -> Result<(), String> {
        let (rules, version, after) = {
            let state = self.locked()?;
            let own = &state.own;
            if state.why_ended().is_some() || own.going_on(call).is_none() {
                return Ok(());
            }
            let submission = &own.submissions[&call];
            if submission.checked_for != Some((own.generation, state.rules.version())) {
                // They have just changed, so the checks come first.
                return Ok(());
            }
            // Only what this program has proved.
            let proofs = own.proofs.get(&call).ok_or("a proof is missing")?;
            let new = proofs.rules.iter().map(|rule| rule.marked().clone());
            let rules = state.rules.marked();
            let after = preview(rules.clone(), &submission.removed(), new.collect());
            (set_of(&rules), state.rules.version(), after)
        };
        let after = match after {
            Ok(after) => set_of(&after),
            Err(why) => return self.not_measured(call, Failed::Tool(why), vec![]),
        };
        let which = Which::Changed {
            version,
            submission: call,
        };
        match self.measure_change((&rules, version), (&after, which), Some(call))? {
            Tried::Later => self.measure_later(),
            Tried::Failed(failed, failures) => self.not_measured(call, failed, failures),
            Tried::Compared(compared) => self.measured(call, Measurement::Compared(compared)),
        }
    }

    /// The only place that compares the accepted rules of this version with changed ones. `call`
    /// is the submission that wants the change, if there is one. An error only if the run cannot
    /// go on.
    fn measure_change(
        &self,
        (rules, version): (&RuleSet, u64),
        changed: (&RuleSet, Which),
        call: Option<u64>,
    ) -> Result<Tried, String> {
        let parts = self.trials.as_ref().zip(self.harness.measurer.as_ref());
        let (trials, measurer) = parts.ok_or("this optimization cannot measure")?;
        let mut notes = vec![];
        let start = Instant::now();
        let sides = trials.sides((rules, version), changed, &mut notes);
        let prepare = start.elapsed();
        self.note_compiler(call, notes)?;
        let sides = match sides {
            Ok(Some(sides)) => sides,
            Ok(None) => return Ok(Tried::Later),
            // This was an earlier build, and the one for this change goes on.
            Err(Failed::BuildAgain(why)) => {
                self.compiler_failed(call, why, None)?;
                return Ok(Tried::Later);
            }
            Err(failed) => return Ok(Tried::Failed(failed, vec![])),
        };
        self.reach(Step::Prepared);
        let compared = measurer.compare(&sides, version, prepare);
        let stopped = stopped(&sides);
        if stopped.is_some() {
            // Otherwise, the function would still be missing in the next try. After any other
            // failure, both sides are complete.
            sides.iter().for_each(Side::forget);
        }
        let mut compared = match (compared, stopped) {
            (Err(none), _) => return Ok(Tried::Failed(Failed::Tool(none.why), none.failures)),
            // After a wrong result, nothing is measured again, so this must stay.
            (Ok(compared), Some(why)) if compared.wrong_results().is_empty() => {
                return Ok(Tried::Failed(Failed::Tool(why), compared.failures()));
            }
            (Ok(compared), _) => compared,
        };
        // Only an agent reads them.
        let wants_shares = call.is_some();
        if wants_shares && is_slower(&compared) {
            let [old, new] = &sides;
            match self.changed_shares((trials, measurer), [(rules, old), (changed.0, new)]) {
                Ok(changes) => compared.changed_shares = Some(changes),
                Err(why) => {
                    let why = format!("the changed shares of the rules are not known: {why}");
                    self.compiler_failed(call, why, None)?;
                }
            }
        }
        drop(sides);
        self.reach(Step::Measured);
        Ok(Tried::Compared(Box::new(compared)))
    }

    /// LLVM is being built.
    fn measure_later(&self) -> Result<(), String> {
        self.locked()?.own.not_before = Some(Instant::now() + MEASURE_AGAIN);
        Ok(())
    }

    /// Only the log says why. `failures` are all programs that failed. If the rules are not the
    /// reason, it is measured once more, but not after a wrong result: that never gets lost.
    fn not_measured(
        &self,
        call: u64,
        failed: Failed,
        failures: Vec<ProgramFailure>,
    ) -> Result<(), String> {
        let (result, why) = match failed {
            Failed::Build(why) => (Measurement::NotBuilt, why),
            failed => (Measurement::ToolFailed { failures }, failed.why()),
        };
        self.compiler_failed(Some(call), why, None)?;
        let is_problem = matches!(result, Measurement::ToolFailed { .. });
        if is_problem && result.wrong_results().is_empty() {
            let mut state = self.locked()?;
            if state.own.measured_again.insert(call) {
                return Ok(());
            }
        }
        self.measured(call, result)
    }

    /// Also if the round or the run has ended in the meantime: a wrong result must never get
    /// lost.
    fn measured(&self, submission: u64, result: Measurement) -> Result<(), String> {
        let mut state = self.locked()?;
        state.own.measured_again.remove(&submission);
        self.log(&mut state, Happened::Measured { submission, result })?;
        Ok(())
    }
}

/// What wants to change the rules, see [`Optimization::commit`].
enum ChangedBy {
    /// The submission of this call. It was measured for this version of the rules.
    Submission { call: u64, measured_for: u64 },
    /// See [`Optimization::try_start_rules`].
    Tool,
}

/// What came out of one try to measure a change of the rules.
enum Tried {
    /// LLVM is being built.
    Later,
    /// With all programs that failed, whatever the reason.
    Failed(Failed, Vec<ProgramFailure>),
    Compared(Box<ComparedRules>),
}

/// What `accept` does next with the submission of this call.
enum Next<'m> {
    /// Checks it again. This thread has it already.
    Check(u64),
    /// Decides about it.
    Accept {
        call: u64,
        /// Of the accepted rules.
        version: u64,
        /// All rules as they would be then.
        after: Vec<Marked<'m>>,
        /// If no program notices it, so that the costs have to say whether it is right.
        unnoticed: Option<Unnoticed<'m>>,
    },
    /// It can never be accepted.
    Refuse(u64, (Reason, String)),
}

/// A thread works on this submission, and no other one does until this is dropped.
struct Working<'r, 'm> {
    run: &'r Optimization<'m>,
    call: u64,
}

impl Drop for Working<'_, '_> {
    fn drop(&mut self) {
        // After a crash, the whole run must continue again, and forgets this too.
        let state = self.run.state.lock();
        let mut state = state.unwrap_or_else(PoisonError::into_inner);
        state.own.busy.remove(&self.call);
        state.bell.ring();
    }
}

impl<'m> Work<'m> {
    fn is_new(&self, agent: &str) -> Result<(), String> {
        match self.agents.contains_key(agent) {
            true => Err(format!("there was an agent named `{agent}` already")),
            false => Ok(()),
        }
    }

    fn orchestrator(&self) -> Option<&String> {
        let mut agents = self.agents.iter();
        let found = agents
            .find(|(_, agent)| agent.area.is_none() && !agent.is_reporter && agent.gone.is_none());
        found.map(|(name, _)| name)
    }

    fn has_area(&self, name: &str) -> bool {
        let areas = self.areas.areas();
        areas.is_none_or(|areas| areas.iter().any(|area| area.name == name))
    }

    fn area_of(&self, agent: &str) -> &str {
        let agent = self.agents.get(agent);
        agent
            .and_then(|agent| agent.area.as_deref())
            .unwrap_or_default()
    }

    fn entries_of(&self, area: &str) -> &[String] {
        let mut areas = self.areas.areas().unwrap_or_default().iter();
        let found = areas.find(|found| found.name == area);
        found.map_or(&[], |area| &area.entries)
    }

    /// Whether this agent, or one that it follows, has submitted exactly this accepted rule.
    fn has_written(&self, agent: &str, text: &str) -> bool {
        let mut own = self.submissions.values();
        own.any(|submission| {
            submission.is_accepted
                && submission.agent == agent
                && submission.new.iter().any(|(new, _)| new == text)
        })
    }

    /// The line of the call of a submission.
    fn submission(&self, agent: &str, number: u64) -> Result<u64, String> {
        let mut all = self.submissions.iter();
        let found = all.find(|(_, found)| found.agent == agent && found.number == number);
        let found = found.map(|(call, _)| *call);
        found.ok_or_else(|| fill("no submission", &[("number", &number)]))
    }

    /// If there is still something to do for it.
    fn going_on(&self, call: u64) -> Option<&Submission> {
        let submission = self.submissions.get(&call)?;
        let is_refused = matches!(submission.state, Progress::Refused { .. });
        let is_ready = is_refused || submission.is_accepted;
        let is_left = submission.is_over && !submission.goes_on_alone();
        (!is_ready && !is_left).then_some(submission)
    }

    /// Whether the last checks and the result of a submission belong to these accepted rules,
    /// and nothing else has changed since. Its rules must also be proved by this program.
    fn is_current(&self, call: u64, version: u64) -> bool {
        let submission = &self.submissions[&call];
        let is_measured = matches!(
            &submission.measured,
            Some(Measurement::Compared(compared)) if compared.version == version
        );
        let is_checked = submission.checked_for == Some((self.generation, version));
        let is_proved = matches!(submission.state, Progress::Proved { .. });
        is_measured && is_checked && is_proved && self.proofs.contains_key(&call)
    }

    /// Whether there are numbers of a submission, and this program has proved its rules.
    fn shows_numbers(&self, call: u64) -> bool {
        let measured = &self.submissions[&call].measured;
        matches!(measured, Some(Measurement::Compared(_))) && !self.is_proved_before(call)
    }

    fn compared(&self, call: u64) -> Option<&ComparedRules> {
        match &self.submissions[&call].measured {
            Some(Measurement::Compared(compared)) if self.shows_numbers(call) => Some(compared),
            _ => None,
        }
    }

    /// Whether no answer has shown the newest result of a submission yet. For an accepted one,
    /// this does not matter any more.
    fn is_new_result(&self, call: u64) -> bool {
        let submission = &self.submissions[&call];
        !submission.is_accepted && submission.seen != submission.measured
    }

    /// How many submissions of an agent are not ready, without those that wait for somebody.
    fn unfinished(&self, agent: &str) -> usize {
        let own = self.submissions.values().filter(|submission| {
            let is_unfinished = match submission.state {
                Progress::Checking | Progress::Checked { .. } | Progress::Proving => true,
                Progress::Proved { .. } => submission.end(self.measures).is_none(),
                Progress::Asking { .. } | Progress::Waiting { .. } | Progress::Refused { .. } => {
                    false
                }
            };
            submission.agent == agent && is_unfinished && !submission.is_over
        });
        own.count()
    }

    /// Whether only an earlier program has proved it, which does not count.
    fn is_proved_before(&self, call: u64) -> bool {
        let submission = &self.submissions[&call];
        let is_proved = matches!(submission.state, Progress::Proved { .. });
        // The accepted rules are proved again before anything else.
        is_proved && !submission.is_accepted && !self.proofs.contains_key(&call)
    }

    fn shown(&self, call: u64) -> SubmissionState {
        let submission = &self.submissions[&call];
        match submission.state {
            Progress::Checking => SubmissionState::BeingChecked,
            Progress::Asking { .. } => SubmissionState::WaitsForOrchestrator,
            Progress::Waiting { .. } => SubmissionState::NotWorthwhileYet,
            Progress::Checked { .. } => SubmissionState::WaitsForProof,
            Progress::Proving => SubmissionState::BeingProved,
            Progress::Proved { .. } if self.is_proved_before(call) => SubmissionState::BeingProved,
            Progress::Proved { .. } | Progress::Refused { .. } => {
                let is_measured = matches!(self.busy.get(&call), Some(Stage::Measure));
                let end = submission.end(self.measures);
                end.unwrap_or(match is_measured {
                    true => SubmissionState::BeingMeasured,
                    false => SubmissionState::WaitsForMeasurement,
                })
            }
        }
    }

    /// What an agent hears about each of its open questions if no orchestrator works any more.
    /// They stay open for the final report (Q468).
    fn nobody_answers(&self) -> Option<&'static str> {
        self.lead.is_abandoned().then(|| text("nobody answers"))
    }

    /// For the agent: each rule that is not worthwhile, and what else is in the way. The text
    /// about the questions depends on whether somebody still answers them now.
    fn why_it_waits(&self, costs: &[ComparedSides], held: Option<&Held>) -> Vec<String> {
        let costs = costs.iter().filter_map(ComparedSides::why_it_waits);
        let held = held.map(|held| match held {
            Held::Tool(why) => fill("held by the tool", &[("why", why)]),
            Held::Questions if self.lead.is_abandoned() => text("held without answers").into(),
            Held::Questions => text("held by questions").into(),
        });
        costs.chain(held).collect()
    }

    /// This answer, if a submission waits for the orchestrator.
    fn lost_question(&self, call: u64) -> Option<&'static str> {
        let is_asking = matches!(self.submissions[&call].state, Progress::Asking { .. });
        self.nobody_answers().filter(|_| is_asking)
    }

    /// Whether a thread still has to do something for it, now or later.
    fn has_work(&self, call: u64) -> bool {
        self.going_on(call)
            .is_some_and(|submission| match submission.state {
                Progress::Checking | Progress::Checked { .. } | Progress::Proving => true,
                Progress::Proved { .. } => {
                    self.is_proved_before(call) || submission.end(self.measures).is_none()
                }
                Progress::Asking { .. } | Progress::Waiting { .. } | Progress::Refused { .. } => {
                    false
                }
            })
    }

    /// Whether any submission waits for something that a thread has to do, also if it must wait
    /// for its turn or for LLVM first, or is being measured. One that is being checked or
    /// proved does not wait. `version` is that of the accepted rules.
    fn is_any_waiting(&self, version: u64) -> bool {
        let mut stages = self.busy.values();
        let waits = |call: &u64| self.has_work(*call) && !self.busy.contains_key(call);
        stages.any(|stage| *stage == Stage::Measure)
            || self.submissions.keys().any(waits)
            || self.may_wake(version).is_some()
    }

    /// Those that wait because of their costs are looked at again after each change of the rules
    /// or areas, after a restart, and if there can be room for their questions, because each end
    /// of a question changes `generation`.
    fn may_wake(&self, version: u64) -> Option<u64> {
        let now = Some((self.generation, version));
        let mut calls = self.submissions.iter();
        let found = calls.find(|(call, submission)| {
            matches!(submission.state, Progress::Waiting { .. })
                && submission.checked_for != now
                && self.going_on(**call).is_some()
                && !self.busy.contains_key(call)
        });
        found.map(|(call, _)| *call)
    }

    /// At most `most` submissions of each agent are in the queue, from the first check to the
    /// end of the measurement (Q426). An answer of the orchestrator can release many at once,
    /// and nobody should wait for all of them.
    fn fill_queue(&mut self, most: usize) {
        self.leave_queue();
        let mut queue = mem::take(&mut self.queue);
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for call in &queue {
            *counts.entry(&self.submissions[call].agent).or_default() += 1;
        }
        // What a call of the agent itself checks already comes first.
        for call in self.busy.keys().chain(self.submissions.keys()) {
            if queue.contains(call) || !self.has_work(*call) {
                continue;
            }
            let count = counts.entry(&self.submissions[call].agent).or_default();
            if *count < most {
                *count += 1;
                queue.push(*call);
            }
        }
        self.queue = queue;
    }

    /// Whatever has nothing to do now loses its place, and gets in at the end later. Otherwise,
    /// a submission that was in the queue during its first check would come back from the
    /// orchestrator before all that arrived in the meantime.
    fn leave_queue(&mut self) {
        let mut queue = mem::take(&mut self.queue);
        queue.retain(|call| self.has_work(*call));
        self.queue = queue;
    }

    /// The first submission of the queue that can go on. Only one of all is measured at a time.
    fn claim(&mut self, version: u64, most: usize) -> Option<(u64, Stage)> {
        self.fill_queue(most);
        let is_waiting = self.not_before.is_some_and(|time| Instant::now() < time);
        let can_measure = !is_waiting && self.busy.values().all(|stage| *stage != Stage::Measure);
        let now = Some((self.generation, version));
        let next = |call: &u64| {
            let submission = &self.submissions[call];
            let stage = match submission.state {
                _ if self.going_on(*call).is_none() || self.busy.contains_key(call) => return None,
                Progress::Checking => Stage::Check,
                Progress::Checked { .. } | Progress::Proving => {
                    match submission.checked_for == now {
                        true => Stage::Proof,
                        false => Stage::Check,
                    }
                }
                Progress::Proved { .. } if self.is_proved_before(*call) => Stage::Proof,
                Progress::Proved { .. } if submission.end(self.measures).is_some() => return None,
                // Another submission was accepted in the meantime, or the areas have changed.
                Progress::Proved { .. } if submission.checked_for != now => Stage::Check,
                Progress::Proved { .. } if can_measure => Stage::Measure,
                Progress::Proved { .. }
                | Progress::Asking { .. }
                | Progress::Waiting { .. }
                | Progress::Refused { .. } => return None,
            };
            Some((*call, stage))
        };
        // Those that wait because of their costs come last, so nobody waits for them.
        let may_wake = || Some((self.may_wake(version)?, Stage::Check));
        let (call, stage) = self.queue.iter().find_map(next).or_else(may_wake)?;
        self.busy.insert(call, stage);
        Some((call, stage))
    }

    /// The state after a check. One that waits already is not refused because the tool failed or
    /// had no answer in time: that says nothing about its rules.
    fn keeps_waiting(&self, call: u64, to: Progress) -> Progress {
        let (Progress::Waiting { costs, .. }, Progress::Refused { refused, why, .. }) =
            (&self.submissions[&call].state, &to)
        else {
            return to;
        };
        let is_from_tool = |reason: &Reason| {
            use Reason::{NoAnswer, ProofError, ToolFailed, Unknown};
            matches!(reason, NoAnswer | ProofError | ToolFailed | Unknown)
        };
        if refused.is_empty() || !refused.iter().all(is_from_tool) {
            return to;
        }
        Progress::Waiting {
            costs: costs.clone(),
            held: Some(Held::Tool(why.join(". Also, "))),
        }
    }

    /// The state if [`Optimization::may_wait`] says no. A submission that waits already keeps
    /// waiting until fewer questions are open. If its questions alone are too many, or one is
    /// too long, that can never happen.
    fn has_no_room(
        &self,
        call: u64,
        to: &Progress,
        options: &Options,
        (reason, why): (Reason, String),
    ) -> Progress {
        let submission = &self.submissions[&call];
        let can_fit =
            matches!(to, Progress::Asking { parts } if parts.len() <= options.open_questions);
        let is_waiting = matches!(submission.state, Progress::Waiting { .. });
        if !is_waiting || !can_fit || reason != Reason::TooManyQuestions {
            return refusal([(reason, why)]);
        }
        Progress::Waiting {
            costs: vec![],
            held: Some(Held::Questions),
        }
    }

    /// What the areas say now, with the rules that its last check found to be needed.
    fn decisions(&self, model: &TargetModel, call: u64) -> Vec<Decision> {
        let submission = &self.submissions[&call];
        submission.decided(model, &self.areas, Some(&submission.needed))
    }

    /// The news that the agent did not get from this program. If one says that something is
    /// proved, this ends there until it is proved again: the log only knows up to which line
    /// the agent got all news.
    fn unread(&self, agent: &str) -> impl Iterator<Item = &(u64, Item)> {
        let agent = self.agents.get(agent);
        let answered = agent.map_or(&[][..], |agent| &agent.answered);
        let news = agent
            .into_iter()
            .flat_map(|agent| agent.news.iter().filter(|new| place(new) > agent.given));
        let news = news.take_while(|(_, item)| match item {
            Item::Ended(call) | Item::Handed(call) => !self.is_proved_before(*call),
            _ => true,
        });
        // An answer says it already.
        news.filter(move |(line, item)| {
            let open = self.telling.iter();
            let open = open.filter(|(call, _)| !self.is_lost(**call));
            let mut telling = open.map(|(_, telling)| telling).chain(answered);
            !telling.any(|telling| telling.is_about(*line, item))
        })
    }

    /// `None` if it is not true any more.
    fn show(&self, model: &TargetModel, item: &Item) -> Option<News> {
        let number = |submission: &u64| self.submissions[submission].number;
        Some(News::Text(match item {
            Item::Ended(submission) => {
                let own = &self.submissions[submission];
                let what = match own.end(self.measures)? {
                    SubmissionState::Proved if own.has_waited && self.measures => "news worthwhile",
                    SubmissionState::Proved => "news proved",
                    SubmissionState::Measured => "news measured",
                    SubmissionState::NotMeasured => "news not measured",
                    SubmissionState::Refused => "news refused",
                    _ => return None,
                };
                fill(what, &[("number", &number(submission))])
            }
            Item::Waits(submission) => {
                let Progress::Waiting { costs, held } = &self.submissions[submission].state else {
                    return None;
                };
                let why = self.why_it_waits(costs, held.as_ref()).join(". ");
                fill(
                    "news waits",
                    &[("number", &number(submission)), ("why", &why)],
                )
            }
            Item::Handed(submission) => {
                let own = &self.submissions[submission];
                let is_new = own.end(self.measures) == Some(SubmissionState::Proved);
                if !is_new {
                    return None;
                }
                fill("news handed", &[("number", &number(submission))])
            }
            Item::Decided {
                submission,
                rules,
                is_allowed,
            } => {
                let what = match is_allowed {
                    true => "news in scope",
                    false => "news outside",
                };
                let rules = quoted(rules);
                fill(what, &[("number", &number(submission)), ("rules", &rules)])
            }
            Item::Appeal {
                submission,
                is_allowed,
            } => {
                let what = match is_allowed {
                    true => "news appeal",
                    false => "news no appeal",
                };
                fill(what, &[("number", &number(submission))])
            }
            Item::Area => text("news area").into(),
            Item::AreaStays => text("news area stays").into(),
            Item::NobodyAnswers => self.nobody_answers()?.into(),
            Item::AreaEnded { area, reason } => {
                let area = quoted(std::slice::from_ref(area));
                fill("news ended", &[("area", &area), ("reason", reason)])
            }
            Item::Accepted(call) | Item::Worthwhile(call) => {
                let what = match item {
                    Item::Accepted(_) => "news accepted",
                    _ => "news other worthwhile",
                };
                let Submission { agent, area, .. } = &self.submissions[call];
                let agent = quoted(std::slice::from_ref(agent));
                let area = quoted(std::slice::from_ref(area));
                let values: [(&str, &dyn std::fmt::Display); 3] = [
                    ("number", &number(call)),
                    ("agent", &agent),
                    ("area", &area),
                ];
                fill(what, &values)
            }
            Item::Question(number) => {
                let questions = self.together_with(model, *number);
                // The others come with the first one. One that joins later is no news, because
                // the answer holds for it too.
                questions.first().filter(|(first, _)| first == number)?;
                let shown = self.shown_question(model, &questions)?;
                return Some(News::Question(Box::new(shown)));
            }
            Item::Reported(agent) => {
                let area = quoted(&[self.area_of(agent).into()]);
                let agent = quoted(std::slice::from_ref(agent));
                fill("news reported", &[("agent", &agent), ("area", &area)])
            }
        }))
    }

    fn questions_of(&self, agent: &str) -> impl Iterator<Item = (&u64, &Question)> {
        let questions = self.questions.iter();
        let questions = questions.map(|(number, (_, question))| (number, question));
        questions.filter(move |(_, question)| {
            agent
                == match question {
                    Question::Rule { submission, .. } => &self.submissions[submission].agent,
                    Question::Asked { agent, .. } => agent,
                }
        })
    }

    /// How many answers of the orchestrator this agent waits for.
    fn open_questions(&self, model: &TargetModel, agent: &str) -> usize {
        let questions = self.questions_of(agent);
        let questions = questions.map(|(number, question)| (*number, question));
        self.together(model, questions).len()
    }

    /// Those that the orchestrator sees as one question, and answers together: new rules of one
    /// idea with the same outermost operation (Q523), if their notes have the same text, because
    /// a yes only holds for that (Q424). In a later round, an idea can belong to two areas, and
    /// each has a question of its own (Q531). Each has the number of its first one. Old logs have
    /// one number for each rule, so the numbers stay as they were.
    fn together<'a>(
        &self,
        model: &TargetModel,
        questions: impl Iterator<Item = (u64, &'a Question)>,
    ) -> Vec<Vec<(u64, &'a Question)>> {
        let mut all: Vec<(_, Vec<_>)> = vec![];
        for (number, question) in questions {
            let key = match question {
                Question::Rule {
                    submission,
                    edit,
                    part: Part::New,
                } => {
                    let submission = &self.submissions[submission];
                    let rule = submission.rule(*edit, Part::New);
                    let about = rule.and_then(|rule| areas::question(model, Part::New, &rule));
                    about.map(|about| {
                        let (area, note) = (&submission.area, &submission.note.text);
                        (area, &submission.idea, note, about)
                    })
                }
                _ => None,
            };
            match all
                .iter_mut()
                .find(|(other, _)| key.is_some() && *other == key)
            {
                Some((_, questions)) => questions.push((number, question)),
                None => all.push((key, vec![(number, question)])),
            }
        }
        all.into_iter().map(|(_, questions)| questions).collect()
    }

    fn all_together(&self, model: &TargetModel) -> Vec<Vec<(u64, &Question)>> {
        let questions = self.questions.iter();
        self.together(
            model,
            questions.map(|(number, (_, question))| (*number, question)),
        )
    }

    /// With this one itself. Nothing if it is not open.
    fn together_with(&self, model: &TargetModel, number: u64) -> Vec<(u64, &Question)> {
        let mut all = self.all_together(model).into_iter();
        let found = all.find(|questions| questions.iter().any(|(other, _)| *other == number));
        found.unwrap_or_default()
    }

    /// Everything that the orchestrator still has to answer.
    fn shown_questions(&self, model: &TargetModel) -> Vec<OpenQuestion> {
        let all = self.all_together(model).into_iter();
        all.filter_map(|questions| self.shown_question(model, &questions))
            .collect()
    }

    fn asked_by(&self, agent: &str, about: Asked, text: &str) -> Question {
        Question::Asked {
            agent: agent.into(),
            about,
            text: text.into(),
            entries: self.entries_of(self.area_of(agent)).to_vec(),
        }
    }

    /// As one, see [`Self::together`]. Nobody needs to have asked them yet.
    fn shown_question(
        &self,
        model: &TargetModel,
        questions: &[(u64, &Question)],
    ) -> Option<OpenQuestion> {
        let (number, question) = *questions.first()?;
        let (agent, subject) = match question {
            Question::Rule {
                submission,
                edit,
                part,
            } => {
                let submission = &self.submissions[submission];
                let rule = submission.rule(*edit, *part)?.text(model);
                let note = submission.note.clone();
                let subject = match part {
                    Part::New => {
                        let mut rules = vec![];
                        for (_, question) in questions {
                            if let Question::Rule {
                                submission,
                                edit,
                                part,
                            } = question
                            {
                                let rule = self.submissions[submission].rule(*edit, *part)?;
                                let rule = rule.text(model);
                                // A second submission can have the same one.
                                if !rules.contains(&rule) {
                                    rules.push(rule);
                                }
                            }
                        }
                        Subject::NewRule { rules, note }
                    }
                    Part::Old => Subject::OldRule {
                        rule,
                        wants_to: match submission
                            .judged(|submission| submission.edits[*edit].removes(*part))
                        {
                            true => OldRuleChange::Remove,
                            false => OldRuleChange::Replace,
                        },
                        note,
                    },
                };
                (&submission.agent, subject)
            }
            Question::Asked {
                agent, about, text, ..
            } => {
                let text = text.clone();
                let subject = match about {
                    Asked::AreaTooLarge => Subject::AreaTooLarge { text },
                    Asked::RefusedIdea { submission } => {
                        let submission = &self.submissions[submission];
                        let old = submission.old.iter();
                        Subject::RefusedIdea {
                            rules: submission.text.clone(),
                            replaces: old.map(|old| without_comments(model, old)).collect(),
                            outside: submission.outside(match &submission.state {
                                Progress::Refused { areas, .. } => areas.as_deref()?,
                                _ => return None,
                            }),
                            note: submission.note.clone(),
                            text,
                        }
                    }
                };
                (agent, subject)
            }
        };
        Some(OpenQuestion {
            question: number,
            agent: agent.clone(),
            area: self.area_of(agent).into(),
            subject,
        })
    }

    /// The orchestrator gets all open questions again, and the other news that it has not got.
    fn ask_again(&mut self) {
        let open = self.questions.iter();
        let open = open.map(|(number, (line, _))| (*line, Item::Question(*number)));
        let open: Vec<_> = open.collect();
        let name = self.orchestrator().cloned();
        if let Some(agent) = name.and_then(|name| self.agents.get_mut(&name)) {
            agent
                .news
                .retain(|(_, item)| !matches!(item, Item::Question(_)));
            agent.news.extend(open);
            agent.news.sort_by_key(|(line, _)| *line);
        }
    }

    fn tell(&mut self, agent: &str, line: u64, item: Item) {
        // Each one shows the last state, so an earlier one would say the same.
        if let Item::Ended(call) | Item::Waits(call) = item {
            self.forget_end(call, line);
        }
        if let Some(agent) = self.agents.get_mut(agent) {
            // Twice in one answer, these would say the same.
            let is_same = |other: &Item| match (&item, other) {
                (Item::Question(new), Item::Question(old)) => new == old,
                (Item::Reported(new), Item::Reported(old)) => new == old,
                _ => false,
            };
            agent.news.retain(|(_, other)| !is_same(other));
            agent.news.push((line, item));
        }
    }

    fn open_question(&mut self, line: u64, question: Question) {
        self.asked += 1;
        self.questions.insert(self.asked, (line, question));
        self.tell_orchestrator(line, Item::Question(self.asked));
    }

    /// After a change of what is in scope: the submissions that need no answer any more go on.
    fn look_again(&mut self, model: &TargetModel, line: u64) {
        self.generation += 1;
        let first = |own: &Self| -> BTreeSet<u64> {
            let all = own.all_together(model).into_iter();
            all.filter_map(|questions| Some(questions.first()?.0))
                .collect()
        };
        let before = first(self);
        let calls: Vec<_> = self.submissions.keys().copied().collect();
        for call in calls {
            if !matches!(self.submissions[&call].state, Progress::Asking { .. }) {
                continue;
            }
            let decisions = self.decisions(model, call);
            let is_open = |edit: usize, part: &Part| match &decisions[edit] {
                Decision::Ask(parts) => parts.contains(part),
                _ => false,
            };
            let is_refused = !self.submissions[&call].outside(&decisions).is_empty();
            let mut left = 0;
            self.questions.retain(|_, (_, question)| match question {
                Question::Rule {
                    submission,
                    edit,
                    part,
                } if *submission == call => {
                    let is_left = !is_refused && is_open(*edit, part);
                    left += usize::from(is_left);
                    is_left
                }
                _ => true,
            });
            let asks = decisions.iter().map(|decision| match decision {
                Decision::Ask(parts) => parts.len(),
                _ => 0,
            });
            // Also if there are new questions: the checks ask them.
            if left == 0 || left != asks.sum::<usize>() {
                self.questions.retain(|_, (_, question)| match question {
                    Question::Rule { submission, .. } => *submission != call,
                    Question::Asked { .. } => true,
                });
                if let Some(submission) = self.submissions.get_mut(&call) {
                    submission.state = Progress::Checking;
                }
            }
        }
        // If the first rule of a question needs no answer any more, the others go on under
        // another number, which the orchestrator does not know yet.
        for number in first(self).difference(&before) {
            self.tell_orchestrator(line, Item::Question(*number));
        }
    }

    fn add(&mut self, model: &TargetModel, line: u64, event: &Event) {
        match event {
            Event::Optimizes(start) => {
                self.measures = start.programs.is_some();
                let areas = Areas::new(model, start.has_areas, vec![]);
                self.areas = areas.expect("there is no area to refuse");
                self.start_rules = start_rules::Tries::new(model, start);
            }
            Event::Called { agent, call } => {
                self.arrived(agent);
                self.callers.insert(line, agent.clone());
                if let Call::Report(report) = call {
                    self.add_report(line, agent, report);
                }
                if matches!(call, Call::SubmitChange(_) | Call::WriteNotes(_)) {
                    self.calls.insert(line, call.clone());
                }
                if let Some(source) = source_of(event, LogOf::Optimization) {
                    self.accept_calls.insert(line, source);
                }
                // It is kept until the answer, because a change only names its call.
                if let Call::Accept(arguments) = call
                    && let Ok(submission) = self.submission(agent, arguments.submission)
                {
                    self.accepts.insert(line, submission);
                }
            }
            Event::Changed(change) => {
                let source = self.accept_calls.get(&change.call()).cloned();
                self.added_by.push(source);
                self.start_rules.rules_changed(change.call());
                self.accepted(model, line, change.call());
            }
            Event::Answered {
                call,
                answer,
                refused,
                ..
            } => {
                self.calls.remove(call);
                self.accepts.remove(call);
                // An error can also say that a submission is refused, but not if the program
                // stopped or the agent may not go on.
                let is_lost = [Reason::Stopped, Reason::Ended];
                let is_lost = is_lost.iter().any(|reason| refused.contains(reason));
                let is_lost = is_lost || self.is_lost(*call);
                let caller = self.callers.remove(call);
                let mut tellings = vec![];
                if let Some(mut telling) = self.telling.remove(call) {
                    telling.result = telling.result.filter(|_| answer.is_ok());
                    tellings.push(telling);
                }
                // Another thread can be faster than the answer, which then says less.
                let told = answer.as_ref().ok().and_then(|answer| answer.get("state"));
                let now = self.submissions.get(call).and_then(|submission| {
                    let waits = matches!(submission.state, Progress::Waiting { .. });
                    let waits = waits.then_some(SubmissionState::NotWorthwhileYet);
                    Some((submission, waits.or_else(|| submission.end(self.measures))?))
                });
                if let Some((submission, now)) = now {
                    if told == Some(&json!(now)) {
                        tellings.push(Telling {
                            submission: *call,
                            result: None,
                            end: Some(line + 1),
                        });
                    }
                    let agent = submission.agent.clone();
                    let item = match now {
                        SubmissionState::NotWorthwhileYet => Item::Waits,
                        _ => Item::Ended,
                    };
                    self.tell(&agent, line, item(*call));
                }
                if let Some(caller) = caller
                    && let Some(caller) = self.agents.get_mut(&caller)
                    && !is_lost
                {
                    caller.answered.append(&mut tellings);
                }
            }
            Event::Optimization(happened) => {
                self.start_rules.follow(line, happened);
                self.follow_lead(line, happened);
                self.follow(model, line, happened);
            }
            Event::Runner(event) => self.follow_runner(line, event),
            _ => {}
        }
    }

    fn follow(&mut self, model: &TargetModel, line: u64, happened: &Happened) {
        match happened {
            Happened::AreasSet { .. } | Happened::AgentWanted { .. } => {
                let mut areas = self.areas.areas().unwrap_or_default().to_vec();
                leading::follow_areas(&mut areas, happened);
                let entries = |own: &Self| -> Vec<_> {
                    let agents = own.agents.iter();
                    let agents = agents.filter_map(|(name, agent)| {
                        let entries = own.entries_of(agent.area.as_deref()?);
                        Some((name.clone(), entries.to_vec()))
                    });
                    agents.collect()
                };
                let before = entries(self);
                let changed = self.areas.change(model, areas);
                changed.expect("they were checked before they were written");
                for (old, (agent, new)) in before.into_iter().zip(entries(self)) {
                    if old.1 != new {
                        self.tell(&agent, line, Item::Area);
                    }
                }
                // Without areas, the round ends next, and its open questions stay as they are.
                match self.areas.areas() {
                    Some([]) => self.generation += 1,
                    _ => self.look_again(model, line),
                }
            }
            Happened::ReportBegan { agent } => {
                self.agents
                    .insert(agent.clone(), Agent::new(agent, None, true));
            }
            Happened::Began { agent, area, ideas } => {
                let new = Agent {
                    submissions: ideas.len() as u64,
                    ..Agent::new(agent, area.clone(), false)
                };
                self.agents.insert(agent.clone(), new);
                for (idea, number) in ideas.iter().zip(1..) {
                    if let Some(submission) = self.submissions.get_mut(idea) {
                        submission.hand_over(agent, area.as_deref().unwrap_or_default(), number);
                    }
                }
                if area.is_none() {
                    self.ask_again();
                }
            }
            Happened::TookOver { old, new } => self.take_over(model, line, old, new),
            Happened::ProcessStopped { agent, .. } => {
                if let Some(agent) = self.agents.get_mut(agent) {
                    agent.given = (0, 0);
                    agent.answered.clear();
                    agent.stopped = line;
                }
            }
            Happened::RoundEnded { .. } => {
                let agents = self.agents.values_mut();
                let agents = agents.filter(|agent| agent.area.is_some() && agent.gone.is_none());
                agents.for_each(|agent| agent.gone = Some(text("round ended")));
                let appeals: BTreeSet<_> = self
                    .questions
                    .values()
                    .filter_map(|(_, question)| match question {
                        Question::Asked {
                            about: Asked::RefusedIdea { submission },
                            ..
                        } => Some(*submission),
                        _ => None,
                    })
                    .collect();
                for (call, submission) in &mut self.submissions {
                    // What nobody took after an earlier round stays as it was.
                    if !submission.is_over {
                        submission.was_asking = appeals.contains(call)
                            || matches!(submission.state, Progress::Asking { .. });
                    }
                    submission.is_over = true;
                    // One that waits because of its costs, or did a moment ago, goes on.
                    if !submission.goes_on_alone()
                        && !matches!(
                            submission.state,
                            Progress::Proved { .. } | Progress::Refused { .. }
                        )
                    {
                        let why = text("round ended");
                        submission.state = refusal([(Reason::Ended, why.into())]);
                    }
                }
                self.questions.clear();
                self.areas.end_round();
                self.generation += 1;
            }
            // See `start_rules`.
            Happened::TriedWithout(_) | Happened::StartRulesTried => {}
            // See `follow_lead`.
            Happened::EndRefused { .. }
            | Happened::RunEnded { .. }
            | Happened::ReportWritten { .. } => {}
            Happened::NoteWritten { call, agent, name } => {
                if let Some(Call::WriteNotes(arguments)) = self.calls.get(call) {
                    let key = (agent.clone(), name.clone());
                    self.notes.insert(key, arguments.text.clone());
                }
            }
            Happened::Submitted {
                call,
                agent,
                number,
                replaced,
                note,
            } => {
                let Some(Call::SubmitChange(arguments)) = self.calls.get(call) else {
                    return;
                };
                let by = self.agents.get_mut(agent).expect("only an agent submits");
                by.submissions = *number;
                let idea = serde_json::to_string(&[&by.first, &note.name]);
                let read = |text: &str| {
                    let rules = RuleSet::split(model, text).map_err(String::from);
                    rules.expect("they were read before, also when an optimization continues")
                };
                let new = read(&arguments.rules);
                let blocks = arguments.blocks(model, &new);
                let old = replaced.iter().flat_map(|old| read(&old.text));
                let submission = Submission {
                    agent: agent.clone(),
                    number: *number,
                    area: by.area.clone().unwrap_or_default(),
                    idea: idea.expect("two texts can always be written"),
                    text: arguments.rules.clone(),
                    proofs: arguments.proofs.clone(),
                    blocks: blocks.expect("they were read before, like the rules"),
                    facts: vec![],
                    new,
                    replaced: replaced.clone(),
                    old: old.map(|(_, rule)| rule).collect(),
                    note: note.clone(),
                    state: Progress::Checking,
                    checked_for: None,
                    measured: None,
                    seen: None,
                    must_see: false,
                    needed: vec![],
                    undecided: vec![],
                    had_wrong_result: false,
                    has_waited: false,
                    is_waking: false,
                    is_unheard: false,
                    is_wanted: false,
                    was_proved: false,
                    is_accepted: false,
                    is_over: false,
                    was_asking: false,
                    first_agent: None,
                };
                self.submissions.insert(*call, submission);
            }
            Happened::Moved {
                submission: call,
                to,
                heir,
                needed,
                questions,
            } => {
                if let Some(submission) = self.submissions.get_mut(call) {
                    if let Some(needed) = needed {
                        submission.needed.clone_from(needed);
                    }
                    submission.add_facts(model, &questions.proofs);
                }
                self.moved(model, line, *call, to);
                if let Some(heir) = heir {
                    self.inherit(line, *call, heir);
                }
                // Now, because an answer can come before a thread looks for work again.
                self.leave_queue();
            }
            Happened::Measured { submission, result } => {
                let Some(measured) = self.submissions.get_mut(submission) else {
                    return;
                };
                measured.measured = Some(result.clone());
                measured.had_wrong_result |= !result.wrong_results().is_empty();
                let agent = measured.agent.clone();
                // Otherwise the answer to the call says it, as in `moved`.
                if !self.calls.contains_key(submission) {
                    self.tell(&agent, line, Item::Ended(*submission));
                }
                self.leave_queue();
            }
            Happened::Compared { .. } => {}
            Happened::Renewed {
                submission,
                has_new_rules,
            } => {
                let Some(submission) = self.submissions.get_mut(submission) else {
                    return;
                };
                submission.state = Progress::Checking;
                submission.checked_for = None;
                if *has_new_rules {
                    // A newer one than the agent saw does not count.
                    let old = submission.measured.take();
                    submission.seen = submission.seen.take().or(old);
                }
            }
            Happened::MeasurementWanted { submission } => {
                if let Some(submission) = self.submissions.get_mut(submission) {
                    submission.has_waited = false;
                    submission.must_see = true;
                    submission.is_wanted = true;
                }
            }
            Happened::Shown { call, submission } => {
                let shown = self.submissions.get(submission);
                let result = shown.and_then(|shown| shown.measured.clone());
                self.telling(*call, *submission).result = result;
            }
            Happened::NotAccepted { call, submission } => {
                self.telling(*call, *submission).end = Some(line);
            }
            Happened::Asked {
                agent, about, text, ..
            } => {
                if let Asked::RefusedIdea { submission } = about {
                    self.areas.appeal(&self.submissions[submission].idea);
                }
                let question = self.asked_by(agent, *about, text);
                self.open_question(line, question);
            }
            Happened::Decided {
                question,
                is_allowed,
                ..
            } => self.decided(model, line, *question, *is_allowed),
            Happened::Heard {
                agent,
                line,
                question,
            } => {
                if let Some(agent) = self.agents.get_mut(agent) {
                    let heard = (*line, question.unwrap_or(u64::MAX));
                    agent.news.retain(|new| place(new) > heard);
                }
            }
        }
    }

    /// The rules of a submission are accepted now.
    fn accepted(&mut self, model: &TargetModel, line: u64, accept: u64) {
        let Some(call) = self.accepts.get(&accept).copied() else {
            return;
        };
        // The areas cannot have changed since `accept` has tried the same.
        let decisions = self.decisions(model, call);
        let submission = self.submissions.get_mut(&call);
        let submission = submission.expect("only what was submitted is accepted");
        let recorded =
            submission.judged(|submission| self.areas.record(model, submission, &decisions));
        recorded.expect("they were tried before the rules changed");
        submission.is_accepted = true;
        submission.seen = None;
        self.forget_end(call, u64::MAX);
        self.tell_orchestrator(line, Item::Accepted(call));
        // Its rules have an author now, and the old ones have none any more.
        self.look_again(model, line);
    }

    /// Whether nobody reads the answer to this open call, because the process has stopped since,
    /// or another agent has taken over.
    fn is_lost(&self, call: u64) -> bool {
        let caller = self.callers.get(&call);
        let caller = caller.and_then(|caller| self.agents.get(caller));
        caller.is_some_and(|caller| call < caller.stopped)
    }

    /// What the answer to this call will say about this submission.
    fn telling(&mut self, call: u64, submission: u64) -> &mut Telling {
        self.telling.entry(call).or_insert(Telling {
            submission,
            result: None,
            end: None,
        })
    }

    /// The agent makes another call, so it has the answers before it.
    fn arrived(&mut self, agent: &str) {
        self.lead.arrived(agent);
        let answered = self.agents.get_mut(agent);
        let answered = answered.map(|agent| mem::take(&mut agent.answered));
        for telling in answered.unwrap_or_default() {
            let submission = self.submissions.get_mut(&telling.submission);
            // A later agent can have it by now, and that one has not seen the result.
            let Some(submission) = submission.filter(|submission| submission.agent == agent) else {
                continue;
            };
            // `accept` was refused, and has shown the numbers.
            if telling.result.is_some() && telling.end.is_some() {
                submission.must_see = false;
            }
            submission.seen = telling.result.or(submission.seen.take());
            if let Some(line) = telling.end {
                self.forget_end(telling.submission, line);
            }
        }
    }

    /// Up to this line, the agent gets to know what became of a submission in another way.
    fn forget_end(&mut self, call: u64, line: u64) {
        for agent in self.agents.values_mut() {
            let is_it =
                |item: &Item| matches!(item, Item::Ended(one) | Item::Waits(one) if *one == call);
            agent.news.retain(|(at, item)| *at > line || !is_it(item));
        }
    }

    fn take_over(&mut self, model: &TargetModel, line: u64, old: &str, new: &str) {
        let before = self.agents.get_mut(old).expect("it works until now");
        before.gone = Some(text("replaced"));
        // No answer to its calls arrives any more.
        before.stopped = line;
        before.answered.clear();
        let after = Agent {
            first: before.first.clone(),
            submissions: before.submissions,
            news: mem::take(&mut before.news),
            ..Agent::new(new, before.area.clone(), before.is_reporter)
        };
        self.agents.insert(new.into(), after);
        for submission in self.submissions.values_mut() {
            if submission.agent == old {
                submission.agent = new.into();
                submission.must_see = true;
                // Without a result now, `accept` waits for the next one because of `seen`. It
                // is an older one, so it never counts as the current one.
                if submission.measured.is_some() {
                    submission.seen = None;
                }
            }
        }
        let notes = mem::take(&mut self.notes).into_iter();
        let notes = notes.map(|((agent, name), text)| {
            let agent = if agent == old { new.into() } else { agent };
            ((agent, name), text)
        });
        self.notes = notes.collect();
        for (_, question) in self.questions.values_mut() {
            if let Question::Asked { agent, .. } = question
                && agent == old
            {
                *agent = new.into();
            }
        }
        self.areas.take_over(old, new);
        self.ask_again();
        self.look_again(model, line);
    }

    /// What agents of earlier rounds left that belongs to this area now: submissions with a
    /// result, those that still waited for the orchestrator (Q467), and those that waited
    /// because of their costs and are proved now.
    fn ideas_for(&self, model: &TargetModel, agent: &str, area: &str) -> Vec<u64> {
        let ideas = self.submissions.iter().filter(|(_, left)| {
            let is_proved = matches!(left.state, Progress::Proved { .. });
            let has_result = is_proved && matches!(left.measured, Some(Measurement::Compared(_)));
            // Either nobody had its area when that ended, or its author never got a measurement,
            // also if it asked for one with `accept` (Q546).
            let has_waited = left.has_waited || left.is_wanted;
            let has_waited = is_proved && has_waited && left.measured.is_none();
            (has_result || has_waited || left.was_asking)
                && self.can_inherit(model, left, agent, area)
        });
        ideas.map(|(call, _)| *call).collect()
    }

    /// Whether an agent of a later round can get what is left of a submission. Not if another
    /// version of the idea is accepted, or if a program had a wrong result (Q467).
    fn can_inherit(&self, model: &TargetModel, left: &Submission, agent: &str, area: &str) -> bool {
        let mut accepted = self.submissions.values().filter(|idea| idea.is_accepted);
        if !left.is_over || left.had_wrong_result || accepted.any(|idea| idea.idea == left.idea) {
            return false;
        }
        let mut mine = left.clone();
        mine.hand_over(agent, area, 0);
        let decisions = mine.judged(|submission| self.areas.check(model, submission));
        let is_in = |decision: &Decision| decision.heard() == Some(Heard::InScope);
        decisions.iter().all(is_in)
    }

    /// Who gets a submission of an earlier round that has waited because of its costs and is
    /// proved now: the agent that works on its area. If there is none, a later one gets it from
    /// [`Self::ideas_for`]. Without areas, it is the first one by its name (Q551).
    fn heir_of(&self, model: &TargetModel, call: u64, to: &Progress) -> Option<Heir> {
        let left = &self.submissions[&call];
        if !matches!(to, Progress::Proved { .. }) || !left.goes_on_alone() {
            return None;
        }
        self.agents.iter().find_map(|(name, agent)| {
            let area = agent.area.as_deref().filter(|_| agent.gone.is_none())?;
            let is_heir = self.can_inherit(model, left, name, area);
            is_heir.then(|| Heir {
                agent: name.clone(),
                number: agent.submissions + 1,
            })
        })
    }

    fn inherit(&mut self, line: u64, call: u64, heir: &Heir) {
        let agent = self.agents.get_mut(&heir.agent);
        let agent = agent.expect("it worked when this line was written");
        agent.submissions = heir.number;
        let area = agent.area.clone().unwrap_or_default();
        if let Some(submission) = self.submissions.get_mut(&call) {
            submission.hand_over(&heir.agent, &area, heir.number);
        }
        self.tell(&heir.agent, line, Item::Handed(call));
    }

    fn moved(&mut self, model: &TargetModel, line: u64, call: u64, to: &Progress) {
        let Some(submission) = self.submissions.get_mut(&call) else {
            return;
        };
        // If it only stopped waiting for a moment, nobody heard of that.
        let starts_to_wait = matches!(to, Progress::Waiting { .. })
            && (!submission.is_waking || mem::take(&mut submission.is_unheard));
        let before = mem::replace(&mut submission.state, to.clone());
        submission.was_proved |= matches!(to, Progress::Proved { .. });
        match to {
            Progress::Waiting { .. } => {
                (submission.has_waited, submission.is_waking) = (true, true)
            }
            Progress::Refused { .. } | Progress::Proved { .. } => submission.is_unheard = false,
            _ => {}
        }
        // The orchestrator only hears of the proof.
        let is_awake = match to {
            Progress::Proved { .. } | Progress::Refused { .. } => {
                mem::take(&mut submission.is_waking) && matches!(to, Progress::Proved { .. })
            }
            _ => false,
        };
        let (submission, agent) = (&*submission, submission.agent.clone());
        let is_new_end = match to {
            // After its proof, the measurement comes first.
            Progress::Proved { .. } => {
                !matches!(before, Progress::Proved { .. })
                    && submission.end(self.measures).is_some()
            }
            Progress::Refused { areas, .. } => {
                if let Some(decisions) = areas {
                    let recorded = submission
                        .judged(|submission| self.areas.record(model, submission, decisions));
                    recorded.expect("nothing changed since the check");
                }
                !matches!(before, Progress::Refused { .. })
            }
            Progress::Asking { parts } => {
                // If an answer about the rules was only written again, they are open already.
                if !matches!(before, Progress::Asking { .. }) {
                    for (edit, part) in parts.clone() {
                        let submission = call;
                        self.open_question(
                            line,
                            Question::Rule {
                                submission,
                                edit,
                                part,
                            },
                        );
                    }
                }
                false
            }
            Progress::Checking
            | Progress::Waiting { .. }
            | Progress::Checked { .. }
            | Progress::Proving => false,
        };
        // The answer to the call says it, if the agent still waits for that.
        if is_new_end && !self.calls.contains_key(&call) {
            self.tell(&agent, line, Item::Ended(call));
        }
        if starts_to_wait && !self.calls.contains_key(&call) {
            self.tell(&agent, line, Item::Waits(call));
        }
        if is_awake {
            self.tell_orchestrator(line, Item::Worthwhile(call));
        }
    }

    fn decided(&mut self, model: &TargetModel, line: u64, question: u64, is_allowed: bool) {
        let mut rules = BTreeMap::<_, Vec<_>>::new();
        for (_, question) in self.together_with(model, question) {
            if let Question::Rule {
                submission,
                edit,
                part,
            } = question
                && let Some(rule) = self.submissions[submission].rule(*edit, *part)
            {
                rules
                    .entry(*submission)
                    .or_default()
                    .push(rule.name.clone());
            }
        }
        let Some((_, question)) = self.questions.remove(&question) else {
            return;
        };
        let (agent, item) = match question {
            Question::Rule {
                submission: call,
                edit,
                part,
            } => {
                let submission = &self.submissions[&call];
                submission.judged(|submission| {
                    let edit = submission.edits[edit];
                    // Also in a log from before Q531: the submission has the area of this line.
                    let idea = (submission.area, submission.idea, submission.note);
                    self.areas.decide(model, idea, (edit, part), is_allowed);
                });
                for (submission, rules) in rules {
                    let agent = self.submissions[&submission].agent.clone();
                    let item = Item::Decided {
                        submission,
                        rules,
                        is_allowed,
                    };
                    self.tell(&agent, line, item);
                }
                (self.submissions[&call].agent.clone(), None)
            }
            Question::Asked {
                agent,
                about: Asked::RefusedIdea { submission },
                ..
            } => {
                let item = Item::Appeal {
                    submission,
                    is_allowed,
                };
                (agent, Some(item))
            }
            // For a yes, the changed area is the answer.
            Question::Asked {
                agent,
                about: Asked::AreaTooLarge,
                ..
            } => (agent, (!is_allowed).then_some(Item::AreaStays)),
        };
        if let Some(item) = item {
            self.tell(&agent, line, item);
        }
        self.look_again(model, line);
    }
}

impl Telling {
    fn is_about(&self, at: u64, item: &Item) -> bool {
        let is_before = self.end.is_some_and(|line| at < line);
        is_before
            && matches!(item, Item::Ended(call) | Item::Waits(call) if *call == self.submission)
    }
}

impl SubmitChangeArguments {
    fn proofs(&self) -> &str {
        self.proofs.as_deref().unwrap_or_default()
    }

    /// The steps for these rules, which are its own. Without the limits, which may have changed
    /// since the submission got its number.
    fn blocks(
        &self,
        model: &TargetModel,
        rules: &[(String, Rule)],
    ) -> Result<Vec<steps::Proof>, String> {
        blocks(model, self.proofs(), rules)?.collect()
    }
}

impl Submission {
    fn new_names(&self) -> Vec<String> {
        self.new.iter().map(|(_, rule)| rule.name.clone()).collect()
    }

    /// Whether this agent may see its steps, what the answers say about them, and its facts:
    /// only the author, and whoever has the submission from it ("Facts and the proof helper" in
    /// docs/decisions.md). Only this decides it.
    fn shows_steps_to(&self, reader: &str) -> bool {
        self.agent == reader
    }

    /// Remembers which facts these proofs have shown. What is proved again after a restart may
    /// have no answer in time, but its facts stay proved.
    fn add_facts(&mut self, model: &TargetModel, proofs: &[log::Proof]) {
        for fact in proved_facts(model, &self.blocks, proofs) {
            if !self.facts.contains(&fact) {
                self.facts.push(fact);
            }
        }
    }

    /// Whether the tool still works on it although its round is over: it waits because of its
    /// costs, or has just stopped waiting and is not proved yet.
    fn goes_on_alone(&self) -> bool {
        let is_worked_on = matches!(
            self.state,
            Progress::Waiting { .. }
                | Progress::Checking
                | Progress::Checked { .. }
                | Progress::Proving
        );
        self.is_over && self.is_waking && is_worked_on
    }

    /// It goes on with an agent of a later round, which has not seen its result yet.
    fn hand_over(&mut self, agent: &str, area: &str, number: u64) {
        let before = mem::replace(&mut self.agent, agent.into());
        self.first_agent.get_or_insert(before);
        self.area = area.into();
        self.number = number;
        self.seen = None;
        self.must_see = true;
        self.checked_for = None;
        self.is_over = false;
        self.was_asking = false;
        if matches!(self.state, Progress::Refused { .. }) {
            self.state = Progress::Checking;
        }
    }

    /// The last state, if nothing more happens to it.
    fn end(&self, measures: bool) -> Option<SubmissionState> {
        match (&self.state, &self.measured) {
            _ if self.is_accepted => Some(SubmissionState::Accepted),
            (Progress::Refused { .. }, _) => Some(SubmissionState::Refused),
            (Progress::Proved { .. }, _) if !measures => Some(SubmissionState::Proved),
            (Progress::Proved { .. }, None) if self.has_waited => Some(SubmissionState::Proved),
            (Progress::Proved { .. }, Some(measured)) => Some(match measured {
                Measurement::Compared(_) => SubmissionState::Measured,
                Measurement::NotBuilt | Measurement::ToolFailed { .. } => {
                    SubmissionState::NotMeasured
                }
            }),
            _ => None,
        }
    }

    /// Why it cannot replace or remove one of its rules any more.
    fn outdated(&self, model: &TargetModel, rules: &Rules) -> Option<(Reason, String)> {
        self.replaced.iter().find_map(|old| {
            let name = &old.name;
            match rules.views().find(|view| view.rule.name == *name) {
                None => Some((Reason::NoSuchRule, fill("no rule", &[("name", name)]))),
                Some(View { number, rule, .. }) if number != old.number => {
                    let text = without_comments(model, rule);
                    let values: [(&str, &dyn std::fmt::Display); 3] =
                        [("name", name), ("number", &number), ("text", &text)];
                    Some((Reason::Outdated, fill("outdated", &values)))
                }
                Some(_) => None,
            }
        })
    }

    /// The names of the accepted rules that go away.
    fn removed(&self) -> Vec<String> {
        let removed = self.replaced.iter().map(|old| old.name.clone());
        removed.collect()
    }

    /// What is no reason against it. A refused one has none.
    fn warnings(&self, accepted: &[Marked]) -> Vec<Warning> {
        if matches!(self.state, Progress::Refused { .. }) {
            return vec![];
        }
        let mut warnings = self.never_used(accepted);
        warnings.extend(self.undecided.iter().cloned());
        warnings
    }

    /// The new rules whose pattern no program has with the accepted rules and these. A rule that
    /// waits because of its costs is not among them, because its reason says it.
    fn never_used(&self, accepted: &[Marked]) -> Vec<Warning> {
        let waits = |name: &String| match &self.state {
            Progress::Waiting { costs, .. } => costs.iter().any(|one| one.rule == *name),
            _ => false,
        };
        let is_new = |name: &String| self.new.iter().any(|(_, rule)| rule.name == *name);
        if self.new.is_empty() {
            return vec![];
        }
        let removed = self.removed();
        let others = accepted.iter().map(Marked::rule);
        let others = others.filter(|rule| !removed.contains(&rule.name) && !is_new(&rule.name));
        let mut warnings = never_made(others.chain(self.new.iter().map(|(_, rule)| rule)));
        warnings.retain(|warning| is_new(&warning.rule) && !waits(&warning.rule));
        warnings
    }

    /// As the areas see it. The new rules come first, then the old ones that are only removed.
    fn judged<T>(&self, judge: impl FnOnce(&areas::Submission) -> T) -> T {
        let new = self.new.iter().map(|(_, new)| {
            let old = self.old.iter().find(|old| old.name == new.name);
            old.map_or(Edit::Add(new), |old| Edit::Replace { old, new })
        });
        let is_removed = |old: &&Rule| self.new.iter().all(|(_, new)| new.name != old.name);
        let removed = self.old.iter().filter(is_removed).map(Edit::Remove);
        let edits: Vec<_> = new.chain(removed).collect();
        judge(&areas::Submission {
            agent: &self.agent,
            area: &self.area,
            idea: &self.idea,
            note: &self.note.text,
            edits: &edits,
        })
    }

    /// What the areas say if these rules are needed. If nobody has compared them yet, each
    /// `combine` rule could need every other new rule.
    fn decided(
        &self,
        model: &TargetModel,
        areas: &Areas,
        needed: Option<&[Needed]>,
    ) -> Vec<Decision> {
        // Its area has ended. The lists decide who gets it, see `Work::heir_of`.
        if self.is_over {
            return vec![];
        }
        let needs = |by: &Rule, rule: &Rule| match needed {
            Some(needed) => {
                let mut needed = needed.iter();
                needed.any(|need| (&need.rule, &need.by) == (&rule.name, &by.name))
            }
            None => is_combine(by),
        };
        let is_worthwhile = |by: &Rule, with: &[&Rule]| {
            let is_missing = |rule: &&Rule| with.iter().all(|other| other.name != rule.name);
            let mut missing = self.new.iter().map(|(_, rule)| rule).filter(is_missing);
            Ok::<_, std::convert::Infallible>(!missing.any(|rule| needs(by, rule)))
        };
        self.judged(|submission| {
            let checked = areas.check(model, submission);
            let Ok(decisions) = areas.complete(submission, checked, is_worthwhile);
            decisions
        })
    }

    fn rule(&self, edit: usize, part: Part) -> Option<Rule> {
        self.judged(|submission| submission.edits.get(edit)?.rule(part).cloned())
    }

    /// The rules that these decisions refuse. An old rule and its new version have the same
    /// name here.
    fn outside(&self, decisions: &[Decision]) -> Vec<String> {
        self.named(decisions, |decision| {
            decision.heard() == Some(Heard::Outside)
        })
    }

    /// The rules with such a decision.
    fn named(&self, decisions: &[Decision], is_wanted: fn(&Decision) -> bool) -> Vec<String> {
        self.judged(|submission| {
            let edits = submission.edits.iter().zip(decisions);
            let wanted = edits.filter(|(_, decision)| is_wanted(decision));
            let wanted = wanted.filter_map(|(edit, _)| {
                let rule = edit.rule(Part::New).or(edit.rule(Part::Old))?;
                Some(rule.name.clone())
            });
            wanted.collect()
        })
    }
}

impl From<Owner> for PatternIsIn {
    fn from(owner: Owner) -> Self {
        match owner {
            Owner::Yours => Self::YourArea,
            Owner::Another => Self::AnotherArea,
            Owner::Nobody => Self::NoArea,
        }
    }
}

/// An accepted rule as everybody except its author sees it. A comment would be a way to tell
/// all agents something (Q433).
fn without_comments(model: &TargetModel, rule: &Rule) -> String {
    rule.text(model).trim_end().into()
}

fn quoted(names: &[String]) -> String {
    let names: Vec<_> = names.iter().map(|name| format!("`{name}`")).collect();
    names.join(", ")
}

fn refusal(reasons: impl IntoIterator<Item = (Reason, String)>) -> Progress {
    let (refused, why) = reasons.into_iter().unzip();
    Progress::Refused {
        refused,
        why,
        rules: Value::Array(vec![]),
        areas: None,
    }
}

/// The names in `missing` belong to [`No::Missing`], and `objections` to [`No::NotNoticed`].
fn not_accepted(
    why: No,
    missing: &[String],
    compared: &ComparedRules,
    objections: &[String],
) -> (Reason, String) {
    let (reason, what) = match why {
        No::StepLimit => {
            let places = compiler::shown(&measuring::at_the_limit(compared));
            let why = fill("accept step limit", &[("places", &places)]);
            return (Reason::StepLimit, why);
        }
        No::Failed => (Reason::ProgramFailed, "accept failed program"),
        No::Missing => {
            let missing = missing.join("; ");
            let why = fill("accept missing", &[("entries", &missing)]);
            return (Reason::Uncovers, why);
        }
        No::LostFunction => {
            let lost = compared.broken_functions.iter();
            let lost = lost.map(|BrokenFunction { name, why }| {
                let why = compiler::unsupported(why);
                format!("{name}: {}", why.as_deref().unwrap_or(text("other error")))
            });
            let lost = compiler::shown(&lost.collect::<Vec<_>>());
            let why = fill("accept lost function", &[("functions", &lost)]);
            return (Reason::LostFunction, why);
        }
        No::NoMean => (Reason::NoMean, "accept no mean"),
        No::Slower => (Reason::Slower, "accept slower"),
        No::Larger => (Reason::Larger, "accept larger"),
        No::WorseThanSeen => (Reason::WorseThanSeen, "accept worse"),
        No::NotNoticed => {
            let reasons = objections.join(". ");
            let why = fill("accept not noticed", &[("reasons", &reasons)]);
            return (Reason::NotNoticed, why);
        }
        No::NotBetter => (Reason::NotBetter, "accept not better"),
    };
    (reason, text(what).into())
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        sync::atomic::{AtomicUsize, Ordering},
        thread,
    };

    use ::rules::test::About;

    use super::*;
    use crate::{
        common::{LIMIT, folder, model, model_within, versions},
        hand_written::rule_file,
        log::{
            ChangedFiles, ComparedGroup, ComparedProgram, ComparedRules, MeasuringTimes,
            ProgramResult, RunnerEvent, StartRule,
        },
        proved::{contradiction, tests::arm},
    };

    /// For an area that has `add`, without a selection run: most of these tests need no rules.
    pub(super) fn start(name: &str) -> (Optimization<'static>, PathBuf) {
        let folder = folder(name);
        (start_in(&folder, name, vec![]), folder)
    }

    /// The first line of an optimization of the run `run`.
    fn first_line(model: &TargetModel, rules: Vec<StartRule>) -> Optimizes {
        Optimizes {
            from: None,
            isa: model.machine.name.clone(),
            run: "run".into(),
            proof_seconds: 0.0,
            question_seconds: 0.0,
            prover: ::search::Versions::current(),
            versions: BTreeMap::new(),
            has_areas: true,
            rules,
            steps: BTreeMap::new(),
            programs: None,
            left_out: vec![],
            numbers: vec![],
            not_checked: vec![],
            searched_again: None,
            tries_start_rules: false,
            shows_shares: false,
            questions: Questions::default(),
        }
    }

    fn start_in(folder: &Path, name: &str, rules: Vec<StartRule>) -> Optimization<'static> {
        start_on(model("toymin"), folder, name, rules, Settings::new(LIMIT))
    }

    fn start_on(
        model: &'static TargetModel<'static>,
        folder: &Path,
        name: &str,
        rules: Vec<StartRule>,
        settings: Settings,
    ) -> Optimization<'static> {
        let options = Options {
            versions: BTreeMap::new(),
            has_areas: true,
            unfinished: 2,
            search_again: None,
            open_questions: 5,
            note_characters: 100,
            question_characters: 100,
            keeps_start_rules: true,
            shows_shares: false,
            measuring: None,
        };
        let first = Event::Optimizes(Box::new(first_line(model, rules)));
        let line = Line {
            number: 0,
            milliseconds: 0,
            event: first.clone(),
        };
        let rules = Rules::restore(
            &KnownCases::new(model),
            &[line],
            &mut Answers::default(),
            &settings,
        );
        let (rules, _) = rules.unwrap_or_else(|why| panic!("{why:?}"));
        let begin = |_: &_| Ok((first, rules));
        let run = Optimization::open_with(model, folder.into(), name, settings, begin);
        let mut run = run.unwrap();
        run.harness.options = Some(options);
        run.change_areas(vec![area(&["(add _ _)"])]).unwrap();
        run.begin("o", None).unwrap();
        run.begin("a", Some("own")).unwrap();
        let note = json!({ "name": "idea", "text": "text" });
        run.call_json("a", "write_notes", &note).unwrap();
        run
    }

    fn area(entries: &[&str]) -> Area {
        Area {
            name: "own".into(),
            description: String::new(),
            entries: entries.iter().map(ToString::to_string).collect(),
        }
    }

    const ADD: &str = "select add\n  (add $a $b)\n  ADD rd=$dst ra=$a rb=$b";
    const SUB: &str = "select sub\n  (sub $a $b)\n  SUB rd=$dst ra=$a rb=$b";

    fn submit(run: &Optimization) -> SubmissionState {
        let arguments = json!({ "rules": ADD, "note": "idea" });
        run.call_json("a", "submit_change", &arguments).unwrap();
        state(run)
    }

    fn state(run: &Optimization) -> SubmissionState {
        let state = run.state().unwrap();
        let (call, _) = state.own.submissions.last_key_value().unwrap();
        state.own.shown(*call)
    }

    fn state_of(run: &Optimization, number: u64) -> SubmissionState {
        let own = &run.state().unwrap().own;
        own.shown(own.submission("a", number).unwrap())
    }

    fn at<'m>(run: &Optimization<'m>, step: Step, act: impl FnOnce(&Optimization<'m>) + Send + 'm) {
        *run.hook.lock().unwrap() = Some((step, Box::new(act)));
    }

    const SAME: &str = "select same\n  (eq $a $b)\n  CMP_R rn=$a rm=$b\n  \
                        MOV_I rd=$zero imm=0\n  MOV_I_COND rd=$zero -> $dst imm=1 cond=eq";

    /// The work list and the proof must have the same answer, also if there was none in time.
    /// Only after a restart nobody knows it any more.
    #[test]
    fn the_stack_pointer_is_asked_about_once() {
        let model = arm();
        for (name, is_late, is_restarted, count) in [
            ("optimization-asked-once", false, false, 1),
            ("optimization-asked-late", true, false, 1),
            ("optimization-asked-again", false, true, 2),
        ] {
            let folder = folder(name);
            let run = start_on(model, &folder, name, vec![], Settings::new(LIMIT));
            run.change_areas(vec![area(&["(eq _ _)"])]).unwrap();
            // The call also does the checks.
            let arguments = json!({ "rules": SAME, "note": "idea" });
            run.call_json("a", "submit_change", &arguments).unwrap();
            let (call, rule) = {
                let marked = &mut run.locked().unwrap().own.marked;
                let (call, rules) = marked.iter_mut().next().unwrap();
                let [rule] = &mut rules[..] else {
                    panic!("there is one rule");
                };
                if is_late {
                    *rule = Marked::new(run.model, rule.text(), Duration::ZERO).unwrap();
                }
                assert_eq!(rule.is_late(), is_late);
                let found = (*call, rule.rule().clone());
                if is_restarted {
                    marked.clear();
                }
                found
            };
            while run.work().unwrap() {}
            let own = &run.locked().unwrap().own;
            assert_eq!(own.shown(call), SubmissionState::Proved, "{name}");
            let proved = own.proofs[&call].rules[0].marked();
            assert_eq!(proved.rule(), &rule, "{name}");
            assert_eq!(own.marked[&call][0].rule(), &rule, "{name}");
            let lines = lines_in(&folder).unwrap();
            let questions = lines.iter().filter_map(|line| line.event.questions());
            let asked: usize = questions.map(|all| all.stack_pointer.len()).sum();
            assert_eq!(asked, count, "{name}");
        }
    }

    /// A log with these events, in the folder of this run or optimization.
    fn write_log(folder: &Path, events: Vec<Event>) {
        fs::create_dir_all(folder).unwrap();
        let lines = events.into_iter().enumerate().map(|(number, event)| {
            let line = Line {
                number: number as u64,
                milliseconds: 0,
                event,
            };
            serde_json::to_string(&line).unwrap() + "\n"
        });
        fs::write(folder.join(log::FILE), lines.collect::<String>()).unwrap();
    }

    /// The change that the call in this line asked for.
    fn change(call: u64, added: &[&str]) -> Event {
        let change = json!({ "call": call, "removed": [], "added": added });
        Event::Changed(serde_json::from_value(change).unwrap())
    }

    #[test]
    fn the_first_rule_that_is_from_nowhere_is_refused() {
        let model = model("toymin");
        let runs = folder("optimization-origins");
        let both = [ADD, SUB].join("\n\n");
        let called = |tool: &str, arguments: Value| -> Event {
            let call = json!({ "tool": tool, "arguments": arguments });
            let call = json!({ "called": { "agent": "a", "call": call } });
            serde_json::from_value(call).unwrap()
        };
        let submitted = || called("submit_rule", json!({ "rules": "", "replaces": [] }));
        let accepted = || called("accept", json!({ "submission": 1 }));
        let first = |from: Option<&str>, rules: &[StartRule]| Optimizes {
            from: from.map(Into::into),
            ..first_line(model, rules.to_vec())
        };
        let started = |first| Event::Optimizes(Box::new(first));
        // Nobody can read the last change, and nobody needs it.
        write_log(
            &runs.join("run"),
            vec![
                Event::Ending,
                submitted(),
                accepted(),
                Event::Ending,
                Event::Ending,
                Event::Ending,
                Event::Ending,
                submitted(),
                change(1, &[&both]),
                change(7, &[LONG]),
                change(8, &["?"]),
                // Nothing says who made these.
                change(2, &[SUB]),
                change(3, &[LONG]),
            ],
        );
        let of_first = |start| {
            vec![
                started(start),
                submitted(),
                Event::Ending,
                Event::Ending,
                accepted(),
                change(4, &[ADD]),
                change(1, &[LONG]),
            ]
        };
        let folder = |name: &str| runs.join("run").join(name);
        write_log(&folder("first"), of_first(first(Some("damaged"), &[])));
        write_log(&folder("stranger"), of_first(first(None, &[])));
        fs::create_dir_all(folder("damaged")).unwrap();
        fs::write(folder("damaged").join(log::FILE), "damaged\n").unwrap();
        let rule = |text: &str, line, optimization: Option<&str>| StartRule {
            text: text.into(),
            line,
            optimization: optimization.map(Into::into),
        };
        let right = [
            rule(SUB, 1, None),
            rule(ADD, 4, Some("first")),
            rule(LONG, 7, None),
            rule(ADD, 1, None),
        ];
        let of = |first: &Optimizes| {
            let read = read_logs(&runs, "run", &[]);
            start_origins(model, "new", (0, first), &read)
        };
        let check = |others: &[StartRule]| {
            let rules = [&right[..], others].concat();
            of(&first(Some("first"), &rules))
        };
        let llm = |name: &str| Origin::Llm(name.into());
        let origins = ["run", "run/first", "run", "run"].map(llm);
        assert_eq!(check(&[]), Ok(origins.to_vec()));
        let damaged = rule(ADD, 4, Some("damaged"));
        for (wrong, place) in [
            // The rule is in another line, in another log, or nowhere.
            (rule(ADD, 7, None), "line 8 of the run run,"),
            (rule(ADD, 4, None), "line 5 of the run run,"),
            (
                rule(SUB, 4, Some("first")),
                "line 5 of the optimization first,",
            ),
            (rule("?", 8, None), "line 9 of the run run,"),
            // No search of this start has found it.
            (rule(ADD, 0, Some("new")), "line 1 of the optimization new,"),
        ] {
            let error = check(&[wrong.clone(), damaged.clone()]).unwrap_err();
            let start = format!("this rule is not in {place} where it should be from");
            assert!(error.starts_with(&start), "{error}");
            assert!(error.ends_with(&wrong.text), "{error}");
            let error = check(&[damaged.clone(), wrong]).unwrap_err();
            assert!(error.contains("damaged"), "{error}");
            assert!(error.contains(": line 1: "), "{error}");
        }
        for (wrong, expected) in [
            // It is in the change, but that names a line which adds no rules in this log.
            (
                rule(SUB, 2, None),
                "the run run: line 3 of the log neither submits",
            ),
            (
                rule(LONG, 3, None),
                "the run run: line 4 of the log neither submits",
            ),
            (
                rule(LONG, 1, Some("first")),
                "the optimization first: line 2 of the log accepts no",
            ),
        ] {
            let error = check(&[wrong]).unwrap_err();
            assert!(error.starts_with(expected), "{error}");
        }
        // Q452: only those count that this one started from, directly or not.
        let stranger = first(None, &[rule(ADD, 4, Some("stranger"))]);
        let error = of(&stranger).unwrap_err();
        assert!(
            error.contains("no start from the optimization stranger"),
            "{error}"
        );
        let itself = first(Some("new"), &[rule(ADD, 4, Some("first"))]);
        write_log(&folder("new"), vec![started(itself.clone())]);
        assert!(of(&itself).unwrap_err().contains("starts from itself"));
        let mut other = first(None, &[]);
        other.run = "other".into();
        write_log(&folder("other"), of_first(other));
        let other = first(Some("other"), &[rule(ADD, 4, Some("other"))]);
        let error = of(&other).unwrap_err();
        assert!(error.contains("other is no optimization of run"), "{error}");
    }

    /// The answers that [`Place::tell`] has read are those of the log, and do not count once the
    /// log is another one.
    #[test]
    fn the_answers_of_the_run_are_those_of_its_log_now() {
        let model = model("toymin");
        let runs = folder("optimization-answers-of-run");
        let place = Place {
            runs: runs.clone(),
            finished: runs.join("rules"),
            run: "run".into(),
            name: "new".into(),
        };
        let asked = |answer: &str| {
            // So that each answer makes a line of the same length.
            let milliseconds = if answer == "wrong" { 10 } else { 1 };
            let proof = json!({
                "rule": "add", "text": ADD, "answer": answer, "milliseconds": milliseconds,
                "tested": "",
            });
            Event::ProvedAgain(serde_json::from_value(json!({ "proofs": [proof] })).unwrap())
        };
        let of_run = |answer: &str| vec![change(0, &[ADD]), asked(answer)];
        write_log(&runs.join("run"), of_run("proved"));
        write_log(&runs.join("run/other"), vec![asked("proved")]);
        let new = |answer: &str| {
            let folder = runs.join("compared");
            write_log(&folder, vec![asked(answer)]);
            Answers::read(model, &lines_in(&folder).unwrap())
        };
        let names = ["other".to_owned()];
        for is_changed in [false, true] {
            let told = place.tell(model, &names, &[]);
            assert!(told.problems.is_empty(), "{:?}", told.problems);
            assert!(told.answers.is_some());
            if is_changed {
                let log = runs.join("run").join(log::FILE);
                let old = fs::read(&log).unwrap();
                write_log(&runs.join("run"), of_run("wrong"));
                // Only its bytes say that it is another one.
                assert_eq!(fs::read(&log).unwrap().len(), old.len());
            }
            let fresh = place.answers_of_run(model, None).unwrap();
            let known = place.answers_of_run(model, told.answers).unwrap();
            for (answer, count) in [
                ("proved", usize::from(is_changed)),
                ("wrong", usize::from(!is_changed)),
            ] {
                let all = [&known, &fresh].map(|all| all.contradictions(model, &new(answer)));
                assert_eq!(all[0].len(), count);
                assert_eq!(format!("{:?}", all[0]), format!("{:?}", all[1]));
            }
        }
        // Now the other log contradicts the one of the run, which hears of it.
        let told = place.tell(model, &names, &[]);
        assert_eq!((told.found.len(), told.of_run.len()), (1, 1));
        assert!(lines_in(&runs.join("run")).unwrap().len() == 3);
        // Nothing is known about a log that nobody can read.
        fs::write(runs.join("run").join(log::FILE), "damaged\n").unwrap();
        let told = place.tell(model, &names, &[]);
        assert!(told.is_unsure && told.answers.is_none());
        assert!(place.answers_of_run(model, None).is_err());
    }

    /// The search of its start found a rule, and an agent submits it under another name. Its own
    /// log is open, and has the contradiction already.
    #[test]
    fn nobody_tells_an_optimization_what_it_has_found() {
        let model = model("toymin");
        let runs = folder("optimization-tells-itself");
        write_log(&runs.join("run"), vec![change(0, &[SUB])]);
        let rule = StartRule {
            text: ADD.into(),
            line: 0,
            optimization: Some("new".into()),
        };
        let _open = start_in(&runs.join("run/new"), "new", vec![rule]);
        let place = Place {
            runs: runs.clone(),
            finished: runs.join("rules"),
            run: "run".into(),
            name: "new".into(),
        };
        let again = ADD.replace("select add", "select again");
        let why = contradiction(About::Rule, "again", &again, "both");
        let told = place.tell(model, &["new".into()], &[why]);
        assert!(told.problems.is_empty(), "{:?}", told.problems);
        assert_eq!((told.found.len(), told.of_run.len()), (1, 0));
    }

    /// Q604: an optimization ends with the rule [`OWN`] while another one does this, at `step`.
    /// Returns what the end says, whether the log has its last line, and the files.
    fn end_while(
        name: &str,
        step: Step,
        act: impl FnOnce(&Path) + Send + 'static,
    ) -> (Result<Vec<String>, String>, bool, String) {
        let model = model("toymin");
        let (mut run, of_run) = start_of(name, OWN, None);
        run.name = full_name("run", "opt");
        let origin = (OWN.into(), Origin::Llm(run.name.clone()));
        run.harness.origins = [origin].into();
        write_log(&of_run.join("other"), vec![Event::Ending]);
        let finished = of_run.with_file_name("rules");
        let other = of_run.join("other");
        at(&run, step, move |_| act(&other));
        let ended = run.finish(&finished, &versions(model));
        let has_ended = lines_in(&of_run.join("opt")).unwrap();
        let is_last = |line: &Line| matches!(line.event, Event::Finished);
        let proofs = proofs_in(&files_of(&finished, "toymin", &run.name), "toymin");
        let proofs = fs::read_to_string(proofs).unwrap();
        // Nobody waits for anybody, and trying again ends in the same way. The files are still
        // there, and can have no mark.
        let again = run.finish(&finished, &versions(model));
        assert_eq!(again.is_ok(), ended.is_ok());
        if let Err(error) = again {
            let expected = "the final rules of run/opt are not written, and nobody may use the \
                            files that are there, because ";
            assert!(error.starts_with(expected), "{error}");
        }
        (ended, has_ended.iter().any(is_last), proofs)
    }

    /// Adds a contradiction to the log in this folder, as whoever finds one does first.
    fn find(folder: &Path, rule: &str) {
        let why = contradiction(About::Rule, "own", rule, "both");
        let mut log = Log::open(folder).unwrap().0;
        log.append(Event::Contradicted(vec![why])).unwrap();
    }

    /// The other one has written its log, and is killed before it marks the files, or finds none.
    #[test]
    fn a_contradiction_while_the_files_are_written_marks_them() {
        let renamed = OWN
            .replace("select own", "select x")
            .replace("$a", "$other");
        for (name, step) in [("before", Step::MayWrite), ("after", Step::Written)] {
            let name = format!("optimization-ends-{name}");
            let rule = renamed.clone();
            let (ended, has_ended, proofs) =
                end_while(&name, step, move |other| find(other, &rule));
            let error = ended.unwrap_err();
            for part in [
                "the final rules of run/opt are written, but nobody may use them",
                "SERIOUS MISTAKE",
                "the optimization other",
            ] {
                assert!(error.contains(part), "{error}");
            }
            assert!(!has_ended);
            assert!(proofs.contains(" wrong contradicted "), "{error}\n{proofs}");
        }
        // It marks the files itself, and both do it.
        let (ended, _, proofs) = end_while("optimization-ends-both", Step::Written, |other| {
            find(other, OWN);
            let of_run = other.parent().unwrap();
            let why = contradictions_in(&lines_in(other).unwrap());
            let runs = of_run.parent().unwrap();
            let marked =
                mark_optimizations(model("toymin"), (runs, "run"), &runs.join("rules"), &why);
            assert_eq!(marked, [""; 0]);
        });
        assert!(ended.is_err());
        assert_eq!(
            proofs.matches(" wrong contradicted ").count(),
            1,
            "{proofs}"
        );
    }

    #[test]
    fn a_log_that_is_damaged_while_the_files_are_written_is_named() {
        let (ended, has_ended, _) =
            end_while("optimization-ends-damaged", Step::Written, |other| {
                fs::write(other.join(log::FILE), "damaged\n").unwrap();
            });
        let error = ended.unwrap_err();
        for part in [
            "nobody may use them",
            "nobody knows whether",
            "run/other/log.jsonl: line 1: ",
            "repair or move this log",
        ] {
            assert!(error.contains(part), "{error}");
        }
        assert!(!has_ended);
    }

    /// Nobody would write this rule, which only looks like the own one.
    #[test]
    fn a_contradiction_about_another_rule_lets_the_files_stay() {
        let (ended, has_ended, proofs) =
            end_while("optimization-ends-other", Step::Written, |other| {
                find(other, &OWN.replace("(add $a $a)", "(add $a $b)"));
            });
        assert!(ended.is_ok() && has_ended, "{ended:?}");
        assert!(!proofs.contains("contradicted"), "{proofs}");
    }

    #[test]
    fn changed_areas_count_during_the_checks_and_the_proofs() {
        let (run, _) = start("optimization-changed-areas");
        // The rule fits no list any more, so the orchestrator is asked.
        at(&run, Step::Checked, |run| {
            run.change_areas(vec![area(&[])]).unwrap()
        });
        assert_eq!(submit(&run), SubmissionState::WaitsForOrchestrator);
        run.change_areas(vec![area(&["(add _ _)"])]).unwrap();
        assert!(run.questions().unwrap().is_empty());
        assert!(run.work().unwrap());
        assert_eq!(state(&run), SubmissionState::WaitsForProof);

        at(&run, Step::Proved, |run| {
            run.change_areas(vec![area(&[])]).unwrap()
        });
        assert!(run.work().unwrap());
        assert!(run.work().unwrap());
        assert_eq!(state(&run), SubmissionState::WaitsForOrchestrator);
        let [question] = &run.questions().unwrap()[..] else {
            panic!("one question");
        };
        run.decide(question.question, true, "").unwrap();
        while run.work().unwrap() {}
        assert_eq!(state(&run), SubmissionState::Proved);
    }

    /// Without any time, the answer about the stack pointer names the fact. So each time that
    /// the question is asked, before the proof and after a restart during it, it gets the steps,
    /// and only their author hears about them.
    #[test]
    fn the_questions_about_the_stack_pointer_use_the_steps() {
        let settings = Settings {
            stack_pointer_limit: Duration::ZERO,
            ..Settings::new(LIMIT)
        };
        let model = arm();
        for (name, is_restarted) in [
            ("optimization-sp-steps", false),
            ("optimization-sp-steps-again", true),
        ] {
            let folder = folder(name);
            let run = start_on(model, &folder, name, vec![], settings.clone());
            run.change_areas(vec![area(&["(eq _ _)"])]).unwrap();
            let proofs = "proof same\n  fact secret $x\n    (eq $x $x)\n  use secret $a\n";
            let arguments = json!({ "rules": SAME, "note": "idea", "proofs": proofs });
            run.call_json("a", "submit_change", &arguments).unwrap();
            // The call has done the checks.
            if is_restarted {
                run.locked().unwrap().own.marked.clear();
            }
            while run.work().unwrap() {}
            let shown = |agent: &str, tool: &str, arguments: Value| {
                json!(run.call_json(agent, tool, &arguments).unwrap())
            };
            let mine = shown("a", "work_list", json!({ "submission": 1 }));
            assert_eq!(mine["state"], "proved", "{mine}");
            let text = fs::read_to_string(folder.join("log.jsonl")).unwrap();
            let mut asked = 0;
            for line in text.lines() {
                let line: Line = serde_json::from_str(line).unwrap();
                if let Event::Optimization(Happened::Moved { questions, .. }) = line.event {
                    for question in questions.stack_pointer {
                        let open = question.solver.open.unwrap();
                        assert!(open.contains("the fact `secret`"), "{open}");
                        asked += 1;
                    }
                }
            }
            assert_eq!(asked, if is_restarted { 2 } else { 1 });
            let answer = mine["results"][0]["stack_pointer"].as_str().unwrap();
            assert!(answer.contains("secret"), "{mine}");
            let other = shown("o", "overview", json!({ "agent": "a", "submission": 1 }));
            assert_eq!(other["results"][0]["stack_pointer"], HIDDEN_STEPS);
            assert!(!other.to_string().contains("secret"), "{other}");
        }
    }

    /// The orchestrator can allow more submissions at once than one agent may have in the
    /// proof.
    #[test]
    fn an_agent_has_only_so_many_proofs_at_once() {
        let (mut run, _) = start("optimization-proofs-at-once");
        run.harness.options.as_mut().unwrap().unfinished = 1;
        for name in ["first", "second"] {
            let rule = format!("select {name}\n  (sub $a $b)\n  SUB rd=$dst ra=$a rb=$b");
            let arguments = json!({ "rules": rule, "note": "idea" });
            run.call_json("a", "submit_change", &arguments).unwrap();
        }
        // The answer holds for the whole idea.
        let question = run.questions().unwrap()[0].question;
        run.decide(question, true, "").unwrap();
        assert!(run.work().unwrap());
        let (send, found) = std::sync::mpsc::channel();
        // During the proof of the first one, the second one waits, also for its checks.
        at(&run, Step::Proved, move |run| {
            send.send(run.work()).unwrap();
        });
        assert!(run.work().unwrap());
        assert_eq!(found.recv().unwrap(), Ok(false));
        assert_eq!(state(&run), SubmissionState::BeingChecked);
        assert!(run.work().unwrap());
        assert_eq!(state(&run), SubmissionState::WaitsForProof);
        assert!(run.work().unwrap());
        assert_eq!(state(&run), SubmissionState::Proved);
    }

    /// Q426: a thread looks for work during the check of each submission, before it waits for
    /// the orchestrator. That gives none of them a place before a later one of another agent.
    #[test]
    fn released_submissions_have_no_old_place_in_the_queue() {
        let (run, _) = start("optimization-released");
        run.begin("b", Some("own")).unwrap();
        let note = json!({ "name": "idea", "text": "text" });
        run.call_json("b", "write_notes", &note).unwrap();
        for number in 1..=5 {
            let rule = format!("select r{number}\n  (sub $a $b)\n  SUB rd=$dst ra=$a rb=$b");
            at(&run, Step::Checked, |run| assert!(!run.work().unwrap()));
            let arguments = json!({ "rules": rule, "note": "idea" });
            run.call_json("a", "submit_change", &arguments).unwrap();
        }
        let rule = "select add\n  (add $a $b)\n  ADD rd=$dst ra=$a rb=$b";
        let arguments = json!({ "rules": rule, "note": "idea" });
        run.call_json("b", "submit_change", &arguments).unwrap();
        let question = run.questions().unwrap()[0].question;
        run.decide(question, true, "").unwrap();
        let is_proved = |agent: &str, number: u64| {
            let shown = json!({ "submission": number });
            let shown = run.call_json(agent, "work_list", &shown).unwrap();
            json!(shown)["state"] == "proved"
        };
        while !is_proved("b", 1) {
            assert!(run.work().unwrap());
        }
        let before = (1..=5).filter(|number| is_proved("a", *number)).count();
        assert!(before <= 2, "{before} were proved first");
    }

    #[test]
    fn a_proof_that_is_faster_than_the_answer_is_news() {
        let (run, _) = start("optimization-fast-proof");
        at(&run, Step::Described, |run| assert!(run.work().unwrap()));
        assert_eq!(submit(&run), SubmissionState::Proved);
        let news = run.news("a", Duration::ZERO).unwrap();
        assert_eq!(news, [News::Text("submission 1 is proved".into())]);
    }

    #[test]
    fn a_crash_refuses_the_submission() {
        let (run, folder) = start("optimization-crash");
        at(&run, Step::Checked, |_| panic!("a crash in the checks"));
        assert_eq!(submit(&run), SubmissionState::Refused);
        assert_eq!(submit(&run), SubmissionState::WaitsForProof);
        at(&run, Step::Proved, |_| panic!("a crash in the proofs"));
        assert!(run.work().unwrap());
        assert_eq!(state(&run), SubmissionState::Refused);
        assert!(!run.work().unwrap());
        let text = fs::read_to_string(folder.join("log.jsonl")).unwrap();
        assert_eq!(text.matches("[\"tool_failed\"]").count(), 2, "{text}");
    }

    #[test]
    fn a_round_that_ends_during_a_proof_stops_it() {
        let (run, folder) = start("optimization-round-ends");
        assert_eq!(submit(&run), SubmissionState::WaitsForProof);
        at(&run, Step::Proved, |run| run.end_round().unwrap());
        assert!(run.work().unwrap());
        assert_eq!(state(&run), SubmissionState::Refused);
        assert!(run.state().unwrap().own.proofs.is_empty());
        // Later answers are compared with this one.
        assert!(last_line(&folder).contains("\"answer\":\"proved\""));
    }

    #[test]
    fn a_round_that_ends_during_the_checks_leaves_their_answers() {
        let (run, folder) = start("optimization-round-ends-early");
        at(&run, Step::Checked, |run| run.end_round().unwrap());
        // The random inputs show that it is wrong.
        let rule = "select add\n  (add $a $b)\n  SUB rd=$dst ra=$a rb=$b";
        let arguments = json!({ "rules": rule, "note": "idea" });
        let error = run.call_json("a", "submit_change", &arguments);
        assert!(error.unwrap_err().contains("round has ended"));
        let text = fs::read_to_string(folder.join("log.jsonl")).unwrap();
        let moved = text.lines().rfind(|line| line.contains("\"moved\""));
        assert!(moved.unwrap().contains("\"proofs\":[{"), "{text}");
        // This is no mistake of the tool.
        assert!(
            last_line(&folder).contains("\"refused\":[\"ended\"]"),
            "{text}"
        );
        assert!(!text.contains("tool_failed"));
    }

    fn last_line(folder: &Path) -> String {
        let text = fs::read_to_string(folder.join("log.jsonl")).unwrap();
        text.lines().next_back().unwrap().into()
    }

    #[test]
    fn a_contradiction_stops_everybody() {
        let (run, folder) = start("optimization-contradiction");
        assert_eq!(submit(&run), SubmissionState::WaitsForProof);
        let about = rules::test::About::Rule;
        *run.contradicts.lock().unwrap() = Some((about, "add".into()));
        std::thread::scope(|scope| {
            let waiting = scope.spawn(|| run.news("a", Duration::from_secs(1000)));
            assert!(run.work().unwrap_err().contains("SERIOUS MISTAKE"));
            assert!(waiting.join().unwrap().is_err());
        });
        assert!(run.keep_working(|| false).is_err());
        // The proof that led to it is in the log.
        let last = last_line(&folder);
        assert!(
            last.contains("\"moved\"") && last.contains("\"proving\""),
            "{last}"
        );
        assert!(last.contains("\"proofs\":[{"), "{last}");
    }

    /// RUN has `add`. The optimization starts with this rule, from the optimization `origin` or
    /// from RUN. Also gives the folder of RUN.
    fn start_of(name: &str, text: &str, origin: Option<&str>) -> (Optimization<'static>, PathBuf) {
        let runs = folder(name);
        let of_run = runs.join("run");
        let changed = |text: &str| -> Event {
            let changed = json!({ "changed": { "call": 0, "removed": [], "added": [text] } });
            serde_json::from_value(changed).unwrap()
        };
        let mut log = Log::open(&of_run).unwrap().0;
        log.append(changed(ADD)).unwrap();
        if let Some(origin) = origin {
            let mut log = Log::open(&of_run.join(origin)).unwrap().0;
            log.append(changed(text)).unwrap();
        }
        let rule = StartRule {
            text: text.into(),
            line: 0,
            optimization: origin.map(Into::into),
        };
        let mut run = start_in(&of_run.join("opt"), "opt", vec![rule]);
        run.harness.place = Some(Place {
            finished: runs.join("rules"),
            runs,
            run: "run".into(),
            name: "opt".into(),
        });
        (run, of_run)
    }

    /// The rules with a contradiction in the log of this folder.
    fn contradicted(folder: &Path) -> Vec<String> {
        let all = contradictions_in(&lines_in(folder).unwrap()).into_iter();
        all.map(|why| why.rule).collect()
    }

    const OWN: &str = "select own\n  (add $a $a)\n  ADD rd=$dst ra=$a rb=$a";

    /// Q317: the run has the same rule, under another name.
    #[test]
    fn the_run_hears_of_a_contradiction() {
        let text = ADD.replace("select add", "select other");
        let (run, of_run) = start_of("optimization-contradiction-of-run", &text, None);
        submit(&run);
        let about = rules::test::About::Rule;
        *run.contradicts.lock().unwrap() = Some((about, "add".into()));
        let error = run.work().unwrap_err();
        // This run has no such file. Only whoever started the command hears of that, and what to
        // do next.
        assert!(error.contains("Do not try again"), "{error}");
        assert!(!error.contains("Also"), "{error}");
        assert_eq!(run.news("a", Duration::ZERO).unwrap_err(), error);
        let whole = run.contradiction().unwrap();
        let missing = "the file with the proofs of this run does not say this";
        assert!(whole.starts_with(&error), "{whole}");
        assert!(
            whole.contains(missing) && whole.contains("What to do next"),
            "{whole}"
        );
        let all = contradictions_in(&lines_in(&of_run).unwrap());
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].rule, ADD);
        assert!(all[0].reason.contains("optimization opt"), "{all:?}");
    }

    /// A part with better rules ends with the same proofs as every run, and they can find one too.
    /// Then the files of the optimizations say so at once.
    #[test]
    fn optimizations_hear_of_a_contradiction_at_the_end_of_a_later_part() {
        let model = model("toymin");
        let (run, of_run) = start_of("optimization-later-part", ADD, None);
        drop(run);
        let runs = of_run.parent().unwrap().to_owned();
        let place = Place {
            finished: runs.join("rules"),
            runs,
            run: "run".into(),
            name: "again".into(),
        };
        let proofs = proofs_in(&files_of(&place.finished, "toymin", "run/opt"), "toymin");
        let cases = KnownCases::new(model);
        let settings = Settings::new(LIMIT);
        let (log, lines) = Log::open(&of_run).unwrap();
        let mut answers = Answers::read(model, &lines);
        let (rules, _) = Rules::restore(&cases, &lines, &mut answers, &settings)
            .map_err(|_| "the rule is right")
            .unwrap();
        let file = ::proofs::ProofFile {
            versions: versions(model),
            entries: rules.entries(|_| Ok(Origin::Llm("run".into()))).unwrap(),
        };
        fs::create_dir_all(proofs.parent().unwrap()).unwrap();
        fs::write(proofs.with_extension("rules"), rules.text()).unwrap();
        fs::write(&proofs, file.to_string()).unwrap();
        // Without this line, the files would not count as those of the optimization.
        let writing = Event::Writing {
            files: Default::default(),
        };
        let mut of_optimization = Log::open(&of_run.join("opt")).unwrap().0;
        of_optimization.append(writing).unwrap();
        let rest = (log, rules, answers);
        let later = crate::Run::with_better_rules(cases, &place, settings, rest, lines).unwrap();
        // The last proofs end the run in the same way.
        later.stop(vec![contradiction(About::Rule, "add", ADD, "both")]);
        assert_eq!(contradicted(&of_run), [ADD]);
        let text = fs::read_to_string(&proofs).unwrap();
        assert!(text.contains(" wrong contradicted "), "{text}");
    }

    /// Two threads find one at the same time. Everybody hears the first one, and the second is
    /// not lost, whichever of the two is about a rule of RUN.
    #[test]
    fn two_contradictions_at_once_are_both_written() {
        for (name, both) in [("first", [ADD, OWN]), ("second", [OWN, ADD])] {
            let name = format!("optimization-two-contradictions-{name}");
            let (run, of_run) = start_of(&name, ADD, None);
            let stop = |text: &str, about| run.stop(vec![contradiction(about, "x", text, text)]);
            let first = stop(both[0], About::Rule);
            // The same one again changes nothing.
            for text in [both[1], both[1], both[0]] {
                assert_eq!(stop(text, About::Rule), first);
            }
            assert_eq!(run.rules().unwrap_err(), first);
            assert_eq!(contradicted(&of_run.join("opt")), both);
            assert_eq!(contradicted(&of_run), [ADD]);
            // Another question about the same rule.
            assert_eq!(stop(ADD, About::StackPointer), first);
            assert_eq!(contradicted(&of_run.join("opt")), [both[0], both[1], ADD]);
            assert_eq!(contradicted(&of_run), [ADD, ADD]);
        }
    }

    /// An earlier optimization has given RUN's rule another name.
    #[test]
    fn the_run_hears_of_a_rule_that_was_renamed_since() {
        let plus = ADD.replace("select add", "select plus");
        let (run, of_run) = start_of("optimization-renamed", &plus, Some("first"));
        run.stop(vec![contradiction(About::Rule, "plus", &plus, "both")]);
        assert_eq!(contradicted(&of_run.join("first")), [plus]);
        assert_eq!(contradicted(&of_run), [ADD]);
    }

    /// The disk is full, for example. Then nobody may continue without a look at it.
    #[test]
    fn the_run_hears_of_a_contradiction_if_the_own_log_fails() {
        for is_poisoned in [false, true] {
            let name = format!("optimization-own-log-fails-{is_poisoned}");
            let (run, of_run) = start_of(&name, ADD, None);
            run.state().unwrap().log = Log::broken(&of_run.join("elsewhere"));
            if is_poisoned {
                let crash = || {
                    let _state = run.state();
                    panic!("a crash");
                };
                assert!(catch_unwind(AssertUnwindSafe(crash)).is_err());
            }
            let error = run.stop(vec![contradiction(About::Rule, "add", ADD, "both")]);
            assert_eq!(contradicted(&of_run), [ADD], "{error}");
            let whole = run.contradiction().unwrap();
            assert_eq!(whole.contains("the log does not say this"), !is_poisoned);
            assert!(whole.contains("the file with the proofs"), "{whole}");
        }
    }

    /// Then no log has it, so only the error can say it. It names all of them.
    #[test]
    fn a_contradiction_about_an_own_rule_is_in_the_error_if_the_own_log_fails() {
        let (run, of_run) = start_of("optimization-own-rule-log-fails", ADD, None);
        assert_eq!(run.contradiction(), None);
        run.state().unwrap().log = Log::broken(&of_run.join("elsewhere"));
        let stop = |rule| run.stop(vec![contradiction(About::Rule, rule, OWN, rule)]);
        let first = stop("own");
        assert!(contradicted(&of_run).is_empty() && contradicted(&of_run.join("opt")).is_empty());
        let whole = run.contradiction().unwrap();
        assert!(whole.starts_with(&first), "{whole}");
        assert!(whole.contains("the log does not say this"), "{whole}");
        assert_eq!(
            run.stop(vec![contradiction(About::StackPointer, "other", ADD, "2")]),
            first
        );
        let whole = run.contradiction().unwrap();
        assert!(
            whole.contains("`own`") && whole.contains("`other`"),
            "{whole}"
        );
    }

    /// The proof of a submission that an earlier program had proved can fail.
    #[test]
    fn a_proof_that_fails_later_is_news_once() {
        let (run, _) = start("optimization-fails-later");
        submit(&run);
        assert!(run.work().unwrap());
        // As after a restart, when the agent has not heard anything yet.
        run.state().unwrap().own.proofs.clear();
        assert_eq!(state(&run), SubmissionState::BeingProved);
        at(&run, Step::Proved, |_| panic!("a crash in the proofs"));
        assert!(run.work().unwrap());
        let news = run.news("a", Duration::ZERO).unwrap();
        let [News::Text(news)] = &news[..] else {
            panic!("{news:?}");
        };
        assert!(news.starts_with("submission 1 is refused"), "{news}");
    }

    // The next tests have no rules at the start. So required entries are missing, and `accept`
    // refuses each submission that gets as far as the decision.

    /// Two submissions that wait for a measurement.
    fn start_proved(name: &str) -> (Optimization<'static>, PathBuf) {
        let (run, folder) = start(name);
        let entries = ["(add _ _)", "(sub _ _)"];
        run.change_areas(vec![area(&entries)]).unwrap();
        submit(&run);
        let rules = "select sub\n  (sub $a $b)\n  SUB rd=$dst ra=$a rb=$b";
        let arguments = json!({ "rules": rules, "note": "idea" });
        run.call_json("a", "submit_change", &arguments).unwrap();
        while run.work().unwrap() {}
        run.state().unwrap().own.measures = true;
        (run, folder)
    }

    /// Two submissions with an invented result.
    fn start_measured(name: &str) -> (Optimization<'static>, PathBuf) {
        let (run, folder) = start_proved(name);
        for number in [1, 2] {
            measured(&run, number, 0);
        }
        (run, folder)
    }

    /// With all rules of the ISA. A submission adds one for an entry that has none, and has an
    /// invented result.
    fn start_complete(name: &str) -> (Optimization<'static>, PathBuf) {
        let text = fs::read_to_string(rule_file("toymin")).unwrap();
        let rules = RuleSet::split(model("toymin"), &text).unwrap().into_iter();
        let rules = rules.map(|(text, _)| StartRule {
            text,
            line: 0,
            optimization: None,
        });
        let folder = folder(name);
        let run = start_in(&folder, name, rules.collect());
        run.change_areas(vec![area(&["(rotl _ _)"])]).unwrap();
        let rotate = "rewrite rotl\n  (rotl $a $b)\n  \
                      (or (shl $a (and $b 31)) (shru $a (and (sub 0 $b) 31)))";
        let arguments = json!({ "rules": rotate, "note": "idea" });
        run.call_json("a", "submit_change", &arguments).unwrap();
        while run.work().unwrap() {}
        run.state().unwrap().own.measures = true;
        measured(&run, 1, 0);
        (run, folder)
    }

    /// Only the lines of the tries can lead to a change without a submission.
    #[test]
    fn the_tool_changes_no_rules_by_itself_after_the_start() {
        let (run, _) = start("tool-alone");
        let mut state = run.state().unwrap();
        for line in [0, 1] {
            let (reason, why) = run.commit(&mut state, line, ChangedBy::Tool).unwrap_err();
            assert_eq!(reason, Reason::ToolFailed);
            assert!(why.contains("does not lead to this change"), "{why}");
        }
        assert_eq!(state.rules.version(), 0);
    }

    /// The change makes every program better.
    fn measured(run: &Optimization, number: u64, version: u64) {
        measured_as(run, number, version, [2, 1]);
    }

    /// With these cycles before and after the change.
    fn measured_as(run: &Optimization, number: u64, version: u64, cycles: [u64; 2]) {
        let numbers = |cycles| ProgramResult::Numbers {
            cycles,
            instructions: 1,
            bytes: 1,
        };
        let changed = ChangedFiles {
            files: 1,
            compared: 1,
            groups: 1,
        };
        let compared = ComparedRules {
            version,
            programs: vec![ComparedProgram {
                name: "program".into(),
                group: Some(0),
                levels: [cycles.map(numbers), cycles.map(numbers)],
            }],
            groups: vec![ComparedGroup {
                name: "group".into(),
                is_floating_point: false,
                levels: [None; 2],
            }],
            totals: [None; 2],
            changed: [changed; 3],
            has_unneeded_classes: false,
            broken_functions: vec![],
            limited_functions: vec![],
            changed_shares: None,
            notes: vec![],
            ran: 1,
            stored: 0,
            milliseconds: MeasuringTimes {
                prepare: 0,
                accepted: 0,
                submission: 0,
            },
        };
        let call = run.state().unwrap().own.submission("a", number).unwrap();
        run.measured(call, Measurement::Compared(Box::new(compared)))
            .unwrap();
    }

    fn accept(run: &Optimization) -> Result<Accepted, String> {
        let answer = run.accept(0, "a", 1, Duration::ZERO, &mut Notes::default());
        answer.map(|answer| match answer {
            Answer::Accept(accepted) => *accepted,
            other => panic!("{other:?}"),
        })
    }

    /// Accepts the second submission, whatever its numbers are.
    fn commit_other(run: &Optimization) {
        let mut state = run.state().unwrap();
        let call = state.own.submission("a", 2).unwrap();
        let version = state.rules.version();
        state.own.accepts.insert(0, call);
        let by = ChangedBy::Submission {
            call,
            measured_for: version,
        };
        run.commit(&mut state, 0, by).unwrap();
    }

    const LONG: &str = "select long\n  (add $a $b)\n  SUB rd=$u ra=$a rb=$a\n  \
                        ADD rd=$t ra=$a rb=$b\n  MOV rd=$dst ra=$t";

    fn submit_as_first(run: &Optimization, rules: &str, replaces: Value) -> SubmissionState {
        let arguments = json!({ "rules": rules, "replaces": replaces, "note": "idea" });
        run.call_json("a", "submit_change", &arguments).unwrap();
        state(run)
    }

    /// `first` is accepted. The first submission is any rule, and the second one is proved.
    fn start_before_change(
        name: &str,
        first: &str,
        (second, replaces): (&str, Value),
        between: impl FnOnce(&Optimization),
    ) -> (Optimization<'static>, PathBuf) {
        let folder = folder(name);
        let first = StartRule {
            text: first.into(),
            line: 0,
            optimization: None,
        };
        let run = start_in(&folder, name, vec![first]);
        between(&run);
        submit_as_first(&run, second, replaces);
        while run.work().unwrap() {}
        assert_eq!(state(&run), SubmissionState::Proved);
        run.state().unwrap().own.measures = true;
        measured(&run, 2, 0);
        (run, folder)
    }

    /// `LONG` waits because of `add`, and is worthwhile once the second submission is accepted.
    fn start_waiting(name: &str) -> (Optimization<'static>, PathBuf) {
        start_before_change(name, ADD, slower(), |run| {
            let state = submit_as_first(run, LONG, json!([]));
            assert_eq!(state, SubmissionState::NotWorthwhileYet);
        })
    }

    /// Four instructions instead of `add`.
    fn slower() -> (&'static str, Value) {
        let rule = "select slower\n  (add $a $b)\n  MOV rd=$t ra=$a\n  MOV rd=$u ra=$t\n  \
                    MOV rd=$v ra=$u\n  ADD rd=$dst ra=$v rb=$b";
        (rule, json!([{ "name": "add", "number": 0 }]))
    }

    fn why_it_waits_now(run: &Optimization, number: u64) -> String {
        let arguments = json!({ "submission": number });
        let shown = json!(run.call_json("a", "work_list", &arguments).unwrap());
        assert_eq!(shown["state"], "not_worthwhile_yet", "{shown}");
        shown["not_worthwhile"].to_string()
    }

    fn log_of(folder: &Path) -> String {
        fs::read_to_string(folder.join("log.jsonl")).unwrap()
    }

    /// The costs were compared with rules that are gone, so the answer does not count.
    #[test]
    fn costs_with_old_rules_make_nothing_wait() {
        let (run, folder) = start_before_change("optimization-old-costs", ADD, slower(), |run| {
            submit_as_first(run, SUB, json!([]));
        });
        at(&run, Step::Checked, commit_other);
        let state = submit_as_first(&run, LONG, json!([]));
        assert_eq!(state, SubmissionState::WaitsForProof);
        assert!(!log_of(&folder).contains("\"waiting\""));
    }

    /// The answer said something else, so its agent hears it afterwards, once.
    #[test]
    fn waiting_that_is_faster_than_the_answer_is_news() {
        let (slower, _) = slower();
        let (run, _) = start_before_change(
            "optimization-fast-waiting",
            slower,
            (ADD, json!([])),
            |run| {
                submit_as_first(run, SUB, json!([]));
            },
        );
        run.news("a", Duration::ZERO).unwrap();
        at(&run, Step::Described, |run| {
            commit_other(run);
            while run.work().unwrap() {}
        });
        let state = submit_as_first(&run, LONG, json!([]));
        assert_eq!(state, SubmissionState::NotWorthwhileYet);
        let news = run.news("a", Duration::ZERO).unwrap();
        let [News::Text(news)] = &news[..] else {
            panic!("{news:?}");
        };
        assert!(news.starts_with("submission 3 waits"), "{news}");
        assert_eq!(run.news("a", Duration::ZERO).unwrap(), []);
    }

    /// That says nothing about its rules.
    #[test]
    fn a_waiting_submission_is_not_refused_because_of_the_tool() {
        let (run, folder) = start_waiting("optimization-waiting-crash");
        commit_other(&run);
        at(&run, Step::Checked, |_| panic!("a crash in the checks"));
        // It ends, so nobody looks at it again and again.
        while run.work().unwrap() {}
        let why = why_it_waits_now(&run, 1);
        assert!(why.contains("the tool had a problem"), "{why}");
        assert!(!log_of(&folder).contains("[\"tool_failed\"]"));
        // The next change.
        let entries = ["(add _ _)", "(sub _ _)"];
        run.change_areas(vec![area(&entries)]).unwrap();
        assert!(run.work().unwrap());
        assert_eq!(state_of(&run, 1), SubmissionState::WaitsForProof);
    }

    /// Two rules for `a << 1`, which LLVM leaves to the rules. Only the solver can find out
    /// that both apply only to it. Each can be used wherever the
    /// other one can, so it counts for it (Q527).
    fn odd() -> String {
        let rule = |(name, condition): (&str, &str)| {
            format!("select {name}\n  (shl $a #c)\n  if {condition}\n  ADD rd=$dst ra=$a rb=$a")
        };
        [("one", "c * 3 == 3"), ("other", "c * 5 == 5")]
            .map(rule)
            .join("\n\n")
    }

    /// The solver has no answer about rules that are accepted in the meantime.
    #[test]
    fn a_waiting_submission_is_not_refused_without_an_answer() {
        let areas = |entries: &[&str]| vec![area(&[&["(add _ _)", "(shl _ _)"], entries].concat())];
        let (slower, replaces) = slower();
        let second = [slower, &odd()].join("\n\n");
        let name = "optimization-waiting-answer";
        let (mut run, folder) = start_before_change(name, ADD, (&second, replaces), |run| {
            run.change_areas(areas(&[])).unwrap();
            let state = submit_as_first(run, LONG, json!([]));
            assert_eq!(state, SubmissionState::NotWorthwhileYet);
        });
        commit_other(&run);
        let model = run.model;
        run.change_model(model_within("toymin", Duration::ZERO));
        while run.work().unwrap() {}
        let why = why_it_waits_now(&run, 1);
        assert!(why.contains("the solver has no answer"), "{why}");
        assert!(!log_of(&folder).contains("[\"no_answer\"]"));
        // The next change.
        run.change_model(model);
        run.change_areas(areas(&["(sub _ _)"])).unwrap();
        while run.work().unwrap() {}
        assert_eq!(state_of(&run, 1), SubmissionState::Proved);
    }

    /// Q514: it goes on, and the log says that nobody has compared its costs.
    #[test]
    fn the_log_says_if_nobody_knows_the_costs() {
        // Each step makes four shifts out of one, so the cost of `far` is too large.
        let quarter = "(shl $a #(c - 2))";
        let half = format!("(add {quarter} {quarter})");
        let quarters =
            format!("rewrite quarters\n  (shl $a #c)\n  if c > 1 && c < 32\n  (add {half} {half})");
        let one = "select one\n  (shl $a 0)\n  MOV rd=$dst ra=$a";
        let rules = [ADD, SUB, one, &quarters].map(|text| StartRule {
            text: text.into(),
            line: 0,
            optimization: None,
        });
        let name = "optimization-unknown-costs";
        let folder = folder(name);
        let run = start_in(&folder, name, rules.into());
        run.change_areas(vec![area(&["(sub _ _)"])]).unwrap();
        let submit = |of: &str, are_compared: bool| {
            let rule = format!("select none\n  (sub {of} {of})\n  SUB rd=$dst ra=$a rb=$a");
            let state = submit_as_first(&run, &rule, json!([]));
            assert_eq!(state, SubmissionState::WaitsForProof);
            let log = log_of(&folder);
            let line = log
                .lines()
                .filter(|line| line.contains("are_costs_compared"));
            let compared = format!("\"are_costs_compared\":{are_compared}");
            assert!(line.last().unwrap().contains(&compared), "{of}");
        };
        submit("(add $a $a)", true);
        let far = "(shl $a 30)";
        submit(&format!("(add (add {far} {far}) {far})"), false);
    }

    /// Q512, also if nothing goes away: here the solver cannot say for which constants the new
    /// rule applies, so nobody would know the cost of the accepted one any more. The work list
    /// has no entry for so large patterns, so that it has no question for the solver. The two
    /// conditions differ, because what is decided for a path is not asked again.
    #[test]
    fn a_new_rule_can_hide_the_costs_of_an_accepted_one() {
        let and = "select and\n  (and $a $b)\n  AND rd=$dst ra=$a rb=$b";
        let xor = "select xor\n  (xor $a $b)\n  XOR rd=$dst ra=$a rb=$b";
        let zero = "select zero\n  (and (xor $a $a) #c)\n  XOR rd=$t ra=$a rb=$a\n  \
                    MOV rd=$dst ra=$t";
        let combine = "combine same\n  (xor (and (xor $a $a) #c) $b)\n  if c * 5 == 15\n  $b";
        let rules = [and, xor, zero, combine].map(|text| StartRule {
            text: text.into(),
            line: 0,
            optimization: None,
        });
        let name = "optimization-new-rule-hides";
        let folder = folder(name);
        let mut run = start_in(&folder, name, rules.into());
        run.change_model(model_within("toymin", Duration::ZERO));
        let new = "select new\n  (and (xor $a $a) #c)\n  if c * 3 == 9\n  \
                   XOR rd=$dst ra=$a rb=$a";
        submit_as_first(&run, new, json!([]));
        let why = why_it_waits_now(&run, 1);
        assert!(why.contains("`same` is an accepted rule"), "{why}");
    }

    /// `LONG` is worthwhile now, but has a question for the orchestrator, and there is no room.
    fn start_held(name: &str, most: usize) -> (Optimization<'static>, PathBuf) {
        let (mut run, folder) = start_waiting(name);
        run.harness.options.as_mut().unwrap().open_questions = 1;
        let arguments = json!({ "about": "area_too_large", "text": "text" });
        run.call_json("a", "ask_orchestrator", &arguments).unwrap();
        run.harness.options.as_mut().unwrap().open_questions = most;
        commit_other(&run);
        run.change_areas(vec![area(&["(sub _ _)"])]).unwrap();
        while run.work().unwrap() {}
        (run, folder)
    }

    /// Room for its question is one change, so a crash after it is not repeated.
    #[test]
    fn a_crash_does_not_make_a_waiting_submission_come_again() {
        let (run, folder) = start_held("optimization-held-crash", 1);
        let question = run.questions().unwrap()[0].question;
        run.decide(question, false, "").unwrap();
        let lines = log_of(&folder).lines().count();
        at(&run, Step::Checked, |_| panic!("a crash in the checks"));
        assert!(run.work().unwrap());
        at(&run, Step::Checked, |_| {
            panic!("a second look without a change")
        });
        assert!(!run.work().unwrap());
        assert_eq!(log_of(&folder).lines().count(), lines + 1);
        let why = why_it_waits_now(&run, 1);
        assert!(why.contains("the tool had a problem"), "{why}");
    }

    /// Q468: its question would stay open, so nothing goes on by itself.
    #[test]
    fn a_held_submission_does_not_wait_for_an_orchestrator_that_is_gone() {
        let (run, _) = start_held("optimization-held-alone", 1);
        let place = RunnerEvent::Place {
            round: 0,
            group: 0,
            limit: 1.0,
            text: String::new(),
            is_outside: true,
            is_report: false,
        };
        run.record_runner(place).unwrap();
        let ended = RunnerEvent::GroupEnded {
            round: 0,
            group: 0,
            reason: "text".into(),
        };
        run.record_runner(ended).unwrap();
        while run.work().unwrap() {}
        let why = why_it_waits_now(&run, 1);
        assert_eq!(why, json!([text("held without answers")]).to_string());
    }

    /// The process stopped before the answer arrived, whatever that said.
    #[test]
    fn a_lost_answer_about_waiting_is_news() {
        let (run, _) = start_waiting("optimization-lost-waiting");
        run.news("a", Duration::ZERO).unwrap();
        let refused = "select bad\n  (add $a $b)\n  SUB rd=$dst ra=$a rb=$b";
        for (rules, start) in [(refused, "submission 3 is"), (LONG, "submission 4 waits")] {
            submit_as_first(&run, rules, json!([]));
            run.process_stopped("a", false).unwrap();
            let news = run.news("a", Duration::ZERO).unwrap();
            let [News::Text(news)] = &news[..] else {
                panic!("{news:?}");
            };
            assert!(news.starts_with(start), "{news}");
        }
        // An answer that arrived says it.
        submit_as_first(&run, LONG, json!([]));
        assert_eq!(run.news("a", Duration::ZERO).unwrap(), []);
    }

    /// Its agent looks at the news while it does not wait for a moment.
    #[test]
    fn waiting_again_is_news_if_nobody_has_heard_it() {
        let (run, _) = start("optimization-unheard");
        submit(&run);
        let call = run.state().unwrap().own.submission("a", 1).unwrap();
        let moved = |to: Progress| {
            let mut state = run.locked().unwrap();
            let mut questions = Questions::default();
            run.moved(&mut state, call, to, &mut questions).unwrap();
        };
        let waiting = || Progress::Waiting {
            costs: vec![],
            held: Some(Held::Tool("late".into())),
        };
        let checked = || Progress::Checked {
            are_costs_compared: true,
            areas: vec![],
        };
        let news = || run.news("a", Duration::ZERO).unwrap().len();
        moved(waiting());
        moved(checked());
        assert_eq!(news(), 0);
        moved(waiting());
        assert_eq!(news(), 1);
        // Now it knows.
        moved(checked());
        assert_eq!(news(), 0);
        moved(waiting());
        assert_eq!(news(), 0);
    }

    /// The areas change before the first measurement, so that is not what it waits for.
    #[test]
    fn accept_names_the_orchestrator_if_a_first_measurement_waits_for_it() {
        let (run, _) = start("optimization-wanted-asks");
        submit(&run);
        while run.work().unwrap() {}
        {
            let mut state = run.state().unwrap();
            state.own.measures = true;
            let call = state.own.submission("a", 1).unwrap();
            state.own.submissions.get_mut(&call).unwrap().has_waited = true;
        }
        let why = || accept(&run).unwrap().why.unwrap();
        assert_eq!(why(), text("accept measures first"));
        run.change_areas(vec![area(&["(sub _ _)"])]).unwrap();
        run.work().unwrap();
        assert_eq!(state(&run), SubmissionState::WaitsForOrchestrator);
        assert_eq!(why(), text("accept goes on"));
    }

    /// It waits for room for its question, and is only refused if there can never be any.
    #[test]
    fn a_waiting_submission_waits_for_room_for_its_questions() {
        for (most, has_room) in [(1, true), (0, false)] {
            let (run, folder) = start_held("optimization-waiting-questions", most);
            if !has_room {
                assert_eq!(state_of(&run, 1), SubmissionState::Refused);
                assert!(log_of(&folder).contains("[\"too_many_questions\"]"));
                continue;
            }
            let why = why_it_waits_now(&run, 1);
            assert!(why.contains("too many of your questions"), "{why}");
            assert!(!log_of(&folder).contains("[\"too_many_questions\"]"));
            let [question] = &run.questions().unwrap()[..] else {
                panic!("one question");
            };
            run.decide(question.question, false, "").unwrap();
            while run.work().unwrap() {}
            assert_eq!(state_of(&run, 1), SubmissionState::WaitsForOrchestrator);
        }
    }

    /// `accept` starts the first measurement only after the proof, and within the limit of
    /// unfinished submissions, where this one does not count itself.
    #[test]
    fn only_a_proved_submission_is_measured_for_accept() {
        let (mut run, folder) = start("optimization-wanted");
        submit(&run);
        let wanted = || log_of(&folder).matches("\"measurement_wanted\"").count();
        let has_waited = |run: &Optimization| {
            let mut state = run.state().unwrap();
            state.own.measures = true;
            let call = state.own.submission("a", 1).unwrap();
            state.own.submissions.get_mut(&call).unwrap().has_waited = true;
        };
        has_waited(&run);
        run.harness.options.as_mut().unwrap().unfinished = 1;
        let error = accept(&run).unwrap_err();
        assert!(error.contains("not measured yet"), "{error}");
        assert_eq!(wanted(), 0);
        while run.work().unwrap() {}
        assert_eq!(state(&run), SubmissionState::Proved);

        let other = "select other\n  (add $a $b)\n  ADD rd=$dst ra=$b rb=$a";
        assert_eq!(
            submit_as_first(&run, other, json!([])),
            SubmissionState::WaitsForProof
        );
        let error = accept(&run).unwrap_err();
        assert!(error.contains("at most 1 can be"), "{error}");
        assert_eq!(wanted(), 0);

        run.harness.options.as_mut().unwrap().unfinished = 2;
        for _ in 0..2 {
            let answer = accept(&run).unwrap();
            assert_eq!(answer.why.as_deref(), Some(text("accept measures first")));
        }
        assert_eq!(wanted(), 1);
    }

    /// Before `accept` locks the state for the last time, something else can change. Then it
    /// starts again. New areas need new checks, and new rules another measurement too.
    #[test]
    fn a_change_during_accept_counts() {
        let log = |folder: &Path| fs::read_to_string(folder.join("log.jsonl")).unwrap();
        let (run, folder) = start_measured("optimization-accept-areas");
        at(&run, Step::Described, |run| {
            run.change_areas(vec![area(&["(sub _ _)"])]).unwrap();
        });
        let answer = accept(&run).unwrap();
        assert_eq!(answer.why.as_deref(), Some(text("accept goes on")));
        assert_eq!(state_of(&run, 1), SubmissionState::WaitsForOrchestrator);
        assert!(log(&folder).contains("\"has_new_rules\":false"));
        assert!(!log(&folder).contains("\"not_accepted\""));

        let (run, folder) = start_measured("optimization-accept-rules");
        at(&run, Step::Described, commit_other);
        let answer = accept(&run).unwrap();
        assert_eq!(answer.why.as_deref(), Some(text("accept goes on")));
        assert_eq!(state_of(&run, 1), SubmissionState::WaitsForMeasurement);
        assert!(log(&folder).contains("\"has_new_rules\":true"));
        assert!(!log(&folder).contains("\"not_accepted\""));
        // Only then it gets to the decision.
        measured(&run, 1, 1);
        let why = accept(&run).unwrap().why.unwrap();
        assert!(why.contains("no rule covers `shl`"), "{why}");
        assert_eq!(log(&folder).matches("\"changed\":{\"").count(), 1);
    }

    /// Between the review of all rules and the last lock, another change is accepted, and this
    /// one is checked and measured again. The review is still about the old rules.
    #[test]
    fn a_review_only_counts_for_its_rules() {
        let (run, _) = start_measured("optimization-accept-review");
        at(&run, Step::Described, |run| {
            commit_other(run);
            let answer = accept(run).unwrap();
            assert_eq!(answer.why.as_deref(), Some(text("accept goes on")));
            measured(run, 1, 1);
        });
        // `sub` is accepted, so only the old review misses it.
        let why = accept(&run).unwrap().why.unwrap();
        assert!(why.contains("`shl`") && !why.contains("`sub`"), "{why}");
    }

    /// The same with a new result for the same rules. No program notices the change any more, so
    /// its costs decide, and `accept` has not looked at them yet.
    #[test]
    fn a_new_result_that_nobody_notices_needs_a_look_at_the_costs() {
        let (run, folder) = start_complete("optimization-accept-unnoticed");
        at(&run, Step::Described, |run| {
            measured_as(run, 1, 0, [2, 2]);
        });
        let answer = accept_first(&run);
        assert_eq!(answer["is_accepted"], false, "{answer}");
        let why = answer["why"].to_string();
        assert!(why.contains("costs of `rewrite` rules"), "{why}");
        assert!(!log_of(&folder).contains("\"changed\":{\""));
    }

    /// The same between the moment when a thread takes a submission to measure it and the
    /// beginning of that. The checks come again first.
    #[test]
    fn nothing_is_measured_before_the_new_checks() {
        let (run, _) = start_proved("optimization-measure-late");
        at(&run, Step::Claimed, commit_other);
        // There is no compiler here, so measuring would be an error.
        assert_eq!(run.work(), Ok(true));
        assert_eq!(state_of(&run, 1), SubmissionState::WaitsForMeasurement);
        for _ in [Stage::Check, Stage::Proof] {
            assert_eq!(run.work(), Ok(true));
        }
        assert!(run.work().unwrap_err().contains("cannot measure"));
    }

    /// Calculations of which one can be held, as if it took very long.
    struct Slow {
        calculations: Arc<Calculations<'static>>,
        gate: Arc<Mutex<()>>,
        /// Which one is held, counted from now on. Zero is none.
        held: Arc<AtomicUsize>,
        started: Arc<AtomicUsize>,
    }

    impl Slow {
        fn new(run: &mut Optimization<'static>) -> Self {
            let gate = Arc::new(Mutex::new(()));
            let [held, started] = [0, 0].map(|number| Arc::new(AtomicUsize::new(number)));
            let (own_gate, own_held) = (Arc::clone(&gate), Arc::clone(&held));
            let own_started = Arc::clone(&started);
            let calculations = Calculations::new(move |job| {
                own_started.fetch_add(1, Ordering::SeqCst);
                let next = |left: usize| left.checked_sub(1);
                let left = own_held.fetch_update(Ordering::SeqCst, Ordering::SeqCst, next);
                let gate = (left == Ok(1)).then(|| Arc::clone(&own_gate));
                thread::spawn(move || {
                    if let Some(gate) = gate {
                        drop(gate.lock().unwrap());
                    }
                    job();
                });
            });
            run.calculate_with(&calculations);
            Self {
                calculations,
                gate,
                held,
                started,
            }
        }

        /// The next calculation goes on until this is dropped, and has a short limit.
        fn hold(&self, run: &mut Optimization) -> MutexGuard<'_, ()> {
            self.hold_number(1, Duration::from_millis(50), run)
        }

        /// The same for a later one. Those before it must end within the limit.
        fn hold_number(
            &self,
            number: usize,
            limit: Duration,
            run: &mut Optimization,
        ) -> MutexGuard<'_, ()> {
            run.settings.check_limit = limit;
            self.started.store(0, Ordering::SeqCst);
            self.held.store(number, Ordering::SeqCst);
            self.gate.lock().unwrap()
        }

        /// The one with this number was held and given up, and nothing has started after it.
        fn assert_last(&self, number: usize) {
            assert_eq!(self.calculations.given_up(), 1);
            assert_eq!(self.started.load(Ordering::SeqCst), number);
        }

        fn wait_for(&self, given_up: usize) {
            while self.calculations.given_up() != given_up {
                thread::sleep(Duration::from_millis(1));
            }
        }
    }

    const NO_LIMIT: Duration = Duration::from_secs(1000);

    /// Q579. Nothing that ends after the limit changes anything.
    #[test]
    fn a_check_that_takes_too_long_refuses_the_submission() {
        let (mut run, folder) = start("optimization-long-check");
        let slow = Slow::new(&mut run);
        let held = slow.hold(&mut run);
        assert_eq!(submit(&run), SubmissionState::Refused);
        slow.wait_for(1);
        let log = log_of(&folder);
        let line = log
            .lines()
            .rfind(|line| line.contains("\"moved\""))
            .unwrap();
        assert!(line.contains("\"refused\":[\"no_answer\"]"), "{line}");
        assert!(line.contains(text("check too long")), "{line}");
        assert!(run.state().unwrap().own.proofs.is_empty());

        // The same again, while that goes on. Nothing starts, however much time there is.
        run.settings.check_limit = NO_LIMIT;
        assert_eq!(submit(&run), SubmissionState::Refused);
        slow.assert_last(1);
        assert!(last_line(&folder).contains(text("check too long")));
        // Another change does not wait for it.
        let other = submit_as_first(&run, OWN, json!([]));
        assert_eq!(other, SubmissionState::WaitsForProof);

        let log = log_of(&folder);
        drop(held);
        slow.wait_for(0);
        assert_eq!(log_of(&folder), log);
        assert_eq!(state_of(&run, 1), SubmissionState::Refused);
        assert_eq!(state_of(&run, 2), SubmissionState::Refused);
        for wrong in ["tool_failed", "contradiction", "\"wrong\""] {
            assert!(!log.contains(wrong), "{wrong}: {log}");
        }
        while run.work().unwrap() {}
        assert_eq!(submit(&run), SubmissionState::WaitsForProof);
        while run.work().unwrap() {}
        assert_eq!(state(&run), SubmissionState::Proved);
    }

    /// Each calculation of a check must refuse, not only the work list, which is the first one.
    #[test]
    fn a_later_calculation_that_takes_too_long_refuses_too() {
        for (what, number) in [("cycles", 2), ("costs", 3)] {
            let (mut run, folder) = start(&format!("optimization-long-{what}"));
            let slow = Slow::new(&mut run);
            let held = slow.hold_number(number, Duration::from_secs(3), &mut run);
            assert_eq!(submit(&run), SubmissionState::Refused, "{what}");
            // Otherwise, the next one would refuse, because no time is left for it.
            slow.assert_last(number);
            assert!(log_of(&folder).contains("\"refused\":[\"no_answer\"]"));
            drop(held);
            slow.wait_for(0);
            run.settings.check_limit = NO_LIMIT;
            assert_eq!(submit(&run), SubmissionState::WaitsForProof, "{what}");
        }
    }

    /// Whatever was answered before the limit counts, so nobody asks for it again.
    #[test]
    fn answers_before_the_limit_stay_in_the_log() {
        let name = "optimization-long-check-answers";
        let folder = folder(name);
        let mut run = start_on(arm(), &folder, name, vec![], Settings::new(LIMIT));
        run.change_areas(vec![area(&["(eq _ _)"])]).unwrap();
        let slow = Slow::new(&mut run);
        let held = slow.hold(&mut run);
        assert_eq!(
            submit_as_first(&run, SAME, json!([])),
            SubmissionState::Refused
        );
        let lines = lines_in(&folder).unwrap();
        let questions = lines.iter().filter_map(|line| line.event.questions());
        let asked: Vec<_> = questions.flat_map(|all| &all.stack_pointer).collect();
        assert_eq!(asked.len(), 1, "{}", log_of(&folder));
        drop(held);
    }

    /// The agents wait for the state of the run, and not for each other's calculations.
    #[test]
    fn the_limit_can_come_while_others_have_the_lock() {
        let (mut run, folder) = start("optimization-long-check-lock");
        let slow = Slow::new(&mut run);
        let held = slow.hold(&mut run);
        thread::scope(|scope| {
            let first = scope.spawn(|| submit(&run));
            while slow.held.load(Ordering::SeqCst) > 0 {
                thread::sleep(Duration::from_millis(1));
            }
            let state = run.state().unwrap();
            slow.wait_for(1);
            let lines = log_of(&folder).lines().count();
            thread::sleep(Duration::from_millis(50));
            assert_eq!(log_of(&folder).lines().count(), lines);
            drop(state);
            assert_eq!(first.join().unwrap(), SubmissionState::Refused);
        });
        drop(held);
    }

    /// Only the calculations count. Here the check waits for longer than its limit, and then
    /// looks at other rules.
    #[test]
    fn waiting_does_not_count_for_the_limit_of_a_check() {
        let (mut run, _) = start("optimization-long-wait");
        let slow = Slow::new(&mut run);
        let limit = Duration::from_secs(3);
        run.settings.check_limit = limit;
        at(&run, Step::Checked, move |run| {
            thread::sleep(limit);
            run.change_areas(vec![area(&["(add _ _)", "(sub _ _)"])])
                .unwrap();
        });
        assert_eq!(submit(&run), SubmissionState::WaitsForProof);
        assert_eq!(slow.calculations.given_up(), 0);
    }

    /// As without an answer of the solver.
    #[test]
    fn a_waiting_submission_keeps_waiting_if_its_check_takes_too_long() {
        let (mut run, folder) = start_waiting("optimization-waiting-long-check");
        commit_other(&run);
        let slow = Slow::new(&mut run);
        let held = slow.hold(&mut run);
        while run.work().unwrap() {}
        let why = why_it_waits_now(&run, 1);
        assert!(why.contains(text("check too long")), "{why}");
        assert!(!log_of(&folder).contains("[\"no_answer\"]"));
        drop(held);
        slow.wait_for(0);
        // The next change.
        run.settings.check_limit = NO_LIMIT;
        let entries = ["(add _ _)", "(sub _ _)"];
        run.change_areas(vec![area(&entries)]).unwrap();
        assert!(run.work().unwrap());
        assert_eq!(state_of(&run, 1), SubmissionState::WaitsForProof);
    }

    /// Then nothing is accepted, also not later, until the agent calls `accept` again. The second
    /// calculation is about the costs, and only for a change that no program notices.
    #[test]
    fn nothing_is_accepted_if_the_last_check_takes_too_long() {
        for (name, number, cycles) in [
            ("optimization-accept-long", 1, [2, 1]),
            ("optimization-accept-long-costs", 2, [2, 2]),
        ] {
            let (mut run, folder) = start_complete(name);
            measured_as(&run, 1, 0, cycles);
            let before = state_of(&run, 1);
            let slow = Slow::new(&mut run);
            let held = slow.hold_number(number, Duration::from_secs(3), &mut run);
            let late = |run: &Optimization| {
                let error = run.call_json("a", "accept", &json!({ "submission": 1 }));
                let error = error.unwrap_err();
                assert!(error.contains(text("accept too long")), "{error}");
                slow.assert_last(number);
                assert!(last_line(&folder).contains("\"refused\":[\"no_answer\"]"));
                assert_eq!(state_of(run, 1), before);
                assert!(!log_of(&folder).contains("\"changed\":{\""));
            };
            late(&run);
            run.settings.check_limit = NO_LIMIT;
            late(&run);
            drop(held);
            slow.wait_for(0);
            assert_eq!(state_of(&run, 1), before);
            assert!(!log_of(&folder).contains("\"changed\":{\""));
            // Nothing compares the costs of its `rewrite` rule.
            assert_eq!(accept_first(&run)["is_accepted"], cycles == [2, 1]);
        }
    }

    /// With its line in the log, which a change needs.
    fn accept_first(run: &Optimization) -> Value {
        let answer = run.call_json("a", "accept", &json!({ "submission": 1 }));
        json!(answer.unwrap())
    }

    /// Later submissions are compared with the work list of the new rules, as after a restart.
    #[test]
    fn accepting_changes_the_work_list() {
        let (run, _) = start_complete("optimization-accept-list");
        let lists = || {
            let state = run.state().unwrap();
            let (list, _) = review(&run.cases, &state.rules.marked()).unwrap();
            [&state.own.list, &list].map(|list| json!(list.entries))
        };
        let [before, expected] = lists();
        assert_eq!(before, expected);
        assert_eq!(accept_first(&run)["is_accepted"], true);
        let [after, expected] = lists();
        assert_eq!(after, expected);
        // `rotl` is covered now. Otherwise this would show nothing.
        assert_ne!(after, before);
    }

    /// The start, the check of a submission, `accept` and the costs share the answers.
    #[test]
    fn an_optimization_asks_the_solver_nothing_twice() {
        let (run, _) = start_complete("optimization-known-cases");
        assert_eq!(accept_first(&run)["is_accepted"], true);
        let asked = run.cases.asked();
        assert_eq!(run.cases.answered(), asked);
        let rules = run.state().unwrap().rules.marked();
        let list_with = |cases: &Arc<KnownCases>| json!(review(cases, &rules).unwrap().0);
        // The list after the change needs the solver, but the run has its answers.
        let alone = KnownCases::new(run.model);
        assert_eq!(list_with(&run.cases), list_with(&alone));
        assert!(alone.asked() > 0);
        assert_eq!(run.cases.asked(), asked);
    }

    /// The rules have changed, so the agent must hear that, and not only that the round is over.
    #[test]
    fn a_round_that_ends_after_the_change_does_not_hide_it() {
        let (run, folder) = start_complete("optimization-accept-round-ends");
        at(&run, Step::Worked, |run| run.end_round().unwrap());
        assert_eq!(accept_first(&run)["is_accepted"], true);
        let log = fs::read_to_string(folder.join("log.jsonl")).unwrap();
        let [change, end] = ["\"changed\":{\"", "\"round_ended\""].map(|what| log.find(what));
        assert!(change.is_some() && change < end, "{log}");
    }

    #[test]
    fn nothing_is_accepted_after_the_end() {
        fn contradict(run: &Optimization) {
            run.stop(vec![contradiction(About::Rule, "add", "text", "both")]);
        }
        fn end_round(run: &Optimization) {
            run.end_round().unwrap();
        }
        for (name, end, expected) in [
            ("round", end_round as fn(&Optimization), "round has ended"),
            ("contradiction", contradict, "SERIOUS MISTAKE"),
        ] {
            let (run, folder) = start_measured(&format!("optimization-accept-after-{name}"));
            at(&run, Step::Described, end);
            let error = accept(&run).unwrap_err();
            assert!(error.contains(expected), "{error}");
            // It did not get to the decision.
            let log = fs::read_to_string(folder.join("log.jsonl")).unwrap();
            assert!(!log.contains("\"not_accepted\""), "{log}");
        }
    }
}
