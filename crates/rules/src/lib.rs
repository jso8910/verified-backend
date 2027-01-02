//! Rules that turn operations into instructions of one target.
//!
//! An LLM will write these, and later a prover checks them. Until then the
//! rules are stand-ins: [`test`] runs each one on random inputs, which finds
//! mistakes but proves nothing. `docs/rules.md` describes the file format.
pub mod cases;
mod check;
pub mod choices;
pub mod compiler;
pub mod cost;
pub mod fits;
pub mod frame_values;
pub mod idiom;
mod names;
pub mod number;
pub mod operation;
pub mod outline;
mod parse;
mod paths;
pub mod pseudo;
pub mod registers;
pub mod select;
pub mod sequence;
pub mod stack_pointer;
pub mod steps;
pub mod test;
mod text;
pub mod tree;
pub mod work_list;

pub use check::{
    Refusals, check, label_of, name as register_name, pool_address, refusal, unusable,
};

use isa_spec::isa_specification::ArchitecturalRegister;
use model::TargetModel;

use crate::{
    number::Number, operation::Operation, paths::Failure, stack_pointer::StackPointer,
    work_list::NoList,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleSet {
    /// In the order of the file.
    pub rules: Vec<Rule>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    pub name: String,
    pub pattern: Node,
    /// A fixed register that receives the pattern's value.
    pub into: Option<ArchitecturalRegister>,
    /// The rule applies only if this is not 0.
    pub condition: Option<Number>,
    pub action: Action,
    /// Whether the compiler may put the result `$dst` in the stack pointer. Only
    /// the prover answers this, now or in a stored proof. While nobody has asked, the
    /// generator refuses the rule.
    pub moves_sp: Option<StackPointer>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Instructions to run in order.
    Select(Vec<Step>),
    /// Other operations, which need rules of their own.
    Rewrite(Node),
    /// Better operations for a pattern that has instructions of its own. It applies before
    /// the others, which must cover everything without it: see [`refuse_combines`].
    Combine(Node),
}

impl Action {
    /// The word before the name of the rule.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Select(_) => "select",
            Self::Rewrite(_) => "rewrite",
            Self::Combine(_) => "combine",
        }
    }
}

/// An operation and its operands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Node {
    Operation(Operation, Vec<Node>),
    /// `$a`, a value in any register that the instructions can name.
    Register(String),
    /// A register by its name in the ABI, such as `sp`.
    Fixed(ArchitecturalRegister),
    /// `#c`, a 32-bit constant.
    Constant(String),
    /// In a pattern, a constant with this value. A rewrite can calculate it.
    Number(Number),
    /// `@s`, the address of a symbol.
    Symbol(String),
    /// `@l`, the second operand of a branch.
    Label(String),
}

/// One instruction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    /// Index in the model's `syntax.forms`.
    pub form: usize,
    /// In the order of the form's operands.
    pub operands: Vec<Operand>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Operand {
    /// The value that the instruction reads, and the one that it leaves in the
    /// same register: `$a`, or `$a -> $dst` for both. At least one is present.
    Register {
        input: Option<Place>,
        output: Option<Place>,
    },
    /// The operand's value, modulo 2^32.
    Number(Number),
    /// The name that is written as this number, for an operand with names. ARM's
    /// shift distances are such names.
    Named(Number),
    /// `@s`, a symbol or label. `reloc("%hi", @s)` asks for the part that a
    /// relocation with this operator stores.
    Symbol {
        operator: Option<String>,
        symbol: String,
    },
    /// `pool(c)`: a PC-relative operand that points to a word near the code,
    /// which holds this value.
    Pool(PoolValue),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PoolValue {
    Number(Number),
    Symbol(String),
}

/// Where an instruction finds or leaves a value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    /// `$a` from the pattern, `$dst` for the result, or another name for a value
    /// between two instructions.
    Virtual(String),
    Fixed(ArchitecturalRegister),
}

impl Operand {
    /// Where the register operand of an instruction is. If it is read and
    /// written, its old value is copied there first.
    pub fn register(&self) -> Option<&Place> {
        match self {
            Self::Register { input, output } => output.as_ref().or(input.as_ref()),
            _ => None,
        }
    }
}

/// The values of a rule that can be in any register, as the compiler numbers them.
pub struct Slots {
    /// The pattern's registers, then the result, then the values in between.
    pub names: Vec<String>,
    /// How many are registers of the pattern.
    pub inputs: usize,
    /// None if the result has a fixed register, or if there is none.
    pub result: Option<usize>,
}

impl Slots {
    pub fn index(&self, name: &str) -> usize {
        let index = self.names.iter().position(|slot| slot == name);
        index.expect("the names in rules are checked")
    }
}

/// The name of the place for a pattern's value.
pub const RESULT: &str = "dst";

impl Rule {
    /// Where the pattern's value goes, if it has one.
    pub fn result(&self) -> Place {
        match self.into {
            Some(register) => Place::Fixed(register),
            None => Place::Virtual(RESULT.into()),
        }
    }

    /// [`Self::moves_sp`], for those that need the answer.
    pub fn may_move_sp(&self) -> Result<bool, String> {
        let name = &self.name;
        let known = self.moves_sp.ok_or_else(|| {
            format!("the prover has not said whether `{name}` may move the stack pointer")
        })?;
        Ok(known == StackPointer::May)
    }
}

/// An error with the names of all `combine` rules, if there are some. For everything that
/// is about selecting instructions, or takes no such rules. Without this, they would count
/// there as rules that have no instructions and cost nothing.
pub fn refuse_combines<'r>(rules: impl IntoIterator<Item = &'r Rule>) -> Result<(), String> {
    let combines = rules.into_iter().filter(|rule| rule.is_combine());
    let names: Vec<_> = combines.map(|rule| &*rule.name).collect();
    match names[..] {
        [] => Ok(()),
        _ => Err(format!(
            "`combine` rules are not allowed here: {}",
            names.join(", ")
        )),
    }
}

impl RuleSet {
    /// The rules that select instructions, and the `combine` rules. Only for those that use
    /// the `combine` rules or name them, so that nobody thinks that they have an effect. All
    /// others use [`refuse_combines`].
    pub fn split_combines(self) -> (Self, Vec<Rule>) {
        let (combines, rules) = self.rules.into_iter().partition(Rule::is_combine);
        (Self { rules }, combines)
    }

    /// Reads a rule file. An error names the line.
    pub fn parse(model: &TargetModel, text: &str) -> Result<Self, String> {
        let rules = Self::parse_with_lines(model, text).map_err(String::from)?;
        Ok(Self {
            rules: rules.into_iter().map(|(_, rule)| rule).collect(),
        })
    }

    /// Reads a rule file, and returns each rule with its own part of the text.
    /// Comments after a rule are left out. The error tells a rule that nobody can use from
    /// a question about the target without an answer.
    pub fn split(model: &TargetModel, text: &str) -> Result<Vec<(String, Rule)>, NoList> {
        let rules = Self::parse_with_lines(model, text)?;
        let lines: Vec<_> = text.lines().collect();
        let starts: Vec<_> = rules.iter().map(|(line, _)| line - 1).collect();
        let ends = starts.iter().copied().skip(1).chain([lines.len()]);
        let parts = starts.iter().zip(ends).map(|(start, end)| {
            let is_code = |line: &&str| !line.trim().is_empty() && !line.trim().starts_with(';');
            let part = &lines[*start..end];
            let last = part.iter().rposition(is_code).expect("it has a header");
            part[..=last].join("\n")
        });
        Ok(parts.zip(rules.into_iter().map(|(_, rule)| rule)).collect())
    }

    /// Each rule with the line where it starts, counted from 1.
    fn parse_with_lines(model: &TargetModel, text: &str) -> Result<Vec<(usize, Rule)>, NoList> {
        let mut rules: Vec<(usize, Rule)> = vec![];
        for (line, rule) in parse::rules(model, text).map_err(NoList::Refused)? {
            let explain = |error| format!("line {line}: {}: {error}", rule.name);
            match refusal(model, &rule) {
                Ok(None) => {}
                Ok(Some(reason)) => return Err(NoList::Refused(explain(reason))),
                Err(error) => return Err(Failure::about_target(explain(error)).into()),
            }
            if rules.iter().any(|(_, other)| other.name == rule.name) {
                let error = format!("line {line}: two rules are named {}", rule.name);
                return Err(NoList::Refused(error));
            }
            rules.push((line, rule));
        }
        Ok(rules)
    }
}

impl Node {
    /// A left side without a rule around it. Nothing checks whether a rule can have it.
    pub fn parse(model: &TargetModel, text: &str) -> Result<Self, String> {
        parse::left_side(model, text)
    }

    pub fn visit(&self, found: &mut impl FnMut(&Node)) {
        found(self);
        if let Self::Operation(_, operands) = self {
            for operand in operands {
                operand.visit(found);
            }
        }
    }

    /// How many operations it contains.
    pub fn size(&self) -> usize {
        let mut size = 0;
        self.visit(&mut |node| size += usize::from(matches!(node, Self::Operation(..))));
        size
    }
}

impl Rule {
    /// The label of a branch.
    pub fn label(&self) -> Option<&str> {
        match &self.pattern {
            Node::Operation(_, operands) => operands.iter().find_map(|operand| match operand {
                Node::Label(name) => Some(name.as_str()),
                _ => None,
            }),
            _ => None,
        }
    }

    /// The names of the values that its instructions write. Each is written once.
    pub fn written(&self) -> impl Iterator<Item = &str> {
        let operands = self.steps().iter().flat_map(|step| &step.operands);
        operands.filter_map(|operand| match operand {
            Operand::Register {
                output: Some(Place::Virtual(name)),
                ..
            } => Some(name.as_str()),
            _ => None,
        })
    }

    /// The instructions of a `select`. The other kinds have none, which does not mean that
    /// they cost nothing.
    pub fn steps(&self) -> &[Step] {
        match &self.action {
            Action::Select(steps) => steps,
            Action::Rewrite(_) | Action::Combine(_) => &[],
        }
    }

    pub fn is_combine(&self) -> bool {
        match self.action {
            Action::Combine(_) => true,
            Action::Select(_) | Action::Rewrite(_) => false,
        }
    }

    pub fn slots(&self) -> Slots {
        let mut names: Vec<String> = vec![];
        let mut add = |name: &str| {
            if names.iter().all(|other| other != name) {
                names.push(name.into());
            }
            names.len()
        };
        let mut inputs = 0;
        self.pattern.visit(&mut |node| {
            if let Node::Register(name) = node {
                inputs = add(name);
            }
        });
        let has_value = matches!(&self.pattern, Node::Operation(root, _) if root.has_value());
        let has_result = has_value && self.into.is_none();
        if has_result {
            add(RESULT);
        }
        for operand in self.steps().iter().flat_map(|step| &step.operands) {
            if let Operand::Register {
                output: Some(Place::Virtual(name)),
                ..
            } = operand
            {
                add(name);
            }
        }
        Slots {
            names,
            inputs,
            result: has_result.then_some(inputs),
        }
    }

    /// Whether the compiler tries the rule for this operation.
    pub fn serves(&self, operation: Operation) -> bool {
        let Node::Operation(root, _) = self.pattern else {
            return false;
        };
        root == operation || root == operation.swapped()
    }

    /// Bytes of the instructions, without delay slots.
    pub fn bytes(&self, model: &TargetModel) -> usize {
        let steps = self.steps().iter();
        let sizes = steps.map(|step| usize::from(model.instructions[step.form].size));
        sizes.sum()
    }

    /// [`Self::bytes`] with 4 for each word near the code that an instruction loads. This
    /// only compares rules: the words are not where the instructions are, so LLVM must not
    /// count them, and several loads can share one.
    pub fn bytes_with_words(&self, model: &TargetModel) -> usize {
        let operands = self.steps().iter().flat_map(|step| &step.operands);
        let words = operands.filter(|operand| matches!(operand, Operand::Pool(_)));
        self.bytes(model) + 4 * words.count()
    }
}
