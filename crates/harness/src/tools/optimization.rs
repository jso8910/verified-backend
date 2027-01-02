//! The tools of the optimization harness, with the arguments and answers that only it has. The
//! texts are in `prompts/optimization/tools.md`.
use std::collections::{BTreeMap, BTreeSet};

use rules::work_list::Warning;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{CHECK, COMPILE, Call, CurrentRule, FIND_INSTRUCTIONS, RuleId, Tool, schema};
use crate::{News, OpenQuestion, texts::tool as text};

/// The tools of an agent that looks for better rules, in the order in which it needs them.
pub const AGENT: &[Tool] = &[
    tool!(
        Submissions(SubmissionsArguments),
        "work_list",
        text("work_list")
    ),
    tool!(
        ListAreas(ListAreasArguments),
        "list_areas",
        text("list_areas")
    ),
    tool!(
        ListRules(ListRulesArguments),
        "list_rules",
        text("list_rules")
    ),
    TIME_SHARES,
    PATTERN_CYCLES,
    FIND_INSTRUCTIONS,
    CHECK,
    COMPILE,
    tool!(
        WriteNotes(WriteNotesArguments),
        "write_notes",
        text("write_notes")
    ),
    tool!(
        ReadNotes(ReadNotesArguments),
        "read_notes",
        text("read_notes")
    ),
    tool!(
        SubmitChange(SubmitChangeArguments),
        "submit_change",
        text("submit_change")
    ),
    tool!(Accept(AcceptArguments), "accept", text("accept")),
    tool!(
        AskOrchestrator(AskOrchestratorArguments),
        "ask_orchestrator",
        text("ask_orchestrator")
    ),
    REPORT,
];

const REPORT: Tool = tool!(
    Report(ReportArguments),
    "report_problem",
    text("report_problem")
);

const OVERVIEW: Tool = tool!(Overview(OverviewArguments), "overview", text("overview"));

const LIST_ALL_RULES: Tool = tool!(
    ListAllRules(ListAllRulesArguments),
    "list_rules",
    text("list_rules.orchestrator")
);

const TIME_SHARES: Tool = tool!(
    TimeShares(TimeSharesArguments),
    "time_shares",
    text("time_shares")
);

const PATTERN_CYCLES: Tool = tool!(
    PatternCycles(PatternCyclesArguments),
    "pattern_cycles",
    text("pattern_cycles")
);

const READ_ALL_NOTES: Tool = tool!(
    ReadAllNotes(ReadAllNotesArguments),
    "read_notes",
    text("read_all_notes")
);

/// The tools of the orchestrator. None of them submits or accepts a rule. The runner starts the
/// agents that it wants.
pub const ORCHESTRATOR: &[Tool] = &[
    OVERVIEW,
    LIST_ALL_RULES,
    TIME_SHARES,
    PATTERN_CYCLES,
    FIND_INSTRUCTIONS,
    READ_ALL_NOTES,
    tool!(
        StartAgent(StartAgentArguments),
        "start_agent",
        text("start_agent")
    ),
    tool!(
        WaitForNews(WaitForNewsArguments),
        "wait_for_news",
        text("wait_for_news")
    ),
    tool!(
        ChangeAreas(ChangeAreasArguments),
        "change_areas",
        text("change_areas")
    ),
    tool!(Decide(DecideArguments), "decide", text("decide")),
    tool!(EndRound(EndRoundArguments), "end_round", text("end_round")),
    tool!(EndRun(EndRunArguments), "end_run", text("end_run")),
    REPORT,
];

/// The tools of the agent that writes the final report.
pub const REPORTER: &[Tool] = &[
    OVERVIEW,
    LIST_ALL_RULES,
    READ_ALL_NOTES,
    tool!(
        WriteReport(WriteReportArguments),
        "write_report",
        text("write_report")
    ),
];

/// Those of these tools that an agent has. Without `shows_shares`, nobody hears of the tools that
/// say where the cycles go, see [`crate::Options::shows_shares`].
pub fn offered(tools: &[Tool], shows_shares: bool) -> Vec<Tool> {
    let about_shares = [TIME_SHARES.name, PATTERN_CYCLES.name];
    let is_offered = |tool: &&Tool| shows_shares || !about_shares.contains(&tool.name);
    tools.iter().filter(is_offered).copied().collect()
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TimeSharesArguments {
    #[serde(default)]
    #[schemars(description = text("time_shares.after"))]
    pub after: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PatternCyclesArguments {
    #[schemars(description = text("pattern_cycles.pattern"))]
    pub pattern: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OverviewArguments {
    #[serde(default)]
    #[schemars(description = text("overview.agent"))]
    pub agent: Option<String>,
    #[serde(default)]
    #[schemars(description = text("overview.submission"))]
    pub submission: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StartAgentArguments {
    #[schemars(description = text("start_agent.name"))]
    pub name: String,
    #[schemars(description = text("start_agent.description"))]
    pub description: String,
    #[schemars(description = text("start_agent.list"))]
    pub list: Vec<String>,
    /// Nobody is told about it. It only exists so that a call with another limit than the normal
    /// one hears why it is refused.
    #[serde(default)]
    #[schemars(skip)]
    pub limit: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WaitForNewsArguments {}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChangeAreasArguments {
    #[schemars(description = text("change_areas.areas"))]
    pub areas: Vec<ChangedArea>,
}

/// Its description stays, because the agent has it already.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(description = text("change_areas.area"))]
pub struct ChangedArea {
    #[schemars(description = text("change_areas.name"))]
    pub name: String,
    #[schemars(description = text("change_areas.list"))]
    pub list: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DecideArguments {
    #[schemars(description = text("decide.question"))]
    pub question: u64,
    #[schemars(description = text("decide.answer"))]
    pub answer: Choice,
    #[schemars(description = text("decide.reason"))]
    pub reason: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Choice {
    InScope,
    OutsideOfArea,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EndRoundArguments {}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EndRunArguments {
    #[schemars(description = text("end_run.note"))]
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WriteReportArguments {
    #[schemars(description = text("write_report.text"))]
    pub text: String,
}

/// The answer of `ask_orchestrator` if no orchestrator works any more.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct NobodyAnswers {
    pub question: &'static str,
}

/// The state of an optimization, for the orchestrator and for the final report.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RunOverview {
    /// Counts from 1.
    pub round: usize,
    /// How many more rounds there can be.
    pub rounds_left: usize,
    /// How many more agents can start in this round.
    pub agents_left: usize,
    pub used_percent_of_budget: u64,
    /// Of all rounds.
    pub areas: Vec<AreaState>,
    /// The oldest ones. All of them also come as news.
    pub open_questions: Vec<OpenQuestion>,
    pub questions_left_out: usize,
    /// The newest ones, if there are too many for an answer.
    pub submissions: Vec<SubmissionOf>,
    pub submissions_left_out: usize,
    pub reports: Vec<ReportOf>,
    pub reports_left_out: usize,
    /// Not in an overview of one agent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub removed_before_the_agents: Option<RemovedAtStart>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AreaState {
    pub name: String,
    pub round: usize,
    /// As it is now. Empty after its round.
    pub list: Vec<String>,
    pub limit: u64,
    /// The last one that worked on it.
    pub agent: Option<String>,
    /// Why no agent works on it any more.
    pub has_ended: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SubmissionOf {
    pub agent: String,
    /// Who had the idea, if its agent has it from an earlier round.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_agent: Option<String>,
    pub area: String,
    #[serde(flatten)]
    pub line: SubmissionLine,
    /// See [`MeasuredChange`].
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub totals: Vec<Means>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ReportOf {
    pub agent: String,
    #[serde(flatten)]
    pub report: ReportArguments,
}

/// The answer of `wait_for_news`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LeaderNews {
    pub news: Vec<News>,
    /// Whether the next call returns more at once, because not everything fitted.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub has_more: bool,
    /// The areas on which an agent works, or for which one will start.
    pub working: Vec<String>,
    pub used_percent_of_budget: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct EndedRound {
    pub is_done: bool,
    /// 0 also if too little of the budget is left for another one.
    pub rounds_left: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SubmissionsArguments {
    #[serde(default)]
    #[schemars(description = text("work_list.submission"))]
    pub submission: Option<u64>,
    #[serde(default)]
    #[schemars(description = text("work_list.wait"))]
    pub wait: bool,
    #[serde(default)]
    #[schemars(description = text("work_list.facts"))]
    pub facts: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListAreasArguments {
    #[serde(default)]
    #[schemars(description = text("list_areas.pattern"))]
    pub pattern: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListRulesArguments {
    #[serde(default)]
    #[schemars(description = text("list_rules.pattern"))]
    pub pattern: Option<String>,
    #[serde(default)]
    #[schemars(description = text("list_rules.after"))]
    pub after: Option<String>,
    #[serde(default)]
    #[schemars(description = text("list_rules.others"))]
    pub others: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListAllRulesArguments {
    #[serde(default)]
    #[schemars(description = text("list_rules.pattern"))]
    pub pattern: Option<String>,
    #[serde(default)]
    #[schemars(description = text("list_rules.after"))]
    pub after: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SubmitChangeArguments {
    #[serde(default)]
    #[schemars(description = text("submit_change.rules"))]
    pub rules: String,
    #[serde(default)]
    #[schemars(description = text("submit_change.replaces"), with = "Vec<AcceptedRule>")]
    pub replaces: Vec<RuleId>,
    #[schemars(description = text("submit_change.note"))]
    pub note: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(description = include_str!("../../../../prompts/proofs-argument.txt"))]
    pub proofs: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AcceptArguments {
    #[schemars(description = text("accept.submission"))]
    pub submission: u64,
    /// Only for the log. The tool does not check whether it is needed, because nobody has said
    /// what "clearly slower" is in numbers.
    #[serde(default)]
    #[schemars(description = text("accept.reason"))]
    pub reason: Option<String>,
}

// A [`RuleId`] with the texts of this harness.
#[derive(JsonSchema)]
#[schemars(deny_unknown_fields)]
#[allow(dead_code)]
struct AcceptedRule {
    #[schemars(description = text("rule.name"))]
    name: String,
    #[schemars(description = text("rule.number"))]
    number: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WriteNotesArguments {
    #[schemars(description = text("write_notes.name"))]
    pub name: String,
    #[schemars(description = text("write_notes.text"))]
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReadNotesArguments {
    #[serde(default)]
    #[schemars(description = text("read_notes.name"))]
    pub name: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReadAllNotesArguments {
    #[serde(default)]
    #[schemars(description = text("read_all_notes.agent"))]
    pub agent: Option<String>,
    #[serde(default)]
    #[schemars(description = text("read_all_notes.name"))]
    pub name: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AskOrchestratorArguments {
    #[schemars(description = text("ask_orchestrator.about"))]
    pub about: AskAbout,
    #[serde(default)]
    #[schemars(description = text("ask_orchestrator.submission"))]
    pub submission: Option<u64>,
    #[schemars(description = text("ask_orchestrator.text"))]
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AskAbout {
    RefusedIdea,
    AreaTooLarge,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReportArguments {
    #[schemars(description = text("report_problem.kind"))]
    pub kind: ReportKind,
    #[schemars(description = text("report_problem.text"))]
    pub text: String,
}

/// As [`super::ProblemKind`]. In this harness, there is no entry to give up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReportKind {
    Specification,
    RuleFormat,
    Harness,
    // How the work is divided into areas (Q470).
    Areas,
    General,
}

/// What an agent sees of the state of its submission.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubmissionState {
    BeingChecked,
    WaitsForOrchestrator,
    /// At least one of its rules is not cheaper with the accepted rules, or nobody knows.
    /// Nothing is proved.
    NotWorthwhileYet,
    WaitsForProof,
    BeingProved,
    /// Only if the optimization measures nothing, or if the submission waited before because of
    /// its costs.
    Proved,
    WaitsForMeasurement,
    BeingMeasured,
    Measured,
    NotMeasured,
    Refused,
    /// The compiler uses its rules.
    Accepted,
}

impl SubmissionState {
    /// Whether nothing changes it any more without the agent.
    pub fn is_end(self) -> bool {
        matches!(
            self,
            Self::NotWorthwhileYet
                | Self::Proved
                | Self::Measured
                | Self::NotMeasured
                | Self::Refused
                | Self::Accepted
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ListedSubmissions {
    pub submissions: Vec<SubmissionLine>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SubmissionLine {
    pub submission: u64,
    pub note: String,
    /// The names of the new ones.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<String>,
    pub state: SubmissionState,
    /// See [`SubmissionDetails::question`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub question: Option<&'static str>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SubmissionDetails {
    pub submission: u64,
    pub state: SubmissionState,
    /// If it waits for the orchestrator, but none works any more.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub question: Option<&'static str>,
    /// Why it is refused, or empty.
    pub refused: Vec<String>,
    /// Why it is not worthwhile yet, for each such rule.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub not_worthwhile: Vec<String>,
    /// New rules that the compiler can never use with the rules of now and this submission. This
    /// refuses nothing, and the warning goes away when another rule helps.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<Warning>,
    /// Why it is not measured, although it is proved.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub not_measured: Option<&'static str>,
    /// Then also the programs with a wrong result.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub failed: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub measured: Option<MeasuredChange>,
    /// A [`super::RuleResult`] for each rule that has one.
    pub results: Value,
    /// The cycles and the size of each new rule, by its name.
    pub costs: Vec<RuleCost>,
    pub not_checked: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RuleCost {
    pub rule: String,
    pub cost: String,
}

/// All programs with the submission, compared with the accepted rules. The failures come
/// first, so that nobody misses them.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MeasuredChange {
    pub failed: Vec<String>,
    /// New divided by old, over groups of programs.
    pub totals: Vec<Means>,
    pub groups: Vec<Means>,
    /// Those where a number changed, and those that failed.
    pub programs: Vec<MeasuredProgram>,
    /// The names of all others, by their group (Q528).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub unchanged_programs: BTreeMap<String, Vec<String>>,
    #[serde(rename = "changed_files_at_O2")]
    pub changed_files_at_o2: ChangedCount,
    #[serde(rename = "changed_files_at_Os")]
    pub changed_files_at_os: ChangedCount,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changed_shares: Option<ChangedShares>,
    pub notes: Vec<&'static str>,
}

/// The rules whose share of the cycles changed most, if the programs get slower. No code, and
/// no name of a program.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ChangedShares {
    pub note: &'static str,
    /// The note says so if there is none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<String>,
}

/// New divided by old, or `null` if a program failed. The first two numbers count most.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Means {
    pub of: String,
    #[serde(rename = "cycles_at_O2")]
    pub cycles_at_o2: Option<f64>,
    #[serde(rename = "bytes_at_Os")]
    pub bytes_at_os: Option<f64>,
    #[serde(rename = "cycles_at_Os")]
    pub cycles_at_os: Option<f64>,
    #[serde(rename = "bytes_at_O2")]
    pub bytes_at_o2: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MeasuredProgram {
    pub program: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(rename = "cycles_at_O2")]
    pub cycles_at_o2: OldNew,
    #[serde(rename = "bytes_at_Os")]
    pub bytes_at_os: OldNew,
    #[serde(rename = "cycles_at_Os")]
    pub cycles_at_os: OldNew,
    #[serde(rename = "bytes_at_O2")]
    pub bytes_at_o2: OldNew,
}

/// With the accepted rules, and with the submission. `null` if the program failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct OldNew(pub Option<u64>, pub Option<u64>);

impl MeasuredProgram {
    pub(crate) fn is_unchanged(&self) -> bool {
        let numbers = [
            self.cycles_at_o2,
            self.bytes_at_os,
            self.cycles_at_os,
            self.bytes_at_o2,
        ];
        numbers
            .iter()
            .all(|OldNew(old, new)| old.is_some() && old == new)
    }
}

/// How many compiled programs are different with the submission.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct ChangedCount {
    pub changed: usize,
    pub of: usize,
    pub in_groups: usize,
}

/// With all that the agent submitted.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct WholeSubmission {
    #[serde(flatten)]
    pub details: SubmissionDetails,
    pub rules: String,
    /// The steps for them. Whoever may not see them only sees that there were some.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proofs: Option<String>,
    /// As they were when it was submitted.
    pub replaces: Vec<CurrentRule>,
    /// The same.
    pub note: Note,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub name: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ListedAreas {
    /// The entries of this agent.
    pub yours: Vec<String>,
    /// Of all areas, also this one.
    pub all: BTreeSet<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pattern_is_in: Option<PatternIsIn>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PatternIsIn {
    YourArea,
    AnotherArea,
    NoArea,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ListedRules {
    pub rules: Vec<ListedRule>,
    /// How many come after these, and are not shown because the answer would be too long.
    pub left_out: usize,
    pub note: String,
    /// Only those that fit what was asked for, and not again in a later part of the list.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub removed_before_the_agents: Option<RemovedAtStart>,
}

/// The rules of the start that the tool removed by itself (Q644). It names no program.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RemovedAtStart {
    /// In the order in which they were removed.
    pub operations: Vec<RemovedRules>,
    /// How many are not shown because the answer would be too long.
    #[serde(skip_serializing_if = "is_0")]
    pub left_out: usize,
    pub note: &'static str,
}

fn is_0(count: &usize) -> bool {
    *count == 0
}

/// All rules for one operation. The means are about the programs without them, divided by those
/// with them, at the moment when they were removed.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RemovedRules {
    pub operation: String,
    pub rules: Vec<String>,
    #[serde(rename = "cycles_at_O2")]
    pub cycles_at_o2: Option<f64>,
    #[serde(rename = "bytes_at_Os")]
    pub bytes_at_os: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ListedRule {
    #[serde(flatten)]
    pub rule: CurrentRule,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost: Option<String>,
    /// Of the cycles of the benchmark. Only if the optimization shows this, and if anything is
    /// known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub share: Option<String>,
    /// In how many places the compiler uses it. Only together with the share.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uses: Option<String>,
    /// Not for the orchestrator.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_in: Option<PatternIsIn>,
}

/// The shares of the accepted rules. It names no program and no group.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TimeShares {
    /// Which rules the numbers belong to, or why there are none.
    pub measured: String,
    /// A line for each rule, the largest share first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<String>,
    /// How many come after these, and are not shown because the answer would be too long.
    pub left_out: usize,
    /// What belongs to none of these rules, and what overlaps with them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub others: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// What is spent now at places where a pattern fits. It names no program and no group.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PatternCycles {
    /// Which rules the numbers belong to, or why there are none.
    pub measured: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub share: Option<String>,
    /// The part of it that calculates only what something else needs too. Missing if there is
    /// none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub needed_elsewhere: Option<String>,
    /// What the share means.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<&'static str>,
}

/// The names of the notes of an agent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ListedNotes {
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AllNotes {
    pub notes: Vec<NoteOf>,
    /// How many are not shown, because the answer would be too long.
    pub left_out: usize,
}

/// A note of any agent, only for the orchestrator.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct NoteOf {
    pub agent: String,
    /// The area of the agent.
    pub area: String,
    pub name: String,
    /// Not in a list.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// What became of an `accept`.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Accepted {
    pub submission: u64,
    pub is_accepted: bool,
    /// Why it is not accepted, or not yet, or why it is although no program notices it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// The new rules, as `replaces` needs them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<RuleId>,
    /// Those with more cycles at `-O2`, although the mean is not worse.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub slower_programs: Vec<SlowerProgram>,
    /// The result that decided it, if the agent may not know it yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub measured: Option<MeasuredChange>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub not_checked: Option<&'static str>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SlowerProgram {
    pub program: String,
    #[serde(rename = "cycles_at_O2")]
    pub cycles_at_o2: OldNew,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Done {
    pub is_done: bool,
}

/// An answer, and what else is new for the agent.
#[derive(Clone, Debug, Serialize)]
pub struct WithNews {
    /// The [`super::Answer`], which is always an object.
    #[serde(flatten)]
    pub answer: Value,
    pub news: Vec<String>,
}
