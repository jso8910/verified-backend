//! The questions and answers of the tools that an agent has. [`crate::Run::call`]
//! answers them.
//!
//! Everything in an answer is for the agent. So the times of proofs are only in the
//! log, see [`crate::log::Proof`].
use std::collections::BTreeMap;

use rules::work_list::{Entry, Section, State, grouped};
use schemars::{JsonSchema, generate::SchemaSettings};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{costs::Cost, proved::NotProved, texts};

/// A call of a tool. `search_sequence` is not built yet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tool", content = "arguments", rename_all = "snake_case")]
pub enum Call {
    WorkList(WorkListArguments),
    FindInstructions(FindInstructionsArguments),
    Check(CheckArguments),
    Compile(CompileArguments),
    SubmitRule(SubmitRuleArguments),
    RemoveRule(RemoveRuleArguments),
    ReportProblem(ReportProblemArguments),
    // Only the optimization harness has these. The name of the tool can be another one.
    Submissions(SubmissionsArguments),
    ListAreas(ListAreasArguments),
    ListRules(ListRulesArguments),
    ListAllRules(ListAllRulesArguments),
    TimeShares(TimeSharesArguments),
    PatternCycles(PatternCyclesArguments),
    SubmitChange(SubmitChangeArguments),
    Accept(AcceptArguments),
    WriteNotes(WriteNotesArguments),
    ReadNotes(ReadNotesArguments),
    ReadAllNotes(ReadAllNotesArguments),
    AskOrchestrator(AskOrchestratorArguments),
    Report(ReportArguments),
    // Of the orchestrator, and some of them of the agent that writes the final report.
    Overview(OverviewArguments),
    StartAgent(StartAgentArguments),
    WaitForNews(WaitForNewsArguments),
    ChangeAreas(ChangeAreasArguments),
    Decide(DecideArguments),
    EndRound(EndRoundArguments),
    EndRun(EndRunArguments),
    WriteReport(WriteReportArguments),
}

/// A tool of a harness: what an LLM sees of it, and how to read a call of it. Two harnesses can
/// have different tools with the same name.
#[derive(Clone, Copy)]
pub struct Tool {
    pub name: &'static str,
    description: fn() -> &'static str,
    arguments: fn() -> Value,
    read: fn(&Value) -> serde_json::Result<Call>,
}

/// Reads a call from the name of one of these tools and its arguments.
pub fn read(tools: &[Tool], tool: &str, arguments: &Value) -> Result<Call, String> {
    let found = tools.iter().find(|one| one.name == tool);
    let found = found.ok_or_else(|| unknown(tools, tool))?;
    let call = (found.read)(arguments).map_err(|error| error.to_string())?;
    match &call {
        Call::Check(arguments) if arguments.rules.is_some() == arguments.run.is_some() => {
            Err(CheckArguments::NOT_ONE.into())
        }
        _ => Ok(call),
    }
}

/// The error for a call of something else than these tools.
pub(crate) fn unknown(tools: &[Tool], tool: &str) -> String {
    let names: Vec<_> = tools
        .iter()
        .map(|tool| format!("`{}`", tool.name))
        .collect();
    let names = names.join(", ");
    format!("unknown variant `{tool}`, expected one of {names}")
}

impl Call {
    /// The name of the tool, as in [`Tool::name`].
    pub fn tool(&self) -> &'static str {
        match self {
            Self::WorkList(_) => "work_list",
            Self::FindInstructions(_) => "find_instructions",
            Self::Check(_) => "check",
            Self::Compile(_) => "compile",
            Self::SubmitRule(_) => "submit_rule",
            Self::RemoveRule(_) => "remove_rule",
            Self::ReportProblem(_) | Self::Report(_) => "report_problem",
            Self::Submissions(_) => "work_list",
            Self::ListAreas(_) => "list_areas",
            Self::ListRules(_) | Self::ListAllRules(_) => "list_rules",
            Self::TimeShares(_) => "time_shares",
            Self::PatternCycles(_) => "pattern_cycles",
            Self::SubmitChange(_) => "submit_change",
            Self::Accept(_) => "accept",
            Self::WriteNotes(_) => "write_notes",
            Self::ReadNotes(_) | Self::ReadAllNotes(_) => "read_notes",
            Self::AskOrchestrator(_) => "ask_orchestrator",
            Self::Overview(_) => "overview",
            Self::StartAgent(_) => "start_agent",
            Self::WaitForNews(_) => "wait_for_news",
            Self::ChangeAreas(_) => "change_areas",
            Self::Decide(_) => "decide",
            Self::EndRound(_) => "end_round",
            Self::EndRun(_) => "end_run",
            Self::WriteReport(_) => "write_report",
        }
    }

    /// Whether it asks for a change of the rules.
    pub fn is_change(&self) -> bool {
        is_change(self.tool())
    }

    /// Whether it divides the work, or ends it.
    pub(crate) fn leads(&self) -> bool {
        matches!(
            self,
            Self::StartAgent(_)
                | Self::ChangeAreas(_)
                | Self::Decide(_)
                | Self::EndRound(_)
                | Self::EndRun(_)
                | Self::WriteReport(_)
        )
    }
}

/// The same for the name of a tool, also if nobody can read its arguments.
pub fn is_change(tool: &str) -> bool {
    matches!(
        tool,
        "submit_rule" | "remove_rule" | "submit_change" | "accept"
    )
}

/// What an LLM gets to know about a tool. The comments of its arguments are for the LLM,
/// too.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Description {
    pub name: &'static str,
    pub description: &'static str,
    /// A JSON schema.
    pub arguments: Value,
}

/// Without the name and the comment of the type, which are for people who read the code.
fn schema<Arguments: JsonSchema>() -> Value {
    let mut settings = SchemaSettings::draft2020_12();
    settings.inline_subschemas = true;
    settings.meta_schema = None;
    let schema = settings
        .into_generator()
        .into_root_schema_for::<Arguments>();
    let mut arguments = Value::from(schema);
    if let Some(arguments) = arguments.as_object_mut() {
        arguments.remove("title");
        arguments.remove("description");
        // Left out for a tool without arguments, but then not every client may read it.
        arguments.entry("properties").or_insert_with(|| json!({}));
    }
    arguments
}

/// A [`Tool`] whose calls are this kind of [`Call`].
macro_rules! tool {
    ($call:ident($arguments:ty), $name:expr, $description:expr $(,)?) => {
        Tool {
            name: $name,
            description: || $description,
            arguments: schema::<$arguments>,
            read: |arguments| <$arguments>::deserialize(arguments).map(Call::$call),
        }
    };
}

mod optimization;
pub use optimization::*;

/// What an LLM gets to know about these tools.
pub fn describe(tools: &[Tool]) -> Vec<Description> {
    let describe = |tool: &Tool| Description {
        name: tool.name,
        description: (tool.description)(),
        arguments: (tool.arguments)(),
    };
    tools.iter().map(describe).collect()
}

/// The tools of an agent of the selection harness.
pub fn descriptions() -> Vec<Description> {
    describe(SELECTION)
}

const FIND_INSTRUCTIONS: Tool = tool!(
    FindInstructions(FindInstructionsArguments),
    "find_instructions",
    texts::find_instructions("find_instructions"),
);

const CHECK: Tool = tool!(
    Check(CheckArguments),
    "check",
    "Give either `rules` or `run`. With `rules`, proves rules, or shows why they are \
     wrong, without adding them. For a wrong rule, you get values for which it fails. It \
     does not look at the other rules of the run. It also shows the cost of each `select` rule, \
     such as `5 (8 bytes)`: 5 cycles, and the size, with 4 bytes for each `pool(...)`. A proof can take minutes. With `run`, \
     runs instructions on values that you choose, and shows what each one reads and \
     changes. This is fast, but it proves nothing. It also runs what a rule may not do, \
     such as changing the stack pointer. Different names are always in different \
     registers. So it does not show what happens if the compiler puts two names in one \
     register. A proof covers this. Example: {\"run\": {\"instructions\": \"ADD rd=$dst \
     ra=$a rb=$b\", \"values\": {\"$a\": 5, \"$b\": \"0xff\"}}}",
);

const COMPILE: Tool = tool!(
    Compile(CompileArguments),
    "compile",
    include_str!("../../../prompts/selection/compile/tool.txt"),
);

/// The tools of the selection harness, in the order in which an agent needs them.
pub(crate) const SELECTION: &[Tool] = &[
    tool!(
        WorkList(WorkListArguments),
        "work_list",
        "Shows your entries, and everything that no rule covers yet. With `entry`, shows \
         that entry instead, with its current rules and all earlier submissions for it, also \
         those of other agents, with their answers. With `facts`, shows the facts for steps \
         of a proof instead. If `all_yours_are_covered` is true, \
         rules cover all of your entries.",
    ),
    FIND_INSTRUCTIONS,
    CHECK,
    COMPILE,
    tool!(
        SubmitRule(SubmitRuleArguments),
        "submit_rule",
        "Checks and proves rules, and then adds all of them, or none. If `is_done` is false, \
         nothing changed, and `refused` and the `problem` of each rule say why. Otherwise, \
         `entries` has every entry whose state changed. If `all_yours_are_covered` is true, \
         rules cover all of your entries. Refuses rules that are for none of your entries, unless one of your \
         rules needs them, and every change after which a covered entry would no longer be \
         covered. Shows the cost of each `select` rule, as `check` does. There is no need to call `check` with the same rules before. A proof can \
         take minutes.",
    ),
    tool!(
        RemoveRule(RemoveRuleArguments),
        "remove_rule",
        "Removes a rule for one of your entries. Refused if an entry would no longer be \
         covered. To exchange a rule, use `replaces` of `submit_rule` instead.",
    ),
    tool!(
        ReportProblem(ReportProblemArguments),
        "report_problem",
        "Tells the people who develop this tool about anything that gets in your way, also \
         small things, and about ideas. Or gives up an entry, with the kind `giving_up`, or \
         `too_many_values` if every rule for it needs more new values at once than a rule for \
         stack frames can have. A report changes nothing by \
         itself, and nobody answers it. So go on with your work, except for an entry that you \
         gave up.",
    ),
];

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkListArguments {
    /// Only this part of the list.
    #[serde(default)]
    pub section: Option<Section>,
    /// Everything about one entry, by its exact name, with the backticks that are in it.
    #[serde(default)]
    pub entry: Option<String>,
    /// If true, shows only the facts that the steps of a proof can use, whatever the other
    /// arguments say: the built-in ones, and those that were proved for your submissions and for
    /// earlier attempts at entries that you took over, the newest first.
    #[serde(default)]
    pub facts: bool,
}

/// An instruction must fit everything that is given.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FindInstructionsArguments {
    /// A part of the name, in upper or lower case.
    #[serde(default)]
    pub name: Option<String>,
    /// Something that it calculates: an operation of rules, such as `shl` or `mulhs`, or a
    /// word of the answers, such as `+`, `>>`, `load8` or `jump`. Calculations of addresses
    /// do not count.
    #[serde(default)]
    pub operation: Option<String>,
    /// The kinds of all its operands, in any order. For two registers, give `register`
    /// twice.
    #[serde(default)]
    pub operands: Option<Vec<OperandType>>,
    /// Registers or flags that it changes and that are not operands, by name.
    #[serde(default)]
    pub changes: Vec<String>,
    #[serde(default)]
    #[schemars(description = texts::find_instructions("find_instructions.after"))]
    pub after: Option<String>,
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum OperandType {
    Register,
    /// Several registers in one operand.
    RegisterSet,
    /// The distance to a target of a jump, or to data.
    Distance,
    Number,
    /// One of a few values with names, such as a condition.
    Choice,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CheckArguments {
    /// One or more rules to prove.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules: Option<String>,
    /// Instructions to run on given values.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<RunArguments>,
}

impl CheckArguments {
    /// The error for a call with both arguments, or with none.
    pub(crate) const NOT_ONE: &str = "give either `rules` or `run`";
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunArguments {
    /// One instruction on each line, written as in a rule. Only the last one can jump.
    pub instructions: String,
    /// The value of everything that the instructions need, by its name as in a pattern:
    /// `$a`, `#c`, `@s`, and registers and flags by their ABI name. `pc` is the address of
    /// the first instruction. The answer names what is missing.
    #[serde(default)]
    pub values: BTreeMap<String, GivenNumber>,
    /// Bytes in the order of their addresses, by the address of the first one, such as
    /// `"0x100": "78 56 34 12"`.
    #[serde(default)]
    pub memory: BTreeMap<String, String>,
}

/// A number, or a text such as `0xff`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(
    untagged,
    expecting = "a value must be a whole number, or a text such as \"0xff\""
)]
pub enum GivenNumber {
    Number(i64),
    Text(String),
}

impl GivenNumber {
    pub fn read(&self) -> Result<i64, String> {
        let text = match self {
            Self::Number(number) => return Ok(*number),
            Self::Text(text) => text,
        };
        let (sign, digits) = match text.strip_prefix('-') {
            Some(digits) => (-1, digits),
            None => (1, &**text),
        };
        let number = match digits.strip_prefix("0x") {
            Some(digits) => u32::from_str_radix(digits, 16),
            None => digits.parse(),
        };
        let is_plain = !digits.contains('+');
        match number {
            Ok(number) if is_plain => Ok(sign * i64::from(number)),
            _ => Err(format!(
                "`{text}` is no number with 32 bits, such as 10 or 0xff"
            )),
        }
    }
}

// The texts for agents are in `prompts/`, and not in comments.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CompileArguments {
    #[schemars(description = include_str!("../../../prompts/selection/compile/program.txt"))]
    pub program: String,
    #[serde(default)]
    #[schemars(description = include_str!("../../../prompts/selection/compile/level.txt"))]
    pub level: Level,
    #[serde(default)]
    #[schemars(description = include_str!("../../../prompts/selection/compile/function.txt"))]
    pub function: Option<String>,
    #[serde(default)]
    #[schemars(description = include_str!("../../../prompts/selection/compile/wait.txt"))]
    pub wait: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Level {
    #[default]
    #[serde(rename = "-O2")]
    Speed,
    #[serde(rename = "-Os")]
    Size,
}

impl Level {
    /// For Clang.
    pub fn option(self) -> &'static str {
        match self {
            Self::Speed => "-O2",
            Self::Size => "-Os",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SubmitRuleArguments {
    /// One or more rules that belong together. All of them are added, or none.
    pub rules: String,
    /// Every rule that they replace. A new rule can have the name of one of these, but not
    /// of any other rule.
    #[serde(default)]
    pub replaces: Vec<RuleId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(description = include_str!("../../../prompts/proofs-argument.txt"))]
    pub proofs: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RemoveRuleArguments {
    /// The rule to remove.
    pub rule: RuleId,
}

/// Exactly one rule of the run. If somebody changes it, the new one has another number.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RuleId {
    pub name: String,
    /// `work_list` shows it for each rule of an entry.
    pub number: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReportProblemArguments {
    /// What the report is about.
    pub kind: ProblemKind,
    /// The entry that it is about, by its exact name. Giving up needs one, also
    /// with `too_many_values`.
    #[serde(default)]
    pub entry: Option<String>,
    /// What is wrong, and what would help. For giving up, what you tried and why it
    /// cannot work.
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProblemKind {
    /// The meaning of an instruction looks wrong.
    Specification,
    /// A rule that is needed cannot be written.
    RuleFormat,
    /// A tool fails, or its answer is confusing.
    Harness,
    /// Missing information, unclear instructions, or an idea: anything that would make the
    /// work easier or faster, such as a missing filter, a missing tool or a clearer
    /// answer, even if nothing is broken.
    General,
    /// The agent cannot solve an entry, for any other reason than `too_many_values`.
    GivingUp,
    /// The agent gives up an entry, because every rule for it would need more new values at
    /// once than a rule for stack frames can have. Only for the section `frame`. The text
    /// has the best rule and its values.
    TooManyValues,
}

impl ProblemKind {
    /// Whether the agent stops working on the entry, which it must name then.
    pub fn gives_up(self) -> bool {
        matches!(self, Self::GivingUp | Self::TooManyValues)
    }
}

/// The answer of a tool.
#[derive(Clone, Debug, Serialize)]
#[serde(untagged)]
pub enum Answer {
    WorkList(Overview),
    Entry(Box<EntryDetails>),
    /// Of `work_list` with `facts`.
    Facts(FactList),
    Instructions(FoundInstructions),
    Check(Checked),
    /// Of `check` with `run`.
    Ran(Ran),
    Compiled(Compiled),
    /// Of `compile` with `function`.
    Function(FunctionAssembly),
    /// Of `compile`, if there is no compiler for the rules yet.
    Building(Building),
    /// Of `submit_rule` and `remove_rule`.
    Change(Changed),
    Report(Reported),
    // Only the optimization harness has these.
    Submissions(ListedSubmissions),
    Submission(Box<SubmissionDetails>),
    WholeSubmission(Box<WholeSubmission>),
    Areas(ListedAreas),
    Rules(ListedRules),
    TimeShares(TimeShares),
    PatternCycles(PatternCycles),
    Notes(ListedNotes),
    Note(Note),
    AllNotes(AllNotes),
    Accept(Box<Accepted>),
    Done(Done),
    NobodyAnswers(NobodyAnswers),
    RunOverview(Box<RunOverview>),
    LeaderNews(LeaderNews),
    RoundEnded(EndedRound),
    WithNews(Box<WithNews>),
}

/// What is missing.
#[derive(Clone, Debug, Serialize)]
pub struct Overview {
    /// The entries of this agent.
    pub yours: Vec<String>,
    /// Whether this agent has nothing more to cover.
    pub all_yours_are_covered: bool,
    /// How many entries are covered, and how many there are.
    pub covered: usize,
    pub all: usize,
    /// All entries that are not covered.
    pub missing: Vec<Entry>,
    /// One for all rules with the same reason.
    pub warnings: Vec<SharedWarning>,
}

/// The facts that an agent may see.
#[derive(Clone, Debug, Serialize)]
pub struct FactList {
    /// `use` can name them in every proof.
    pub built_in: Vec<BuiltInFact>,
    /// Each counts only in the block that it is written in.
    pub proved: Vec<ProvedFact>,
    /// How many are not shown, because the answer would be too long.
    pub left_out: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct BuiltInFact {
    pub name: &'static str,
    pub purpose: &'static str,
    /// As a block would state it.
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ProvedFact {
    /// The rule of the block that it was in.
    pub rule: String,
    pub text: String,
}

/// Something about a rule of the run that is no error.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleWarning {
    /// As `remove_rule` and `replaces` need it.
    pub rule: RuleId,
    pub text: String,
}

/// The same about one rule or several.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SharedWarning {
    pub rules: Vec<RuleId>,
    pub text: String,
}

impl SharedWarning {
    /// Joins those with the same text, in the order of the first ones. No rule is left out.
    pub(crate) fn join(warnings: Vec<RuleWarning>) -> Vec<Self> {
        let groups = grouped(warnings.into_iter().map(|one| (one.text, one.rule)));
        let join = |(text, rules): (String, Vec<_>)| Self {
            text: match rules.len() {
                1 => text,
                _ => format!("for each of these rules: {text}"),
            },
            rules,
        };
        groups.into_iter().map(join).collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FoundInstructions {
    /// If the effects have other words for the operation that was asked for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub words: Option<String>,
    /// What the words and signs of the effects mean, or what to do if nothing fits.
    pub notation: &'static str,
    /// Long conditions of these instructions, for which the effects only have a name.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub conditions: Vec<String>,
    /// The first ones, those that rules can use before the others.
    pub instructions: Vec<InstructionDetails>,
    /// Only the names of all others. They are never cut.
    pub others: Vec<String>,
    /// If there are others: how to see their meaning.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct InstructionDetails {
    pub name: String,
    pub is_usable: bool,
    /// Why no rule can use it, or what a rule must take care of.
    pub note: Option<String>,
    /// In cycles, as part of a rule.
    pub cost: Cost,
    pub operands: Vec<String>,
    /// All of them happen at the same time.
    pub effects: Vec<String>,
    /// What the effects do not say.
    pub missing: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct EntryDetails {
    pub entry: Entry,
    /// About all entries of this agent, not only this one.
    pub all_yours_are_covered: bool,
    /// The current rules for it.
    pub rules: Vec<CurrentRule>,
    /// The newest submissions for it, of all agents. One that is very long is left out.
    pub attempts: Vec<Attempt>,
    /// How many are not shown, because the answer would be too long.
    pub attempts_left_out: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CurrentRule {
    pub id: RuleId,
    pub text: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Attempt {
    pub rules: String,
    pub replaces: Vec<RuleId>,
    /// The steps, or that there are some that this agent cannot see.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proofs: Option<String>,
    /// The answer. Without this and an error, it is still being checked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answer: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Checked {
    pub rules: Vec<RuleResult>,
    /// What this tool cannot do yet, so that no agent expects it.
    pub not_checked: &'static str,
}

/// What instructions did. This is no proof, so it has nothing that a rule could be added
/// with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Ran {
    /// A line for each instruction that ran, and for the one where the run stopped.
    pub steps: Vec<String>,
}

/// A sample program with the rules of the run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Compiled {
    pub program: String,
    pub level: Level,
    /// The bytes of all instructions, with those of the library functions.
    pub size: usize,
    /// None if the program was stopped, like `instructions`.
    pub cycles: Option<u64>,
    /// How many instructions ran. None if the program was stopped.
    pub instructions: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stopped: Option<String>,
    /// The names of the rules that the compiler used, without those that only the library
    /// functions need.
    pub rules: Vec<String>,
    /// The functions of the program itself.
    pub functions: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FunctionAssembly {
    pub function: String,
    pub assembly: String,
    /// How many lines at the end are not shown, because the answer would be too long.
    pub lines_left_out: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Building {
    pub is_ready: bool,
    pub note: &'static str,
}

impl Building {
    /// A build has started, or goes on.
    pub fn new() -> Self {
        Self::with(include_str!(
            "../../../prompts/selection/compile/building.txt"
        ))
    }

    /// The last build failed, and another one has started.
    pub fn again() -> Self {
        Self::with(include_str!(
            "../../../prompts/selection/compile/building-again.txt"
        ))
    }

    /// No build of LLVM, but another call needs the compiler for longer.
    pub fn busy() -> Self {
        Self::with(include_str!("../../../prompts/selection/compile/busy.txt"))
    }

    fn with(note: &'static str) -> Self {
        let is_ready = false;
        Self { is_ready, note }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RuleResult {
    pub name: String,
    pub is_proved: bool,
    /// The cycles and the size of a `select` rule, such as `5 (8 bytes)`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost: Option<String>,
    /// Why it is not proved.
    pub problem: Option<NotProved>,
    /// What the agent may know about the proof, besides.
    pub note: Option<&'static str>,
    /// If random inputs tested the rule only near its own numbers: that, and that it is
    /// no error.
    pub random_inputs: Option<String>,
    /// If the compiler never puts the result of the proved rule in the stack pointer: why,
    /// and whether that is known or the solver had no answer in time.
    pub stack_pointer: Option<String>,
}

/// What a submission or a removal did.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Changed {
    /// Whether the rules changed. If not, nothing did.
    pub is_done: bool,
    /// Why not.
    pub refused: Vec<String>,
    /// What the prover says about each new rule, if it was asked. If random inputs show
    /// that rules are wrong, only those are here, because nothing was proved.
    pub rules: Vec<RuleResult>,
    /// The number of the new rules, to replace or remove them later.
    pub number: Option<u64>,
    /// The entries whose state changed.
    pub entries: Vec<EntryChange>,
    /// Whether this agent has nothing more to cover, also if nothing changed.
    pub all_yours_are_covered: bool,
    /// The new rules that are only for entries of other agents. They were needed.
    pub for_others: Vec<ForOthers>,
    /// New warnings about rules, such as one that is never used.
    pub warnings: Vec<RuleWarning>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct EntryChange {
    pub name: String,
    pub state: State,
    /// Why it is still open.
    pub problem: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ForOthers {
    pub rule: String,
    /// The entries that are covered now, and were not before.
    pub filled: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Reported {
    /// The number of the report in the log.
    pub number: u64,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// Claude Code cuts longer descriptions.
    const MOST_CHARACTERS: usize = 4096;

    /// Q598: nothing gets lost, and only the same text is joined.
    #[test]
    fn rules_with_the_same_reason_share_a_warning() {
        let id = |number| RuleId {
            name: format!("r{number}"),
            number,
        };
        let join = |warnings: &[(u64, &str)]| {
            let warnings = warnings.iter().map(|(number, text)| RuleWarning {
                rule: id(*number),
                text: text.to_string(),
            });
            SharedWarning::join(warnings.collect())
        };
        let shared = |numbers: &[u64], text: &str| SharedWarning {
            rules: numbers.iter().copied().map(id).collect(),
            text: text.into(),
        };
        assert_eq!(join(&[]), []);
        assert_eq!(join(&[(1, "why")]), [shared(&[1], "why")]);
        let different = [shared(&[1], "why"), shared(&[2], "other")];
        assert_eq!(join(&[(1, "why"), (2, "other")]), different);
        // Also if another one is between them.
        let both = shared(&[1, 3], "for each of these rules: why");
        let all = join(&[(1, "why"), (2, "other"), (3, "why")]);
        assert_eq!(all, [both, shared(&[2], "other")]);
    }

    /// Every kind has a description, and two of them need an entry.
    #[test]
    fn describes_every_kind_of_report() {
        let tools = descriptions();
        let report = tools.last().unwrap();
        let kinds = report.arguments["properties"]["kind"]["oneOf"].as_array();
        let kinds: Vec<ProblemKind> = kinds
            .unwrap()
            .iter()
            .map(|kind| {
                assert!(kind["description"].is_string(), "{kind}");
                serde_json::from_value(kind["const"].clone()).unwrap()
            })
            .collect();
        assert_eq!(kinds.len(), 6);
        for kind in kinds {
            let name = json!(kind);
            let name = name.as_str().unwrap();
            let is_named = report.description.contains(&format!("`{name}`"));
            assert_eq!(kind.gives_up(), is_named, "{name}");
        }
    }

    #[test]
    fn describes_every_tool() {
        let error = read(SELECTION, "nothing", &json!({})).unwrap_err();
        for tool in SELECTION {
            assert!(error.contains(&format!("`{}`", tool.name)), "{error}");
        }
        let all = [SELECTION, AGENT, ORCHESTRATOR, REPORTER].map(describe);
        for tool in all.iter().flatten() {
            assert!(tool.description.len() < MOST_CHARACTERS, "{}", tool.name);
            assert_eq!(tool.arguments["type"], "object", "{}", tool.name);
            assert_eq!(
                tool.arguments["additionalProperties"], false,
                "{}",
                tool.name
            );
            for (name, argument) in tool.arguments["properties"].as_object().unwrap() {
                let is_clear = argument.get("description").is_some();
                assert!(is_clear, "{}: {name} has no description", tool.name);
            }
        }
    }
}
