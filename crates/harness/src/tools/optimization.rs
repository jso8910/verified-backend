//! The tools of the optimization harness, with the arguments and answers that only it has. The
//! texts are in `prompts/optimization/tools.md`.
use std::collections::BTreeSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{CHECK, COMPILE, Call, CurrentRule, FIND_INSTRUCTIONS, RuleId, Tool, schema};
use crate::texts::tool as text;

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
    tool!(
        Report(ReportArguments),
        "report_problem",
        text("report_problem")
    ),
];

/// Those of the orchestrator that only look at something. The others start agents or answer
/// questions, and whoever starts the agents has them.
pub const ORCHESTRATOR: &[Tool] = &[
    tool!(
        ListAllRules(ListAllRulesArguments),
        "list_rules",
        text("list_rules.orchestrator")
    ),
    tool!(
        ReadAllNotes(ReadAllNotesArguments),
        "read_notes",
        text("read_all_notes")
    ),
];

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SubmissionsArguments {
    #[serde(default)]
    #[schemars(description = text("work_list.submission"))]
    pub submission: Option<u64>,
    #[serde(default)]
    #[schemars(description = text("work_list.wait"))]
    pub wait: bool,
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
    #[schemars(description = text("list_rules.others"))]
    pub others: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListAllRulesArguments {
    #[serde(default)]
    #[schemars(description = text("list_rules.pattern"))]
    pub pattern: Option<String>,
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
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AcceptArguments {
    #[schemars(description = text("accept.submission"))]
    pub submission: u64,
}

/// A [`RuleId`] with the texts of this harness.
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
    General,
}

/// What an agent sees of the state of its submission.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubmissionState {
    BeingChecked,
    WaitsForOrchestrator,
    WaitsForProof,
    BeingProved,
    /// Only if the optimization measures nothing.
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
            Self::Proved | Self::Measured | Self::NotMeasured | Self::Refused | Self::Accepted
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
    pub state: SubmissionState,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SubmissionDetails {
    pub submission: u64,
    pub state: SubmissionState,
    /// Why it is refused, or empty.
    pub refused: Vec<String>,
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
    pub programs: Vec<MeasuredProgram>,
    #[serde(rename = "changed_files_at_O2")]
    pub changed_files_at_o2: ChangedCount,
    #[serde(rename = "changed_files_at_Os")]
    pub changed_files_at_os: ChangedCount,
    pub notes: Vec<&'static str>,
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ListedRules {
    pub rules: Vec<ListedRule>,
    /// How many are not shown, because the answer would be too long.
    pub left_out: usize,
    pub note: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ListedRule {
    #[serde(flatten)]
    pub rule: CurrentRule,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost: Option<String>,
    /// Not for the orchestrator.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_in: Option<PatternIsIn>,
}

/// The names of the notes of an agent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ListedNotes {
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AllNotes {
    pub notes: Vec<NoteOf>,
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
    /// Why it is not accepted, or not yet.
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
