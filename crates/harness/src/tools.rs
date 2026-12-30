//! The questions and answers of the tools that an agent has. [`crate::Run::call`]
//! answers them.
//!
//! Everything in an answer is for the agent. So the times of proofs are only in the
//! log, see [`crate::log::Proof`].
use rules::work_list::{Entry, Section, State, Warning};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::proved::NotProved;

/// A call of a tool. `search_sequence` and `compile` are not built yet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tool", content = "arguments", rename_all = "snake_case")]
pub enum Call {
    WorkList(WorkListArguments),
    FindInstructions(FindInstructionsArguments),
    Check(CheckArguments),
    SubmitRule(SubmitRuleArguments),
    RemoveRule(RemoveRuleArguments),
    ReportProblem(ReportProblemArguments),
}

impl Call {
    /// Reads a call from the name of the tool and its arguments.
    pub fn read(tool: &str, arguments: &Value) -> Result<Self, String> {
        let call = json!({ "tool": tool, "arguments": arguments });
        serde_json::from_value(call).map_err(|error| error.to_string())
    }

    /// Whether it asks for a change of the rules.
    pub fn is_change(&self) -> bool {
        matches!(self, Self::SubmitRule(_) | Self::RemoveRule(_))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkListArguments {
    /// Only this part of the list.
    #[serde(default)]
    pub section: Option<Section>,
    /// Everything about one entry, by its name.
    #[serde(default)]
    pub entry: Option<String>,
}

/// An instruction must fit everything that is given.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FindInstructionsArguments {
    /// A part of the name, in upper or lower case.
    #[serde(default)]
    pub name: Option<String>,
    /// Something that it calculates, as in the answers, such as `+`, `>>`, `rotr`,
    /// `load8`, `store32` or `jump`. Calculations of addresses do not count.
    #[serde(default)]
    pub operation: Option<String>,
    /// The kinds of all its operands, in any order.
    #[serde(default)]
    pub operands: Option<Vec<OperandType>>,
    /// Registers or flags that it changes and that are not operands, by name.
    #[serde(default)]
    pub changes: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckArguments {
    /// One or more rules, as in a rule file.
    pub rules: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubmitRuleArguments {
    /// One or more rules that belong together, as in a rule file. All of them are
    /// added, or none.
    pub rules: String,
    /// Every rule that they replace.
    #[serde(default)]
    pub replaces: Vec<RuleId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RemoveRuleArguments {
    pub rule: RuleId,
}

/// Exactly one rule of the run. If somebody changes it, the new one has another number.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleId {
    pub name: String,
    /// `work_list` shows it for each rule of an entry.
    pub number: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReportProblemArguments {
    pub kind: ProblemKind,
    /// The entry that it is about. Giving up needs one.
    #[serde(default)]
    pub entry: Option<String>,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProblemKind {
    /// The meaning of an instruction looks wrong.
    Specification,
    /// A rule that is needed cannot be written.
    RuleFormat,
    /// A tool fails, or its answer is confusing.
    Harness,
    /// Missing information, unclear instructions, or an idea.
    General,
    /// The agent cannot solve an entry.
    GivingUp,
}

/// The answer of a tool.
#[derive(Clone, Debug, Serialize)]
#[serde(untagged)]
pub enum Answer {
    WorkList(Overview),
    Entry(Box<EntryDetails>),
    Instructions(FoundInstructions),
    Check(Checked),
    /// Of `submit_rule` and `remove_rule`.
    Change(Changed),
    Report(Reported),
}

/// What is missing.
#[derive(Clone, Debug, Serialize)]
pub struct Overview {
    /// The entries of this agent.
    pub yours: Vec<String>,
    /// How many entries are covered, and how many there are.
    pub covered: usize,
    pub all: usize,
    /// All entries that are not covered.
    pub missing: Vec<Entry>,
    pub warnings: Vec<Warning>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FoundInstructions {
    /// What the words and signs of the effects mean.
    pub notation: &'static str,
    /// The first ones, those that rules can use before the others.
    pub instructions: Vec<InstructionDetails>,
    /// Only the names of all others.
    pub others: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct InstructionDetails {
    pub name: String,
    pub is_usable: bool,
    /// Why no rule can use it, or what a rule must take care of.
    pub note: Option<String>,
    pub operands: Vec<String>,
    /// All of them happen at the same time.
    pub effects: Vec<String>,
    /// What the effects do not say.
    pub missing: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct EntryDetails {
    pub entry: Entry,
    /// The current rules for it.
    pub rules: Vec<CurrentRule>,
    /// The earlier submissions for it, of all agents.
    pub attempts: Vec<Attempt>,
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
    /// The answer. Nothing if it is still being checked, or if the tool stopped in the
    /// middle.
    pub answer: Option<Result<Value, String>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Checked {
    pub rules: Vec<RuleResult>,
    /// What this tool cannot do yet, so that no agent expects it.
    pub not_checked: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RuleResult {
    pub name: String,
    pub is_proved: bool,
    /// Why it is not proved.
    pub problem: Option<NotProved>,
    /// What the agent may know about the proof, besides.
    pub note: Option<&'static str>,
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
    /// The new rules that are only for entries of other agents. They were needed.
    pub for_others: Vec<ForOthers>,
    /// New warnings about rules, such as one that is never used.
    pub warnings: Vec<Warning>,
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
