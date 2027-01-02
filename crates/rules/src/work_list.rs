//! What the rules of an ISA must cover, what they could cover, and what they do.
//!
//! `docs/work-list.md` describes the list, also as JSON.
use std::{
    cell::OnceCell,
    collections::{BTreeMap, BTreeSet, HashSet},
    fmt,
    slice::from_ref,
    sync::Arc,
};

use isa_abi::registers::{Preservation, ReturnAddress};
use isa_spec::isa_specification::ArchitecturalRegister;
use model::TargetModel;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    Action, Node, Rule, RuleSet,
    cases::KnownCases,
    check::{unequal_inputs, unusable},
    compiler::{
        Answer, Compiler, Endless, Free, Register, Stage, Tree, Undecided, with_enough_stack,
    },
    frame_values::MAX_FRAME_VALUES,
    idiom::address_registers,
    number::{Constants, Number, NumberOperator},
    operation::{Binary, Comparison, OPERATIONS, Operation, Ternary},
    paths::{Failure, name as constant_name},
};

#[derive(Clone, Debug, Serialize)]
pub struct WorkList {
    pub isa: String,
    pub entries: Vec<Entry>,
    /// Rules without any effect, and what could not be decided.
    pub warnings: Vec<Warning>,
    /// Instructions with something to know before writing a rule with them.
    pub instructions: Vec<Instruction>,
    /// Why the generator refuses the rules even if they cover every entry. `vb`
    /// fills this in, because the generator is another crate.
    pub refused: Option<String>,
}

/// Something that programs can need rules for.
#[derive(Clone, Debug, Serialize)]
pub struct Entry {
    pub name: String,
    pub section: Section,
    /// Whether some programs do not compile without it.
    pub is_required: bool,
    pub state: State,
    /// What a rule's pattern can look like. An entry can need several rules, for
    /// example for small and large constants.
    pub pattern: String,
    /// What a rule must do, or what the compiler does without one.
    pub comment: String,
    /// Why it is not covered, if rules for it exist, or an example.
    pub problem: Option<String>,
    /// What the search for instructions says. `None` if it is not about this
    /// entry, because only certain registers count.
    pub search: Option<Search>,
    /// Every pattern for any registers or constants for which one rule helps here.
    #[serde(skip)]
    pub served_by: Vec<String>,
    #[serde(skip)]
    root: Root,
}

/// Whether one or two instructions do the same as an operation. This says nothing
/// about longer sequences.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Search {
    pub state: SearchState,
    /// Those that do it.
    pub instructions: Vec<String>,
    /// Those that do it only if some operand is a number in the program.
    pub only_with_numbers: Vec<String>,
    /// Those that may do it, but the prover did not decide. Another one can still be
    /// found.
    pub undecided: Vec<String>,
    /// The same if some operand is a number in the program.
    pub undecided_with_numbers: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchState {
    #[default]
    NotSearched,
    Found,
    /// None of the sequences of one and two instructions that the search tried does the
    /// same.
    NothingFits,
    /// The prover did not decide about some instructions, or some were not compared,
    /// and no other one fits. This is only about the search: an entry that rules cover
    /// stays covered.
    Undecided,
}

/// What a rule has in common with every entry that it is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Root {
    /// The outermost operation.
    operation: Operation,
    /// The condition of a branch or a `select`: the first of [`related`].
    comparison: Option<Comparison>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Section {
    /// Operations that LLVM cannot replace by others.
    Core,
    /// What stack frames, spills, copies and long jumps need.
    Frame,
    /// Operations that LLVM can replace.
    Optional,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Covered,
    Open,
    /// The list gave up on an optional entry. The compiler may work or never finish.
    Undecided,
    /// The compiler uses rules for it, and these do not always work. This is an
    /// error, also for an optional entry.
    Broken,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Warning {
    pub rule: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Instruction {
    pub name: String,
    /// Whether rules can use it. If not, `reason` says why. Otherwise it says
    /// what a rule must take care of.
    pub is_usable: bool,
    pub reason: String,
}

impl Root {
    fn new(operation: Operation, condition: Option<Comparison>) -> Self {
        let kind = |comparison| related(comparison).into_iter().min();
        Self {
            operation,
            comparison: condition.and_then(kind),
        }
    }

    fn of(pattern: &Node) -> Option<Self> {
        let Node::Operation(operation, operands) = pattern else {
            return None;
        };
        let condition = match (operation, operands.first()) {
            (
                Operation::Branch | Operation::Select,
                Some(Node::Operation(Operation::Compare(comparison), _)),
            ) => Some(*comparison),
            _ => None,
        };
        Some(Self::new(*operation, condition))
    }
}

impl Entry {
    /// Whether the rule is for this entry: it has the same outermost operation, and for
    /// a branch or a `select` the same kind of comparison. One rule can be for several
    /// entries, and need not cover any of them.
    pub fn is_for(&self, rule: &Rule) -> bool {
        Root::of(&rule.pattern) == Some(self.root)
    }

    /// The outermost operation of the rules for it.
    pub fn operation(&self) -> Operation {
        self.root.operation
    }

    /// Whether the compiler would fail for some program.
    pub fn is_error(&self) -> bool {
        match self.state {
            State::Covered | State::Undecided => false,
            State::Open => self.is_required,
            State::Broken => true,
        }
    }
}

/// What an entry is about.
#[derive(Clone, Debug)]
enum Need {
    Constant,
    Symbol,
    Operation(Operation),
    /// With this comparison as the condition, or one that is the same with
    /// swapped operands or the opposite.
    Select(Comparison),
    Branch(Comparison),
    /// The compiler must be able to do each of these.
    Frame(Vec<Task>),
}

/// Something that the compiler does after register allocation.
#[derive(Clone, Debug)]
struct Task {
    /// Which registers it is about.
    text: String,
    tree: Tree,
    /// A condition on its only constant.
    limits: Option<Number>,
    result: Option<ArchitecturalRegister>,
    free: Free,
}

/// An entry before anything is known about the rules.
struct Wanted {
    need: Need,
    entry: Entry,
}

/// One for each kind that is not the same with swapped operands or opposite.
const COMPARISONS: [Comparison; 3] = [
    Comparison::Eq,
    Comparison::LessUnsigned,
    Comparison::LessSigned,
];

/// The comparison, and those that a rule for it also serves.
fn related(comparison: Comparison) -> [Comparison; 4] {
    let opposite = comparison.opposite();
    [
        comparison,
        comparison.swapped(),
        opposite,
        opposite.swapped(),
    ]
}

/// The same as operations, each once.
fn related_operations(comparison: Comparison) -> impl Iterator<Item = Operation> {
    let all: BTreeSet<_> = related(comparison).into();
    all.into_iter().map(Operation::Compare)
}

/// Which comparisons an entry for a branch or a `select` is about.
fn one_is_enough(comparison: Comparison) -> String {
    let names = related_operations(comparison).map(|o| format!("`{}`", o.name()));
    let names: Vec<_> = names.collect();
    format!(
        "For {}. A rule for one of them is enough.",
        names.join(", ")
    )
}

/// Whether the legalizer replaces this operation if there is no rule for it.
fn is_replaced(operation: Operation) -> bool {
    match operation {
        Operation::Binary(binary) => !matches!(
            binary,
            Binary::Add
                | Binary::Sub
                | Binary::And
                | Binary::Or
                | Binary::Xor
                | Binary::ShiftLeft
                | Binary::ShiftRightLogical
                | Binary::ShiftRightArithmetic
        ),
        Operation::Unary(_) | Operation::Ternary(_) => true,
        _ => false,
    }
}

/// Whether the legalizer leaves this operation to the rules.
fn is_legal<'r>(mut rules: impl Iterator<Item = &'r Rule>, operation: Operation) -> bool {
    let is_for = |rule: &Rule| matches!(&rule.pattern, Node::Operation(o, _) if *o == operation);
    !is_replaced(operation) || rules.any(|rule| rule.is_general() && is_for(rule))
}

/// The operations that programs have where the rules apply: those that LLVM leaves to them,
/// and those that other rules make.
#[derive(Clone)]
struct Operations {
    /// Those with a rule for any registers.
    general: BTreeSet<Operation>,
    made: BTreeSet<Operation>,
}

impl Operations {
    /// Those that LLVM leaves to these selection rules.
    fn of_llvm<'r>(selecting: impl Iterator<Item = &'r Rule>) -> Self {
        let general = selecting.filter(|rule| rule.is_general());
        let general = general.filter_map(|rule| match &rule.pattern {
            Node::Operation(operation, _) => Some(*operation),
            _ => None,
        });
        Self {
            general: general.collect(),
            made: BTreeSet::new(),
        }
    }

    /// Adds what these rules make. A rule whose own pattern no program has makes nothing:
    /// otherwise, one for `x * 10` that makes `x * 5` would be a reason for itself.
    fn with_made_by<'r>(mut self, rules: impl Iterator<Item = &'r Rule>) -> Self {
        let mut waiting: Vec<_> = rules
            .filter_map(|rule| Some((&rule.pattern, replacement(rule)?)))
            .collect();
        loop {
            let (ready, others): (Vec<_>, _) = waiting
                .into_iter()
                .partition(|(pattern, _)| self.first_missing(pattern).is_none());
            if ready.is_empty() {
                return self;
            }
            for (_, replacement) in ready {
                self.made.extend(operations_in(replacement));
            }
            waiting = others;
        }
    }

    /// The same, as if the pattern of each rule could be in a program.
    fn with_all_made_by<'r>(mut self, rules: impl Iterator<Item = &'r Rule>) -> Self {
        let made = rules.filter_map(replacement).flat_map(operations_in);
        self.made.extend(made);
        self
    }

    fn has(&self, operation: Operation) -> bool {
        let is_left = !is_replaced(operation) || self.general.contains(&operation);
        self.made.contains(&operation) || (is_left && operation.is_made_by_llvm())
    }

    fn first_missing(&self, tree: &Node) -> Option<Operation> {
        operations_in(tree).into_iter().find(|o| !self.has(*o))
    }

    /// Why no program has this operation where the rules apply, if that is so, and what
    /// would help.
    fn why_missing(&self, operation: Operation) -> Option<String> {
        if self.has(operation) {
            return None;
        }
        let name = operation.name();
        if !operation.is_made_by_llvm() {
            return Some(format!("LLVM never makes `{name}`"));
        }
        let what = match needs_rule_to_exist(operation) {
            true => format!("LLVM does not use `{name}`"),
            false => format!("LLVM replaces `{name}` with other operations or a library call"),
        };
        Some(format!(
            "{what}, because no `select` or `rewrite` rule covers `{}` for any registers. With \
             such a rule, this one can have an effect",
            general(operation)
        ))
    }

    /// Why no program has what this pattern of a selection rule describes, if that is so.
    fn why_never_selected(&self, pattern: &Node, is_root: bool) -> Option<String> {
        let Node::Operation(operation, operands) = pattern else {
            let is_symbol = matches!(pattern, Node::Symbol(_));
            return is_symbol
                .then(|| "the compiler puts the address of a symbol into a register first".into());
        };
        // `InstructionSelector.cpp` looks into operands only for operations that
        // calculate something.
        let stays_apart = matches!(
            operation,
            Operation::Value | Operation::Copy | Operation::Load { .. }
        );
        let own = self.why_missing(*operation).or_else(|| {
            let is_apart = !is_root && stays_apart && !self.made.contains(operation);
            is_apart.then(|| {
                format!(
                    "the compiler never offers `{}` as a part of another operation",
                    operation.name()
                )
            })
        });
        let mut operands = operands.iter();
        own.or_else(|| match operation {
            Operation::Value if is_root => None,
            _ => operands.find_map(|operand| self.why_never_selected(operand, false)),
        })
    }
}

/// Finds rules whose pattern no program has. It asks the solver nothing.
struct Patterns {
    /// Before instructions are selected, where `combine` rules apply.
    combined: Operations,
    selected: Operations,
}

impl Patterns {
    fn new<'r>(
        selecting: impl Iterator<Item = &'r Rule>,
        combines: impl Iterator<Item = &'r Rule>,
    ) -> Self {
        let selecting: Vec<_> = selecting.collect();
        let combined = Operations::of_llvm(selecting.iter().copied()).with_made_by(combines);
        let selected = combined.clone().with_made_by(selecting.into_iter());
        Self { combined, selected }
    }

    /// Why no program has the pattern of this rule, if that is so.
    fn why_never_made(&self, rule: &Rule) -> Option<String> {
        match rule.action {
            Action::Combine(_) => {
                let mut operations = operations_in(&rule.pattern).into_iter();
                operations.find_map(|operation| self.combined.why_missing(operation))
            }
            Action::Select(_) | Action::Rewrite(_) => {
                self.selected.why_never_selected(&rule.pattern, true)
            }
        }
    }

    fn warning(&self, rule: &Rule) -> Option<Warning> {
        Some(Warning::never_used(rule, &self.why_never_made(rule)?))
    }
}

/// What a `rewrite` or `combine` rule makes of its pattern.
fn replacement(rule: &Rule) -> Option<&Node> {
    match &rule.action {
        Action::Rewrite(node) | Action::Combine(node) => Some(node),
        Action::Select(_) => None,
    }
}

/// From the outermost one inwards.
fn operations_in(tree: &Node) -> Vec<Operation> {
    let mut found = vec![];
    tree.visit(&mut |node| {
        if let Node::Operation(operation, _) = node {
            found.push(*operation);
        }
    });
    found
}

/// Whether LLVM makes this operation only if there is a rule for it.
fn needs_rule_to_exist(operation: Operation) -> bool {
    matches!(
        operation,
        Operation::Binary(
            Binary::AverageFloorUnsigned
                | Binary::AverageFloorSigned
                | Binary::AverageCeilUnsigned
                | Binary::AverageCeilSigned
        ) | Operation::Ternary(Ternary::ExtractUnsigned | Ternary::ExtractSigned)
    )
}

impl Need {
    /// Whether a rule with this pattern is about it.
    fn is_about(&self, pattern: &Node) -> bool {
        let Node::Operation(found, operands) = pattern else {
            return false;
        };
        let compares = |wanted: &Comparison| {
            matches!(&operands[0], Node::Operation(Operation::Compare(c), _)
                if related(*wanted).contains(c))
        };
        match self {
            Self::Constant => {
                *found == Operation::Value
                    && matches!(operands[0], Node::Constant(_) | Node::Number(_))
            }
            Self::Symbol => *found == Operation::Value && matches!(operands[0], Node::Symbol(_)),
            Self::Operation(wanted) => wanted == found,
            Self::Select(wanted) => *found == Operation::Select && compares(wanted),
            Self::Branch(wanted) => *found == Operation::Branch && compares(wanted),
            Self::Frame(_) => false,
        }
    }

    /// What the pattern of a rule that helps can look like.
    fn patterns(&self) -> Vec<String> {
        let related = |wanted: &Comparison, before: &str, after: &str| {
            related_operations(*wanted)
                .map(|comparison| format!("({before} {} {after})", general(comparison)))
                .collect()
        };
        match self {
            Self::Constant => vec!["(value #c)".into()],
            Self::Symbol => vec!["(value @s)".into()],
            Self::Operation(operation) => vec![general(*operation)],
            Self::Select(wanted) => related(wanted, "select", "$c $d"),
            Self::Branch(wanted) => related(wanted, "branch", "@l"),
            Self::Frame(_) => vec![],
        }
    }

    fn root(&self) -> Root {
        let operation = |operation| Root::new(operation, None);
        match self {
            Self::Constant | Self::Symbol => operation(Operation::Value),
            Self::Operation(wanted) => operation(*wanted),
            Self::Select(wanted) => Root::new(Operation::Select, Some(*wanted)),
            Self::Branch(wanted) => Root::new(Operation::Branch, Some(*wanted)),
            // All tasks of an entry do the same with different registers or constants.
            Self::Frame(tasks) => match tasks.first().map(|task| &task.tree) {
                Some(Tree::Operation(wanted, _)) => operation(*wanted),
                Some(Tree::Value(_)) => operation(Operation::Copy),
                _ => operation(Operation::Value),
            },
        }
    }

    /// The program that needs it, with any registers.
    fn programs(&self) -> Vec<Tree> {
        let register = |index| Tree::Value(Register::Virtual(index));
        let registers = |count: usize| (0..count as u32).map(register);
        let compared = |wanted: &Comparison| {
            related_operations(*wanted)
                .map(|comparison| Tree::operation(comparison, [register(8), register(9)]))
        };
        match self {
            Self::Constant => vec![Tree::unknown(0)],
            Self::Symbol => vec![Tree::Symbol],
            Self::Operation(operation) => {
                vec![Tree::operation(*operation, registers(operation.operands()))]
            }
            Self::Select(wanted) => {
                let all = compared(wanted);
                let choose = |c| Tree::operation(Operation::Select, [c, register(0), register(1)]);
                all.map(choose).collect()
            }
            Self::Branch(wanted) => {
                let all = compared(wanted);
                all.map(|c| Tree::operation(Operation::Branch, [c, Tree::Label]))
                    .collect()
            }
            Self::Frame(_) => vec![],
        }
    }
}

/// Constants from 0 to a limit that are a multiple of 4.
fn slots_up_to(limit: i64) -> Number {
    let constant = || Box::new(Number::Constant(constant_name(0)));
    let is = |operator, a, b| Box::new(Number::Binary(operator, a, b));
    let literal = |number| Box::new(Number::Literal(number));
    let low = is(NumberOperator::And, constant(), literal(3));
    let is_aligned = is(NumberOperator::Equal, low, literal(0));
    let is_positive = is(NumberOperator::GreaterEqual, constant(), literal(0));
    let is_small = is(NumberOperator::LessEqual, constant(), literal(limit));
    let is_near = is(NumberOperator::Both, is_positive, is_small);
    Number::Binary(NumberOperator::Both, is_aligned, is_near)
}

/// Everything that an ISA can have rules for. Some entries depend on its
/// registers.
struct Wants<'a> {
    model: &'a TargetModel<'a>,
    /// Allocatable registers, one or two for each kind that the rules treat
    /// alike.
    any: Vec<ArchitecturalRegister>,
    /// See [`Self::borrowed`].
    borrowed: Vec<Vec<ArchitecturalRegister>>,
    wanted: Vec<Wanted>,
}

impl Wants<'_> {
    fn all(compiler: &Compiler) -> Result<Vec<Wanted>, String> {
        let model = compiler.model;
        let mut wants = Wants {
            model,
            any: compiler.representatives(),
            borrowed: Self::borrowed(model)?,
            wanted: vec![],
        };
        wants.core();
        wants.copies();
        wants.frames();
        wants.optional();
        Ok(wants.wanted)
    }

    fn add(&mut self, section: Section, need: Need, name: &str, pattern: &str, comment: &str) {
        let served_by = need.patterns();
        self.wanted.push(Wanted {
            entry: Entry {
                root: need.root(),
                name: name.into(),
                section,
                is_required: section != Section::Optional,
                state: State::Open,
                pattern: pattern.into(),
                comment: comment.into(),
                problem: None,
                search: (section != Section::Frame).then(Search::default),
                served_by,
            },
            need,
        });
    }

    fn core(&mut self) {
        let always = "Every program can need it.";
        let constants = "Rules must cover every 32-bit constant. A rule applies only to those that \
                         its instructions can hold.";
        self.add(
            Section::Core,
            Need::Constant,
            "a constant",
            "(value #c)",
            constants,
        );
        let symbol = "the address of a symbol";
        self.add(Section::Core, Need::Symbol, symbol, "(value @s)", always);
        for (name, operation, _) in OPERATIONS {
            let is_other = matches!(
                operation,
                Operation::Value | Operation::Branch | Operation::Select | Operation::Compare(_)
            );
            if !is_other && !is_replaced(operation) {
                let need = Need::Operation(operation);
                self.add(
                    Section::Core,
                    need,
                    &format!("`{name}`"),
                    &general(operation),
                    always,
                );
            }
        }
        for comparison in COMPARISONS {
            let compare = Operation::Compare(comparison);
            let name = format!("a branch on `{}`", compare.name());
            let pattern = format!("(branch {} @l)", general(compare));
            let comment = one_is_enough(comparison);
            self.add(
                Section::Core,
                Need::Branch(comparison),
                &name,
                &pattern,
                &comment,
            );
        }
    }

    fn optional(&mut self) {
        let has_branch = "Without a rule, the compiler branches around a copy.";
        for (name, operation, _) in OPERATIONS {
            let comment = match operation {
                Operation::Compare(_) => has_branch,
                _ if !is_replaced(operation) || !operation.is_made_by_llvm() => continue,
                _ if needs_rule_to_exist(operation) => {
                    "LLVM uses this operation only if there is a rule for any registers."
                }
                _ => {
                    "Without a rule for any registers, LLVM uses other operations or calls a \
                     library function."
                }
            };
            let need = Need::Operation(operation);
            let pattern = general(operation);
            self.add(
                Section::Optional,
                need,
                &format!("`{name}`"),
                &pattern,
                comment,
            );
        }
        for comparison in COMPARISONS {
            let compare = Operation::Compare(comparison);
            let name = format!("`select` on `{}`", compare.name());
            let pattern = format!("(select {} $c $d)", general(compare));
            let comment = format!("{} {has_branch}", one_is_enough(comparison));
            self.add(
                Section::Optional,
                Need::Select(comparison),
                &name,
                &pattern,
                &comment,
            );
        }
    }

    /// The register as rule files write it.
    fn name(&self, register: ArchitecturalRegister) -> String {
        let role = self.model.abi.registers.get(register);
        role.expect("the ABI names it").name.clone()
    }

    fn return_address(&self) -> Option<ArchitecturalRegister> {
        match self.model.abi.registers.return_address {
            ReturnAddress::Register(register) => Some(register),
            ReturnAddress::Stack { .. } => None,
        }
    }

    /// The frame pointer and the return address, if they are not allocated.
    fn special(&self) -> [Option<ArchitecturalRegister>; 2] {
        let special = [
            Some(self.model.abi.registers.frame_pointer),
            self.return_address(),
        ];
        special.map(|register| register.filter(|register| !self.model.is_allocatable(*register)))
    }

    /// The two registers that a far jump borrows: the first that its instruction can
    /// name, and the first other one. None of them is reserved. The frame pointer is, in
    /// functions that need one, so there can be two choices. No rule helps if there is
    /// nothing for the address, so this is an error.
    fn borrowed(model: &TargetModel) -> Result<Vec<Vec<ArchitecturalRegister>>, String> {
        let possible = address_registers(model, from_ref(&model.idioms.jump_register))?;
        let registers = &model.abi.registers;
        let choices = [false, true].map(|has_frame_pointer| {
            let roles = registers.roles.iter().map(|role| role.register);
            let free = roles.filter(|register| {
                let is_reserved = has_frame_pointer && *register == registers.frame_pointer;
                model.is_allocatable(*register) && !is_reserved
            });
            let free: Vec<_> = free.collect();
            let mut names = free.iter().filter(|register| possible.contains(register));
            let address = *names.next().ok_or(
                "the jump through a register can only name the frame pointer, so far jumps are \
                 impossible in functions that need it",
            )?;
            let other = free.into_iter().find(|register| *register != address);
            Ok([address].into_iter().chain(other).collect())
        });
        let mut choices = choices.into_iter().collect::<Result<Vec<_>, String>>()?;
        choices.dedup();
        Ok(choices)
    }

    fn frame(&mut self, name: &str, pattern: &str, comment: &str, tasks: Vec<Task>) {
        self.add(Section::Frame, Need::Frame(tasks), name, pattern, comment);
    }

    /// `copyRegister` in `FrameLowering.cpp` needs instructions that use no other
    /// register. LLVM makes most of these copies while it expands
    /// pseudo-instructions. `selectCopy` in `InstructionSelector.cpp` still can
    /// choose registers for copies of the stack pointer, so those only copy it to
    /// and from the frame pointer later, in the prologue and epilogue.
    fn copies(&mut self) {
        let registers = &self.model.abi.registers;
        let (sp, fp) = (registers.stack_pointer, registers.frame_pointer);
        let alone = |from, to, stage| Task {
            text: format!("from `{}` to `{}`", self.name(from), self.name(to)),
            tree: Tree::Value(Register::Physical(from)),
            limits: None,
            result: Some(to),
            free: Free::Only(vec![], stage),
        };
        let chosen = |tree, result| Task {
            text: "with a register that LLVM chooses".into(),
            tree,
            limits: None,
            result,
            free: Free::New {
                is_allocated: false,
            },
        };
        let between = |from: &[_], to: &[_]| -> Vec<_> {
            let pairs = from.iter().flat_map(|a| to.iter().map(move |b| (*a, *b)));
            let pairs = pairs.filter(|(from, to)| from != to);
            pairs
                .map(|(from, to)| alone(from, to, Stage::DuringExpansion))
                .collect()
        };
        let any = &self.any;
        let stack = self.name(sp);
        let mut copies = vec![
            (
                "a copy of a register".to_owned(),
                "(copy $a)".to_owned(),
                between(any, any),
            ),
            (
                format!("a copy of `{stack}`"),
                format!("(copy {stack})"),
                vec![
                    chosen(Tree::Value(Register::Physical(sp)), None),
                    alone(sp, fp, Stage::BeforeExpansion),
                ],
            ),
            (
                format!("a copy to `{stack}`"),
                format!("(copy $a) -> {stack}"),
                vec![
                    chosen(Tree::Value(Register::Virtual(0)), Some(sp)),
                    alone(fp, sp, Stage::BeforeExpansion),
                ],
            ),
        ];
        for register in self.special().into_iter().flatten() {
            let name = self.name(register);
            copies.push((
                format!("a copy of `{name}`"),
                format!("(copy {name})"),
                between(&[register], any),
            ));
        }
        for (name, pattern, tasks) in copies {
            let has_choice = tasks.iter().any(|t| matches!(t.free, Free::New { .. }));
            let comment = match has_choice {
                true => "The copy between it and the frame pointer must not need another register.",
                false => ALONE,
            };
            self.frame(&name, &pattern, comment, tasks);
        }
    }

    /// What `FrameLowering.cpp` does besides copies, and `insertIndirectBranch`
    /// in `Branches.cpp`.
    fn frames(&mut self) {
        let abi = &self.model.abi;
        let sp = abi.registers.stack_pointer;
        let fp = abi.registers.frame_pointer;
        let any = self.any.clone();
        let stack = self.name(sp);
        let at =
            |base, offset| Tree::operation(ADD, [Tree::Value(Register::Physical(base)), offset]);

        // `adjustStack` takes several steps if there is no other way.
        // If a call pushes less than the alignment, one step makes up for it.
        let alignment = i64::from(abi.stack_alignment);
        let pushed = i64::from(abi.registers.return_address.pushed_bytes());
        let rest = (-pushed).rem_euclid(alignment);
        let steps = [alignment, rest].into_iter().filter(|step| *step != 0);
        for step in steps.flat_map(|step| [-step, step]) {
            let task = Task {
                text: format!("by {step}"),
                tree: at(sp, Tree::Constant(Number::Literal(step))),
                limits: None,
                result: Some(sp),
                free: Free::Only(vec![], Stage::BeforeExpansion),
            };
            let name = format!("adding {step} to `{stack}`");
            let comment = "The compiler moves the stack pointer by other distances in several \
                           steps if it must. The instructions must not need another register.";
            self.frame(
                &name,
                &format!("(add {stack} #c) -> {stack}"),
                comment,
                vec![task],
            );
        }

        // The return address is saved last and restored first, so that a rule can
        // use a register that the function saves too.
        let return_address = self.return_address();

        // The prologue saves registers right above the stack pointer. A stack
        // that is aligned can have a gap below them.
        let is_saved = |register: &ArchitecturalRegister| {
            let role = abi.registers.get(*register);
            role.is_some_and(|role| role.preservation == Preservation::Callee)
                || return_address == Some(*register)
        };
        let roles = abi.registers.roles.iter().map(|role| role.register);
        let saved = roles.filter(is_saved).count() as i64;
        let [special_fp, _] = self.special();
        let with_fp: Vec<_> = any.iter().copied().chain(special_fp).collect();
        let last_saved = 4 * saved + alignment - 8;
        // LLVM puts the scavenger's slots at the base of the frame, then a
        // gap that aligns the frame, then the two for long jumps. The arguments
        // of calls lie below all of them, and are not included here.
        let last_slot = 4 * MAX_FRAME_VALUES as i64 + (alignment - 4) + 4;
        let near_sp = last_saved.max(last_slot);
        let mut entries = vec![];
        for (base, limit) in [(sp, near_sp), (fp, last_slot)] {
            let is_known = |register: &ArchitecturalRegister| {
                *register != base && return_address != Some(*register)
            };
            let registers: Vec<_> = with_fp.iter().copied().filter(is_known).collect();
            entries.push((base, limit, "a register", registers, vec![vec![]]));
        }
        if let Some(ra) = return_address {
            let free = any.iter().filter(|register| **register != ra);
            let free = free.map(|register| vec![*register]).collect();
            entries.push((sp, near_sp, "the return address", vec![ra], free));
        }
        for (base, limit, what, registers, free) in entries {
            let slot = format!("(add {} #c)", self.name(base));
            let register = match *registers {
                [register] if Some(register) == return_address => self.name(register),
                _ => "$a".into(),
            };
            let into = if register == "$a" {
                String::new()
            } else {
                format!(" -> {register}")
            };
            // A far jump saves and restores registers here too, and flags can be in
            // use then.
            let mut borrowed = vec![];
            if register == "$a" {
                borrowed = self.borrowed.concat();
                let mut seen = HashSet::from([base]);
                borrowed.retain(|register| seen.insert(*register));
            }
            for (is_load, verb, pattern) in [
                (false, "storing", format!("(store32 {slot} {register})")),
                (true, "loading", format!("(load32 {slot}){into}")),
            ] {
                let task = |register, free: &Vec<_>, stage, reason| Task {
                    text: format!("with `{}`{reason}", self.name(register)),
                    tree: access(is_load, at(base, Tree::unknown(0)), register),
                    limits: Some(slots_up_to(limit)),
                    result: is_load.then_some(register),
                    free: Free::Only(free.clone(), stage),
                };
                let choices = registers
                    .iter()
                    .flat_map(|r| free.iter().map(move |f| (*r, f)));
                let tasks = choices.map(|(r, free)| task(r, free, Stage::BeforeExpansion, ""));
                let far = borrowed.iter();
                let far = far.map(|r| task(*r, &vec![], Stage::AfterExpansion, FAR_JUMP));
                let tasks = tasks.chain(far).collect();
                let name = format!("{verb} {what} near `{}`", self.name(base));
                let comment = format!(
                    "For every multiple of 4 from 0 to {limit}. {}",
                    if borrowed.is_empty() {
                        "The instructions may need one other register."
                    } else {
                        "The instructions must not need another register. The compiler also does \
                         this around a jump that is too far for one instruction. Flags that a \
                         rule passes from one instruction to the next can be in use there, so at \
                         least one rule for each distance must not change them."
                    }
                );
                self.frame(&name, &pattern, &comment, tasks);
            }
        }

        for (name, operation, _) in OPERATIONS {
            let is_store = matches!(operation, Operation::Store(_));
            if !is_store && operation != ADD && !matches!(operation, Operation::Load { .. }) {
                continue;
            }
            for base in [sp, fp] {
                let registers = any.iter().filter(|register| **register != base);
                let tasks = registers.map(|register| {
                    let address = at(base, Tree::unknown(0));
                    let tree = match operation {
                        ADD => address,
                        Operation::Store(_) => {
                            let value = Tree::Value(Register::Physical(*register));
                            Tree::operation(operation, [address, value])
                        }
                        _ => Tree::operation(operation, [address]),
                    };
                    Task {
                        text: format!("with `{}`", self.name(*register)),
                        tree,
                        limits: None,
                        result: (!is_store).then_some(*register),
                        free: Free::New { is_allocated: true },
                    }
                });
                let tasks = tasks.collect();
                let address = format!("(add {} #c)", self.name(base));
                let pattern = match operation {
                    ADD => address,
                    Operation::Store(_) => format!("({name} {address} $a)"),
                    _ => format!("({name} {address})"),
                };
                let entry = format!("`{name}` at any distance from `{}`", self.name(base));
                let comment = "The instructions may need other registers. Rules for any registers \
                               are enough if a rule copies this one.";
                self.frame(&entry, &pattern, comment, tasks);
            }
        }

        // It jumps through the first of the registers that it borrows.
        let choices = self.borrowed.iter();
        let choices = choices.filter_map(|registers| registers.split_first());
        let tasks = choices.map(|(first, others)| Task {
            text: format!("in `{}`{FAR_JUMP}", self.name(*first)),
            tree: Tree::Symbol,
            limits: None,
            result: Some(*first),
            free: Free::Only(others.to_vec(), Stage::AfterExpansion),
        });
        let comment = "A jump that is too far for one instruction needs it. The instructions may \
                       need one other register. Flags that a rule passes from one instruction to \
                       the next can be in use there, so at least one rule must not change them.";
        let tasks = tasks.collect();
        self.frame("the address of a far jump", "(value @s)", comment, tasks);
    }
}

const ALONE: &str = "The instructions must not need another register.";
const FAR_JUMP: &str = " for a far jump, where nothing that is in use may change";
const ADD: Operation = Operation::Binary(Binary::Add);

/// Loads or stores a register.
fn access(is_load: bool, address: Tree, register: ArchitecturalRegister) -> Tree {
    if is_load {
        let load = Operation::Load {
            bits: 32,
            signed: false,
        };
        return Tree::operation(load, [address]);
    }
    let value = Tree::Value(Register::Physical(register));
    Tree::operation(Operation::Store(32), [address, value])
}

/// The pattern for any registers.
fn general(operation: Operation) -> String {
    let registers = ["$a", "$b", "$c"][..operation.operands()].join(" ");
    format!("({} {registers})", operation.name())
}

/// What could not be decided.
#[derive(Default)]
struct Unknown {
    /// The last rewrite of a chain, and the chain.
    undecided: BTreeMap<String, String>,
    /// Entries whose new values cannot be counted, and why. Usually, something that they
    /// need is missing, and its own entry is open.
    uncounted: Vec<(String, String)>,
}

/// Finds out what a set of rules covers. `is_used` leaves out some of the
/// compiler's rules.
struct Review<'a> {
    compiler: &'a Compiler<'a>,
    /// They cover nothing, but make operations that other rules can be for.
    combines: &'a [Rule],
    is_used: &'a [bool],
    /// See [`Review::possible`].
    possible: OnceCell<Operations>,
}

impl<'a> Review<'a> {
    fn new(compiler: &'a Compiler<'a>, combines: &'a [Rule], is_used: &'a [bool]) -> Self {
        Self {
            compiler,
            combines,
            is_used,
            possible: OnceCell::new(),
        }
    }

    fn rules(&self) -> impl Iterator<Item = (usize, &'a Rule)> {
        let rules = self.compiler.rules().enumerate();
        rules.filter(|(index, _)| self.is_used[*index])
    }

    /// See [`is_legal`].
    fn is_legal(&self, operation: Operation) -> bool {
        is_legal(self.rules().map(|(_, rule)| rule), operation)
    }

    /// The operations that a pattern may have. A rule that makes one counts also if it can
    /// never be used itself. So no check is left out if the tool does not know all rules here:
    /// the harness makes its list without the `combine` rules.
    fn possible(&self) -> &Operations {
        self.possible.get_or_init(|| {
            let selecting = || self.rules().map(|(_, rule)| rule);
            let operations = Operations::of_llvm(selecting());
            operations.with_all_made_by(selecting().chain(self.combines))
        })
    }

    fn select(&self, tree: Tree, constants: usize) -> Result<Answer, String> {
        let free = Free::New {
            is_allocated: false,
        };
        self.compiler
            .select(self.is_used, tree, constants, None, None, &free)
    }

    /// The state of an entry and what is wrong with it. Also adds rewrites that were not
    /// followed to their end, and accesses to the stack frame whose values cannot be counted.
    fn state(&self, wanted: &Wanted, unknown: &mut Unknown) -> (State, Option<String>) {
        let Unknown {
            undecided,
            uncounted,
        } = unknown;
        let bad = match wanted.entry.is_required {
            true => State::Open,
            false => State::Broken,
        };
        let need = &wanted.need;
        if let Need::Operation(operation) = need
            && !self.is_legal(*operation)
        {
            return (State::Open, self.only_some(*operation));
        }
        let mut uses_branch = false;
        let mut unanswered = BTreeSet::new();
        // A required entry that is not decided counts as open. For an optional one,
        // something else can still be an error.
        let mut why_undecided = None;
        let mut check = |answer: Result<Answer, String>, text: &str| {
            let answer = answer?;
            let constants = &["c".to_owned()];
            uses_branch |= answer.uses_branch;
            unanswered.extend(answer.unanswered.iter().copied());
            for case in &answer.undecided {
                let last = case.chain.last().expect("one was not followed").clone();
                undecided.entry(last).or_insert_with(|| chain_of(case));
            }
            if let Some(example) = answer.failed.first() {
                let mut problem = example_of(text, constants, example);
                if let Some(Endless { cycle, .. }) = &answer.endless {
                    problem += &format!(". Here, {}", Endless::text(&unique(cycle)));
                }
                return Err(problem);
            }
            match why_no_answer(&answer, text, constants) {
                Some(why) if wanted.entry.is_required => Err(why),
                Some(why) => {
                    why_undecided.get_or_insert(why);
                    Ok(())
                }
                None => Ok(()),
            }
        };
        let result = if let Need::Frame(tasks) = need {
            tasks.iter().try_for_each(|task| {
                let answer = self.compiler.select(
                    self.is_used,
                    task.tree.clone(),
                    usize::from(task.tree.has_unknown()),
                    task.limits.as_ref(),
                    task.result,
                    &task.free,
                );
                check(answer, &task.text)?;
                if !matches!(task.free, Free::New { is_allocated: true }) {
                    return Ok(());
                }
                match self.too_many_values(task) {
                    Ok(None) => Ok(()),
                    Ok(Some(problem)) => Err(problem),
                    Err(why) => {
                        uncounted.push((wanted.entry.name.clone(), why));
                        Ok(())
                    }
                }
            })
        } else {
            let constants = usize::from(matches!(need, Need::Constant));
            let mut programs = need.programs().into_iter();
            programs.try_for_each(|tree| check(self.select(tree, constants), ""))
        };
        if let Err(mut problem) = result {
            for (_, rule) in self.rules().filter(|(index, _)| unanswered.contains(index)) {
                problem += &format!(
                    ". The rule `{}` matches, but the prover has no answer whether it may move the \
                     stack pointer, for example because its time ran out. So the compiler does not \
                     use it here",
                    rule.name
                );
            }
            return (bad, Some(problem));
        }
        // The compiler calculates these numbers before it knows whether it uses the rewrite.
        let rewrites = self.rules().filter(|(_, rule)| {
            let is_rewrite = match rule.action {
                Action::Rewrite(_) => true,
                Action::Select(_) | Action::Combine(_) => false,
            };
            is_rewrite
                && need.is_about(&rule.pattern)
                && (self.possible().why_never_selected(&rule.pattern, true)).is_none()
        });
        for (index, _) in rewrites {
            if let Err(problem) = self.compiler.check_numbers(index) {
                return (bad, Some(problem));
            }
        }
        let state = match (&why_undecided, uses_branch) {
            (Some(_), _) => State::Undecided,
            (None, true) => State::Open,
            (None, false) => State::Covered,
        };
        (state, why_undecided)
    }

    /// Why an access to the stack frame needs too many new values at once, if it does. An
    /// error says why this is not known.
    fn too_many_values(&self, task: &Task) -> Result<Option<String>, String> {
        let constants = ["c".to_owned()];
        let count = usize::from(task.tree.has_unknown());
        let tree = task.tree.clone();
        let answer = (self.compiler).frame_values(self.is_used, tree, count, task.result)?;
        let place = |example| {
            let place = [Some(task.text.clone()), values_of(&constants, example)];
            place.into_iter().flatten().collect::<Vec<_>>().join(", ")
        };
        if let Some((most, example)) = &answer.most
            && most.count > MAX_FRAME_VALUES
        {
            let rules: Vec<_> = self.compiler.rules().collect();
            let names = most.rules.iter().map(|rule| &*rules[*rule].name);
            let names: Vec<_> = names.map(|name| format!("`{name}`")).collect();
            let who = match &*names {
                [name] => format!("the rule {name} needs"),
                _ => format!("the rules {} together need", names.join(", ")),
            };
            let what = match most.has_stored {
                false => format!("{} new values at the same time", most.count),
                true => format!(
                    "{} new values at the same time after the last read of the stored register, \
                     and one more place for this register",
                    most.count - 1
                ),
            };
            return Ok(Some(format!(
                "{who} {what}, and the compiler has places for only {MAX_FRAME_VALUES}, for \
                 example {}",
                place(example)
            )));
        }
        if let Some(why) = why_no_answer(&answer, &task.text, &constants) {
            return Err(format!(
                "{why}. Fewer rewrites, or fewer rules for different constants, can help"
            ));
        }
        match answer.failed.first() {
            // The first walk stops at values with an entry of their own, so only this one
            // sees all of it. Before register allocation, a branch is enough for them.
            Some(example) if answer.lacks_late_branch => Ok(Some(format!(
                "it needs a `select` without a rule, and the compiler cannot make a branch here \
                 any more, for example {}",
                place(example)
            ))),
            Some(example) => Err(format!("no rule applies, for example {}", place(example))),
            None => Ok(None),
        }
    }

    /// Rules without any effect.
    fn warnings(&self) -> Result<Vec<Warning>, String> {
        let mut warnings = vec![];
        let selecting = self.rules().map(|(_, rule)| rule);
        let patterns = Patterns::new(selecting, self.combines.iter());
        for (index, rule) in self.rules() {
            // First what needs no solver. It also says what would help.
            warnings.extend(match patterns.warning(rule) {
                None => {
                    let why = self.compiler.why_hidden(index)?;
                    why.map(|why| Warning::never_used(rule, &why))
                }
                warning => warning,
            });
        }
        let combines = self.combines.iter();
        warnings.extend(combines.filter_map(|rule| patterns.warning(rule)));
        Ok(warnings)
    }

    /// Says that rules only for some operands do nothing.
    fn only_some(&self, operation: Operation) -> Option<String> {
        let is_for =
            |rule: &Rule| matches!(&rule.pattern, Node::Operation(o, _) if *o == operation);
        let rules = self.rules().filter(|(_, rule)| is_for(rule));
        let names: Vec<_> = rules.map(|(_, rule)| format!("`{}`", rule.name)).collect();
        (!names.is_empty()).then(|| {
            format!(
                "only for some operands, and so without effect until a rule covers any registers: {}",
                names.join(", ")
            )
        })
    }
}

/// The programs that a rule is for, with the names of their constants: any registers as
/// its operands, or constants instead of one or all of them.
fn programs_of(compiler: &Compiler, index: usize) -> Result<Vec<(Tree, Vec<String>)>, String> {
    let rule = compiler.rules().nth(index).expect("it is in the list");
    let mut registers = vec![];
    rule.pattern.visit(&mut |node| {
        if let Node::Register(name) = node {
            let name = format!("${name}");
            if !registers.contains(&name) {
                registers.push(name);
            }
        }
    });
    let mut choices = vec![vec![]];
    choices.extend(registers.iter().map(|name| vec![name.clone()]));
    if registers.len() > 1 {
        choices.push(registers);
    }
    let programs = choices.iter().map(|known| compiler.program(index, known));
    programs.collect()
}

/// Rewrites that surely lead back to each other, so they help nobody.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cycle {
    /// The names of the rules, each one once, in the order in which they lead to each
    /// other.
    pub rules: Vec<String>,
    /// An operation for which this happens: the pattern of this rule, and values for its
    /// constants, if it has some.
    pub start: String,
    pub values: Option<String>,
}

/// Each name once, in the same order.
fn unique(names: &[String]) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let names = names.iter().filter(|name| seen.insert(*name));
    names.cloned().collect()
}

/// What [`cycles`] has found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cycles {
    pub found: Vec<Cycle>,
    /// One for each rewrite whose search gave up, see
    /// [`MAX_STEPS_FOR_CYCLES`](crate::compiler::MAX_STEPS_FOR_CYCLES).
    pub undecided: Vec<Warning>,
}

/// Follows every rewrite, also those for operations that nothing covers yet. Rewrites that
/// need more than [`MAX_REWRITES`](crate::compiler::MAX_REWRITES) inside each other are not in
/// the answer: the list calls such an entry undecided. Neither are those after which another
/// rule has a way, because the compiler takes that one.
pub fn cycles(cases: &Arc<KnownCases>, rules: &RuleSet) -> Result<Cycles, NoList> {
    with_enough_stack(|| find_cycles(cases, rules))
}

fn find_cycles(cases: &Arc<KnownCases>, rules: &RuleSet) -> Result<Cycles, NoList> {
    let compiler = Compiler::with_cases(cases, rules).map_err(NoList::Refused)?;
    let mut cycles: Vec<Cycle> = vec![];
    let mut undecided: Vec<Warning> = vec![];
    for (index, rule) in compiler.rules().enumerate() {
        match rule.action {
            Action::Rewrite(_) => {}
            Action::Select(_) | Action::Combine(_) => continue,
        }
        for (tree, constants) in programs_of(&compiler, index).map_err(NoList::Refused)? {
            let Endless { cycle, example } =
                match compiler.endless(tree, constants.len(), rule.into) {
                    Ok(Some(endless)) => endless,
                    Ok(None) => continue,
                    Err(_) => {
                        let warning = Warning::may_be_endless(rule);
                        if !undecided.contains(&warning) {
                            undecided.push(warning);
                        }
                        continue;
                    }
                };
            let rules = unique(&cycle);
            let seen: BTreeSet<_> = rules.iter().cloned().collect();
            let is_known = |old: &Cycle| old.rules.iter().cloned().collect::<BTreeSet<_>>() == seen;
            if !cycles.iter().any(is_known) {
                cycles.push(Cycle {
                    rules,
                    start: rule.name.clone(),
                    values: values_of(&constants, &example),
                });
            }
        }
    }
    match compiler.failure() {
        Some(failure) => Err(failure.into()),
        None => Ok(Cycles {
            found: cycles,
            undecided,
        }),
    }
}

/// Why there is no list that says for sure what the rules cover, or why nobody can use
/// the text of some rules.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoList {
    /// The time for a question to the solver ran out. This says nothing about the rules.
    NoAnswer(String),
    /// A question has no answer for another reason, so the solver or this tool has a
    /// problem. This says nothing about the rules either.
    Failed(String),
    /// No compiler can use these rules.
    Refused(String),
}

impl From<Failure> for NoList {
    fn from(failure: Failure) -> Self {
        match failure.is_late {
            true => Self::NoAnswer(failure.error),
            false => Self::Failed(failure.error),
        }
    }
}

impl From<NoList> for String {
    fn from(why: NoList) -> Self {
        match why {
            NoList::NoAnswer(error) | NoList::Failed(error) | NoList::Refused(error) => error,
        }
    }
}

impl WorkList {
    /// If a question to the solver has no answer, this is an error, or the entry that it
    /// is about has the error as its problem.
    pub fn new(model: &TargetModel, rules: &RuleSet) -> Result<Self, String> {
        Self::with_combines(model, rules, &[])
    }

    /// The same for a compiler that also has these `combine` rules, which
    /// [`RuleSet::split_combines`] gives. They change only the warnings.
    pub fn with_combines(
        model: &TargetModel,
        rules: &RuleSet,
        combines: &[Rule],
    ) -> Result<Self, String> {
        with_enough_stack(|| Self::of(&Compiler::new(model, rules)?, combines))
    }

    /// The same list, but only if every question to the solver had an answer. Otherwise,
    /// an entry could look open or broken only because the computer was busy.
    pub fn decided(model: &TargetModel, rules: &RuleSet) -> Result<Self, NoList> {
        Self::decided_with(&KnownCases::new(model), rules)
    }

    /// The same list, but the solver only gets the questions that are new.
    pub fn decided_with(cases: &Arc<KnownCases>, rules: &RuleSet) -> Result<Self, NoList> {
        with_enough_stack(|| {
            let compiler = Compiler::with_cases(cases, rules).map_err(NoList::Refused)?;
            Self::decided_by(&compiler)
        })
    }

    fn decided_by(compiler: &Compiler) -> Result<Self, NoList> {
        let list = Self::of(compiler, &[]);
        match compiler.failure() {
            Some(failure) => Err(failure.into()),
            None => list.map_err(NoList::Refused),
        }
    }

    fn of(compiler: &Compiler, combines: &[Rule]) -> Result<Self, String> {
        let model = compiler.model;
        let is_used = vec![true; compiler.rules().count()];
        let review = Review::new(compiler, combines, &is_used);
        let mut unknown = Unknown::default();
        let mut entries = vec![];
        for wanted in Wants::all(compiler)? {
            let (state, problem) = review.state(&wanted, &mut unknown);
            entries.push(Entry {
                state,
                problem,
                ..wanted.entry
            });
        }
        // Nothing else says then that the rules are not complete.
        if !entries.iter().any(Entry::is_error) {
            for (name, why) in unknown.uncounted {
                let mut all = entries.iter_mut();
                let entry = all.find(|entry| entry.name == name);
                let entry = entry.expect("it is in the list");
                entry.state = State::Open;
                entry.problem = Some(format!("its new values cannot be counted: {why}"));
            }
        }
        let undecided = unknown.undecided.into_iter().map(|(rule, chain)| Warning {
            rule,
            text: format!("the tool {chain}. The compiler does not follow them any further either"),
        });
        let mut warnings = review.warnings()?;
        warnings.extend(undecided);
        let forms = model.syntax.forms.iter().enumerate();
        let instructions = forms.filter_map(|(index, form)| {
            let reason = match unusable(model, index) {
                Ok(reason) => reason,
                Err(error) => {
                    let error = format!("{}: {error}", form.form.name);
                    return Some(Err(compiler.fail(Failure::about_target(error))));
                }
            };
            let pairs = form.distinct.iter();
            let mut care = pairs.filter_map(|pair| unequal_inputs(model, index, *pair));
            let mut care = Vec::from_iter(care.next());
            let cases = form.encoding.undefined.iter().map(|case| &*case.reason);
            let cases: Vec<_> = cases.collect();
            if !cases.is_empty() {
                care.push(format!(
                    "the manual does not define it if {}",
                    cases.join(", or if ")
                ));
            }
            Some(Ok(Instruction {
                name: form.form.name.clone(),
                is_usable: reason.is_none(),
                reason: reason.or((!care.is_empty()).then(|| care.join(". Also, ")))?,
            }))
        });
        Ok(Self {
            isa: model.machine.name.clone(),
            entries,
            warnings,
            instructions: instructions.collect::<Result<_, String>>()?,
            refused: None,
        })
    }

    /// Entries for which the compiler would fail.
    pub fn errors(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter().filter(|entry| entry.is_error())
    }
}

impl WorkList {
    /// What one or two instructions can do for the entries that are not covered.
    fn show_search(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let open = self.entries.iter().filter(|e| e.state != State::Covered);
        let open = open.filter_map(|entry| Some((entry, entry.search.as_ref()?)));
        let open: Vec<_> = open.collect();
        for (state, title) in [
            (
                SearchState::Found,
                "One or two instructions can do these, but constants only if they fit into it",
            ),
            (
                SearchState::NothingFits,
                "None of the sequences of one and two instructions that the search tried does the \
                 same as these for any registers. A longer one, or one with other constants, can \
                 still exist",
            ),
            (
                SearchState::NotSearched,
                "Not searched for instructions, which needs `--seconds LIMIT`",
            ),
        ] {
            let entries = open.iter().filter(|(_, search)| search.state == state);
            let entries = entries.map(|(entry, search)| {
                with_instructions(entry, &search.instructions, &search.only_with_numbers)
            });
            let entries: Vec<_> = entries.collect();
            if !entries.is_empty() {
                writeln!(f, "\n{title}: {}.", entries.join(", "))?;
            }
        }
        // Also at entries that are covered, or for which another instruction was found.
        let searched = self.entries.iter().filter_map(|entry| {
            let search = entry.search.as_ref()?;
            let (all, some) = (&search.undecided, &search.undecided_with_numbers);
            let is_empty = all.is_empty() && some.is_empty();
            (!is_empty).then(|| with_instructions(entry, all, some))
        });
        let undecided: Vec<_> = searched.collect();
        if !undecided.is_empty() {
            let title =
                "Undecided: the prover did not decide whether these instructions can do these";
            writeln!(f, "\n{title}: {}.", undecided.join(", "))?;
        }
        let unknown = open.iter().filter(|(_, search)| {
            search.state == SearchState::Undecided && search.undecided.is_empty()
        });
        let unknown =
            unknown.map(|(entry, search)| with_instructions(entry, &[], &search.only_with_numbers));
        let unknown: Vec<_> = unknown.collect();
        if !unknown.is_empty() {
            let title = "Not known, because some instructions or sequences could not be compared \
                         with these";
            writeln!(f, "\n{title}: {}.", unknown.join(", "))?;
        }
        Ok(())
    }
}

/// The name of an entry with instructions for any registers, and with those that need
/// a number.
fn with_instructions(entry: &Entry, all: &[String], some: &[String]) -> String {
    let some = match some.is_empty() {
        true => String::new(),
        false => format!("with a number: {}", some.join(", ")),
    };
    let parts = [all.join(", "), some];
    let parts: Vec<_> = parts.into_iter().filter(|part| !part.is_empty()).collect();
    match parts.is_empty() {
        true => entry.name.clone(),
        false => format!("{} ({})", entry.name, parts.join(", ")),
    }
}

impl fmt::Display for WorkList {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let count = |is_required: bool| {
            let entries = self.entries.iter();
            let entries = entries.filter(move |entry| entry.is_required == is_required);
            let covered = entries.clone().filter(|e| e.state == State::Covered);
            (covered.count(), entries.count())
        };
        let ((required, all_required), (optional, all_optional)) = (count(true), count(false));
        writeln!(
            f,
            "{}: rules cover {required} of {all_required} required entries and {optional} of \
             {all_optional} optional ones.",
            self.isa
        )?;
        let errors: Vec<_> = self.errors().collect();
        if !errors.is_empty() {
            writeln!(f, "\nMissing:")?;
        }
        for entry in errors {
            writeln!(f, "  {}, such as {}", entry.name, entry.pattern)?;
            writeln!(f, "    {}", entry.comment)?;
            if let Some(problem) = &entry.problem {
                writeln!(f, "    Now: {problem}.")?;
            }
        }
        let is_open = |entry: &&Entry| !entry.is_error() && entry.state == State::Open;
        let open = self.entries.iter().filter(is_open);
        let names = open.clone().map(|entry| (&entry.comment, &*entry.name));
        for (comment, names) in grouped(names) {
            writeln!(
                f,
                "\nMissing, but not required: {}. {comment}",
                names.join(", ")
            )?;
        }
        for entry in open {
            if let Some(problem) = &entry.problem {
                writeln!(f, "  {}: {problem}.", entry.name)?;
            }
        }
        let undecided = self.entries.iter().filter(|e| e.state == State::Undecided);
        for (index, entry) in undecided.enumerate() {
            if index == 0 {
                writeln!(f, "\nNot decided, and not required:")?;
            }
            if let Some(problem) = &entry.problem {
                writeln!(f, "  {}: {problem}.", entry.name)?;
            }
        }
        self.show_search(f)?;
        let is_covered = |entry: &&Entry| entry.state == State::Covered;
        let covered = self.entries.iter().filter(is_covered);
        let covered: Vec<_> = covered.map(|entry| &*entry.name).collect();
        writeln!(f, "\nCovered: {}.", covered.join(", "))?;
        if !self.warnings.is_empty() {
            writeln!(f, "\nWarnings:")?;
        }
        for warning in &self.warnings {
            writeln!(f, "  {warning}")?;
        }
        let instructions = self.instructions.iter();
        let reasons = instructions.map(|i| ((i.is_usable, &i.reason), &*i.name));
        for ((is_usable, reason), names) in grouped(reasons) {
            let title = match is_usable {
                true => "Instructions that rules can only use with care",
                false => "Instructions that no rule can use",
            };
            writeln!(
                f,
                "\n{title}: {}.\n  Reason: {}.",
                names.join(", "),
                reason.trim_end_matches('.')
            )?;
        }
        if let Some(reason) = &self.refused {
            writeln!(f, "\n`vb generate` refuses these rules: {reason}.")?;
        }
        Ok(())
    }
}

/// Collects the names that have the same key, in the order of the first ones.
pub fn grouped<K: PartialEq, N>(names: impl Iterator<Item = (K, N)>) -> Vec<(K, Vec<N>)> {
    let mut groups: Vec<(K, Vec<N>)> = vec![];
    for (key, name) in names {
        match groups.iter_mut().find(|(other, _)| *other == key) {
            Some((_, names)) => names.push(name),
            None => groups.push((key, vec![name])),
        }
    }
    groups
}

impl Warning {
    fn never_used(rule: &Rule, why: &str) -> Self {
        Self {
            rule: rule.name.clone(),
            text: format!("it is never used: {why}"),
        }
    }

    /// Without the limit that was reached, so that all such rules have the same text.
    fn may_be_endless(rule: &Rule) -> Self {
        Self {
            rule: rule.name.clone(),
            text: MAY_BE_ENDLESS.into(),
        }
    }

    /// Whether it is one of [`Cycles::undecided`].
    pub fn is_about_cycles(&self) -> bool {
        self.text == MAY_BE_ENDLESS
    }
}

const MAY_BE_ENDLESS: &str = "the tool gave up before it had followed everything that this \
     rewrite leads to, so nobody knows whether it ends. If it leads in a circle, compiling can \
     take longer or end with an error";

impl fmt::Display for Warning {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "the rule `{}`: {}", self.rule, self.text)
    }
}

/// The rules of a compiler, also `combine` rules, whose pattern no program has. A [`WorkList`]
/// has the same warnings and more, but this asks the solver nothing.
pub fn never_made<'r>(rules: impl Iterator<Item = &'r Rule> + Clone) -> Vec<Warning> {
    let is_combine = |rule: &&Rule| matches!(rule.action, Action::Combine(_));
    let selecting = rules.clone().filter(|rule| !is_combine(rule));
    let patterns = Patterns::new(selecting, rules.clone().filter(is_combine));
    rules.filter_map(|rule| patterns.warning(rule)).collect()
}

/// The first operation of a tree that LLVM replaces before the rules see it. It becomes
/// other operations, or a library call.
pub fn replaced_operation(tree: &Node, selecting: &RuleSet) -> Option<Operation> {
    let mut operations = operations_in(tree).into_iter();
    operations.find(|operation| !is_legal(selecting.rules.iter(), *operation))
}

impl RuleSet {
    /// Whether the compiler with the selection rules of this set can have these `combine`
    /// rules, which [`RuleSet::split_combines`] gives. It is an error if a replacement has
    /// an operation that no selection rule covers for any registers: a larger rule can
    /// cover it, but not in each program.
    pub fn check_combines(&self, combines: &[Rule]) -> Result<(), String> {
        let mut errors = vec![];
        for rule in combines {
            let Action::Combine(replacement) = &rule.action else {
                panic!("`{}` is no `combine` rule", rule.name);
            };
            if let Some(operation) = replaced_operation(replacement, self) {
                errors.push(format!(
                    "the rule `{}`: its replacement has `{}`, which no selection rule covers for \
                     any registers",
                    rule.name,
                    operation.name()
                ));
            }
        }
        match errors.is_empty() {
            true => Ok(()),
            false => Err(errors.join("\n")),
        }
    }

    /// Leaves out every rule without which no required entry is open. What is
    /// left still compiles all programs, if the list is right.
    pub fn only_required(&self, model: &TargetModel) -> Result<Self, String> {
        let left = with_enough_stack(|| {
            let compiler = Compiler::new(model, self)?;
            let is_used = needed(&compiler)?;
            let rules = compiler.rules().zip(is_used);
            let left = rules.filter(|(_, is_used)| *is_used);
            Ok::<_, String>(left.map(|(rule, _)| &rule.name).collect::<HashSet<_>>())
        })?;
        let is_left = |rule: &&Rule| left.contains(&rule.name);
        Ok(Self {
            rules: self.rules.iter().filter(is_left).cloned().collect(),
        })
    }
}

/// Which rules [`RuleSet::only_required`] keeps. A question to the solver without an
/// answer is an error. If it only counted as "this rule is needed", the result would
/// depend on how busy the computer is.
fn needed(compiler: &Compiler) -> Result<Vec<bool>, String> {
    let wanted = Wants::all(compiler)?;
    let mut is_used = vec![true; compiler.rules().count()];
    let is_complete = |is_used: &[bool]| {
        let review = Review::new(compiler, &[], is_used);
        let mut unknown = Unknown::default();
        let is_complete = wanted.iter().all(|wanted| {
            let (state, _) = review.state(wanted, &mut unknown);
            let entry = Entry {
                state,
                ..wanted.entry.clone()
            };
            !entry.is_error()
        });
        let is_complete = is_complete && unknown.uncounted.is_empty();
        let failure = compiler.failure();
        failure.map_or(Ok(is_complete), |failure| Err(failure.error))
    };
    if !is_complete(&is_used)? {
        return Err("the rules do not cover every required entry".into());
    }
    // A rule can be needed only for another one that is left out later.
    loop {
        let mut has_changed = false;
        for index in (0..is_used.len()).rev() {
            if std::mem::replace(&mut is_used[index], false) {
                let is_enough = is_complete(&is_used)?;
                is_used[index] = !is_enough;
                has_changed |= is_enough;
            }
        }
        if !has_changed {
            return Ok(is_used);
        }
    }
}

/// An example for a case that no rule covers.
fn example_of(text: &str, constants: &[String], example: &Constants) -> String {
    match (text, values_of(constants, example)) {
        ("", None) => "no rule applies".into(),
        ("", Some(values)) => format!("for example, no rule applies {values}"),
        (_, None) => format!("for example {text}"),
        (_, Some(values)) => format!("for example {text}, {values}"),
    }
}

/// Why it is not known whether the rules cover a case.
/// If the search has no answer, at least for some constants.
fn why_no_answer(answer: &Answer, text: &str, constants: &[String]) -> Option<String> {
    let (values, why) = match (&answer.gave_up, answer.undecided.first()) {
        (Some(why), _) => (None, format!("has no answer: {why}")),
        (None, Some(case)) => {
            let values = values_of(constants, &case.example);
            (values, chain_of(case))
        }
        (None, None) => return None,
    };
    let place = [Some(text.to_owned()), values].into_iter().flatten();
    let place: Vec<_> = place.filter(|part| !part.is_empty()).collect();
    let place = match place.is_empty() {
        true => String::new(),
        false => format!(", for example {}", place.join(", ")),
    };
    Some(format!("not decided{place}. The tool {why}"))
}

fn chain_of(case: &Undecided) -> String {
    let chain = case.chain.chunk_by(|a, b| a == b).map(|same| match same {
        [name] => format!("`{name}`"),
        _ => format!("`{}` {} times", same[0], same.len()),
    });
    let chain: Vec<_> = chain.collect();
    format!("gave up at this chain of rewrites: {}", chain.join(", "))
}

/// Such as `for #c = 0x1`.
fn values_of(constants: &[String], example: &Constants) -> Option<String> {
    let values = constants.iter().enumerate().filter_map(|(index, name)| {
        let value = *example.get(&constant_name(index))? as u32;
        let sigil = if name.starts_with('$') { "" } else { "#" };
        Some(format!("{sigil}{name} = {value:#x}"))
    });
    let values: Vec<_> = values.collect();
    (!values.is_empty()).then(|| format!("for {}", values.join(", ")))
}

// Stored proofs depend on this file. It must not change when the rules move.
#[cfg(test)]
#[path = "../../../tests/hand_written.rs"]
mod hand_written;

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use rand::{RngExt, SeedableRng, rngs::StdRng, seq::IndexedRandom};

    use super::*;

    fn hand_written_rules(model: &TargetModel) -> RuleSet {
        let file = hand_written::rule_file(&model.machine.name);
        let text = std::fs::read_to_string(file).unwrap();
        let mut rules = RuleSet::parse(model, &text).unwrap();
        for rule in &mut rules.rules {
            // No test here depends on the right answers.
            rule.moves_sp = Some(crate::stack_pointer::StackPointer::May);
        }
        rules
    }

    /// With the hand-written rules of all eight ISAs.
    fn for_each_target(check: impl Fn(&TargetModel, &RuleSet)) {
        for (machine, abi) in [
            (toy_isas::toymin::machine(), toy_isas::toymin::abi()),
            (toy_isas::toyflags::machine(), toy_isas::toyflags::abi()),
            (toy_isas::toyshort::machine(), toy_isas::toyshort::abi()),
            (toy_isas::toymixed::machine(), toy_isas::toymixed::abi()),
            (isa_riscv::machine(), isa_riscv::abi::ilp32()),
            (isa_lanai::machine(), isa_lanai::abi::abi()),
            (isa_or1k::machine(), isa_or1k::abi::abi()),
            (isa_arm::machine(), isa_arm::abi::aapcs32()),
        ] {
            let model = TargetModel::derive(&machine, &abi).unwrap();
            let rules = hand_written_rules(&model);
            check(&model, &rules);
        }
    }

    #[test]
    fn says_which_comparisons_an_entry_is_for() {
        for (comparison, names) in COMPARISONS.into_iter().zip([
            "`eq`, `ne`",
            "`ltu`, `leu`, `gtu`, `geu`",
            "`lts`, `les`, `gts`, `ges`",
        ]) {
            let expected = format!("For {names}. A rule for one of them is enough.");
            assert_eq!(one_is_enough(comparison), expected);
        }
    }

    /// A question that runs out of time must not look like a missing rule, neither
    /// for all rules together nor while they are left out one by one.
    #[test]
    fn needed_rules_do_not_depend_on_time() {
        let (machine, abi) = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let rules = hand_written_rules(&model);
        let start = "toymin: the solver has no answer, because the time for one question ran out";

        let mut compiler = Compiler::new(&model, &rules).unwrap();
        compiler.set_question_limit(Duration::ZERO);
        let error = needed(&compiler).unwrap_err();
        assert!(error.starts_with(start), "{error}");

        // The solver keeps the answers for all rules, so only the later questions fail.
        let mut compiler = Compiler::new(&model, &rules).unwrap();
        let is_used = vec![true; rules.rules.len()];
        let review = Review::new(&compiler, &[], &is_used);
        for wanted in Wants::all(&compiler).unwrap() {
            review.state(&wanted, &mut Unknown::default());
        }
        assert_eq!(compiler.failure(), None);
        compiler.set_question_limit(Duration::ZERO);
        let error = needed(&compiler).unwrap_err();
        assert!(error.starts_with(start), "{error}");
    }

    /// The solver is not asked whether a rule is hidden if an example shows that it is not.
    /// Here it is asked anyway: it must agree with the rules about every example that it
    /// finds, and nothing in the list may change.
    #[test]
    fn examples_and_the_solver_find_the_same_hidden_rules() {
        for_each_target(|model, rules| {
            let list = WorkList::decided(model, rules).unwrap();
            let mut compiler = Compiler::new(model, rules).unwrap();
            compiler.ask_everything();
            let asked = WorkList::decided_by(&compiler).unwrap();
            assert_eq!(format!("{list:#?}"), format!("{asked:#?}"));
        });
    }

    /// One of two better rules can be enough for all constants. An example can only show that it
    /// is not, because it does not apply there or is not the best. No example of the tool has
    /// 0x1234567, so that only the search for all constants shows it there.
    #[test]
    fn an_example_never_shows_that_one_better_rule_is_enough() {
        let (machine, abi) = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let both = "one of the rules `r0`, `r1`";
        for (rules, with) in [
            // `r0` is the best for each example, but does not apply to one constant.
            (["c != 0x1234567", "c == 0x1234567"], both),
            // The examples show that neither is enough. But no constant is above 0x7fffffff.
            (["c < 0x80000000", "c >= 0x80000000"], "the rule `r0`"),
            (["c < 0", "c >= 0"], both),
            // `r0` is not needed.
            (["c == 7", ""], "the rule `r1`"),
        ] {
            let mut all = rules.to_vec();
            all.push("");
            let all = all.into_iter().enumerate().map(|(index, condition)| {
                let condition = match condition {
                    "" => String::new(),
                    condition => format!("  if {condition}\n"),
                };
                format!("select r{index}\n  (add $a #c)\n{condition}  ADDI rd=$dst ra=$a imm=0\n")
            });
            let all = all.collect::<Vec<_>>().join("\n");
            let set = RuleSet::parse(&model, &all).unwrap();
            let mut compiler = Compiler::new(&model, &set).unwrap();
            let expected = format!("there is always a better way without it, with {with}");
            let check = |compiler: &Compiler| {
                let found = compiler.why_hidden(2).unwrap();
                assert_eq!(found.as_ref(), Some(&expected), "{all}");
            };
            check(&compiler);
            // An example without an answer says nothing.
            compiler.give_up_on_examples();
            check(&compiler);
            compiler.ask_everything();
            check(&compiler);
        }
    }

    /// Here only the entries have no answer, and not the warnings. So there is a list, but
    /// it says that entries are open although the rules cover them.
    #[test]
    fn a_decided_list_does_not_depend_on_time() {
        let (machine, abi) = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let rules = hand_written_rules(&model);
        let list = WorkList::decided(&model, &rules).unwrap();
        assert_eq!(list.errors().count(), 0);

        let mut compiler = Compiler::new(&model, &rules).unwrap();
        let is_used = vec![true; rules.rules.len()];
        let review = Review::new(&compiler, &[], &is_used);
        review.warnings().unwrap();
        compiler.set_question_limit(Duration::ZERO);
        let list = WorkList::of(&compiler, &[]).unwrap();
        let mut problems = list.errors().filter_map(|entry| entry.problem.as_deref());
        let start = "toymin: the solver has no answer";
        assert!(problems.any(|problem| problem.contains(start)));
        let decided = WorkList::decided_by(&compiler);
        assert!(
            matches!(&decided, Err(NoList::NoAnswer(error)) if error.starts_with(start)),
            "{decided:?}"
        );
        // A problem of the tool is no question of time, even if something was late before.
        let broken = |error: &str| Failure {
            error: error.into(),
            is_late: false,
        };
        compiler.fail(broken("first"));
        compiler.fail(broken("second"));
        let decided = WorkList::decided_by(&compiler);
        assert_eq!(decided.unwrap_err(), NoList::Failed("first".into()));
    }

    /// Lists that share answers are the same as those that do not, also if the answers come
    /// from other rules, and if several are made at the same time.
    #[test]
    fn kept_answers_change_no_list() {
        for_each_target(|model, rules| {
            let isa = &model.machine.name;
            let text = |list: Result<WorkList, NoList>| format!("{:#?}", list.unwrap());
            let alone = |rules: &RuleSet| {
                let cases = KnownCases::new(model);
                let list = text(WorkList::decided_with(&cases, rules));
                (list, cases.asked())
            };
            // Without the last rule with a condition, as if somebody submits it now.
            let mut fewer = rules.clone();
            let last = rules
                .rules
                .iter()
                .rposition(|rule| rule.condition.is_some());
            if let Some(last) = last {
                fewer.rules.remove(last);
            }
            let ((list, asked), (shorter, asked_first)) = (alone(rules), alone(&fewer));

            let cases = KnownCases::new(model);
            let shared = |rules| text(WorkList::decided_with(&cases, rules));
            assert_eq!(shared(&fewer), shorter, "{isa}");
            assert_eq!(cases.asked(), asked_first, "{isa}");
            assert_eq!(shared(rules), list, "{isa}");
            let all = cases.asked();
            // Some have an answer already, and the last check shows that none is asked twice.
            assert!(all < asked_first + asked, "{isa}");
            println!(
                "{isa}: {asked_first} questions, then {} of {asked}",
                all - asked_first
            );
            std::thread::scope(|scope| {
                for (rules, expected) in [(rules, &list), (&fewer, &shorter), (rules, &list)] {
                    scope.spawn(move || assert_eq!(&shared(rules), expected, "{isa}"));
                }
            });
            assert_eq!((cases.asked(), cases.answered()), (all, all), "{isa}");
        });
    }

    /// An agent can submit a rule again with the same name and another text.
    #[test]
    fn a_name_says_nothing_about_the_answer() {
        let (machine, abi) = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let cases = KnownCases::new(&model);
        for (condition, is_possible) in [
            ("c == 0x1234567", true),
            ("c == 0x1234567 && c == 0x1234568", false),
            ("c == 0x1234568", true),
            ("c == 0x1234567", true),
        ] {
            let text = format!(
                "select rule\n  (add $a #c)\n  if {condition}\n  ADDI rd=$dst ra=$a imm=0\n"
            );
            let set = RuleSet::parse(&model, &text).unwrap();
            let compiler = Compiler::with_cases(&cases, &set).unwrap();
            let why = compiler.why_hidden(0).unwrap();
            let never = "no constants meet its conditions";
            assert_eq!(
                why.as_deref(),
                (!is_possible).then_some(never),
                "{condition}"
            );
        }
        assert_eq!(cases.answered(), 3);
    }

    /// Makes the list, and again with a solver that is also asked what a path knows already. It
    /// must agree, and nothing in the list may change. It also proves each fact again. Returns how
    /// many questions both had, without these proofs.
    fn compare_facts(model: &TargetModel, rules: &RuleSet) -> [usize; 2] {
        let isa = &model.machine.name;
        let [known, asked] = [(); 2].map(|()| KnownCases::new(model));
        let list = WorkList::decided_with(&known, rules);
        let mut compiler = Compiler::with_cases(&asked, rules).unwrap();
        compiler.check_facts();
        let checked = WorkList::decided_by(&compiler);
        // Also if there is no list, so that no wrong fact hides behind another error.
        assert_eq!(compiler.failure(), None, "{isa}");
        assert_eq!(format!("{list:#?}"), format!("{checked:#?}"), "{isa}");
        [known.asked(), asked.asked()]
    }

    /// See `Path::facts` in `paths.rs`.
    #[test]
    fn facts_change_no_list() {
        for_each_target(|model, rules| {
            let [known, asked] = compare_facts(model, rules);
            println!("{}: {known} questions, not {asked}", model.machine.name);
            assert!(known <= asked);
        });
    }

    /// The search joins the parts of a path again if nothing differs between them. What holds for
    /// one part is no fact of the joined path.
    #[test]
    fn facts_of_a_part_are_not_kept_for_the_joined_path() {
        let (machine, abi) = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let low = "(c & 0xffff) == 0x4321";
        let conditions = [
            &format!("{low} && c < 0x700"),
            low,
            "(c & 0xffff) != 0x4321",
        ];
        let text = conditions.iter().enumerate().map(|(index, condition)| {
            format!(
                "select value{index}\n  (value #c)\n  if {condition}\n  \
                 LUI rd=$h imm=zext(c >> 16, 16)\n  ORI rd=$dst ra=$h imm=c & 0xffff\n"
            )
        });
        let text = text.collect::<Vec<_>>().join("\n");
        let mut rules = RuleSet::parse(&model, &text).unwrap();
        // The others for constants would hide these.
        let others = hand_written_rules(&model).rules.into_iter();
        let others = others.filter(|rule| !rule.name.contains("constant"));
        rules.rules.extend(others);
        compare_facts(&model, &rules);
    }

    /// Rust has no value for such a shift, and the expression for the solver some value. Both must
    /// say that the condition does not hold.
    #[test]
    fn shifts_by_too_much_are_no_difference() {
        let (machine, abi) = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let conditions = [
            "(1 << c) != 4",
            "(c >> (c & 0x7f)) == 0",
            "(1 << (c >> 2)) < 0",
        ];
        let text = conditions.iter().enumerate().map(|(index, condition)| {
            format!(
                "select value{index}\n  (value #c)\n  if {condition}\n  LUI rd=$dst imm=c & 0xfff\n"
            )
        });
        let text = text.collect::<Vec<_>>().join("\n");
        let mut rules = RuleSet::parse(&model, &text).unwrap();
        rules.rules.extend(hand_written_rules(&model).rules);
        compare_facts(&model, &rules);
    }

    /// A condition on these constants. They are from a short list, so the conditions of several
    /// rules overlap, follow from each other or exclude each other.
    fn random_condition(rng: &mut StdRng, constants: &[&str]) -> String {
        const MASKS: [&str; 6] = [
            "0xff",
            "0xff00",
            "0xffff",
            "0x8000",
            "0xffff8000",
            "0xfff00000",
        ];
        const VALUES: [&str; 7] = [
            "0",
            "1",
            "0x100",
            "0x8000",
            "-0x8000",
            "0x1234567",
            "0x1234568",
        ];
        let part = |rng: &mut StdRng| {
            let constant = *constants.choose(rng).unwrap();
            let sum = constants.join(" + ");
            let value = VALUES.choose(rng).unwrap();
            match rng.random_range(0..3) {
                0 => {
                    let mask = MASKS.choose(rng).unwrap();
                    let is = ["==", "!="].choose(rng).unwrap();
                    format!("({constant} & {mask}) {is} 0")
                }
                1 => {
                    let is = ["==", "!="].choose(rng).unwrap();
                    format!("{constant} {is} {value}")
                }
                _ => {
                    let is = ["<", ">=", "<=", ">"].choose(rng).unwrap();
                    format!("{sum} {is} {value}")
                }
            }
        };
        let parts = (0..rng.random_range(1..=2)).map(|_| part(rng));
        parts.collect::<Vec<_>>().join(" && ")
    }

    /// A rule for toymin. It can be wrong, because the list does not depend on proofs.
    fn random_rule(rng: &mut StdRng, index: usize) -> String {
        const TWO: &[&str] = &["b", "c"];
        let low = "ADDI rd=$dst ra=$a imm=c & 0xfff";
        let (kind, pattern, constants, body) = *[
            (
                "select",
                "(value #c)",
                &TWO[1..],
                "LUI rd=$dst imm=c & 0xfff",
            ),
            (
                "select",
                "(value #c)",
                &TWO[1..],
                "LUI rd=$t imm=c & 0xff\n  ADDI rd=$dst ra=$t imm=c & 0xfff",
            ),
            (
                "select",
                "(value #c)",
                &TWO[1..],
                "LUI rd=$t imm=c & 0xff\n  LUI rd=$u imm=c & 0xfff\n  OR rd=$dst ra=$t rb=$u",
            ),
            ("select", "(add $a #c)", &TWO[1..], low),
            (
                "select",
                "(load8u (add $a #c))",
                &TWO[1..],
                "LBU rd=$dst imm=c & 0xfff ra=$a",
            ),
            ("select", "(add (xor $a #b) #c)", TWO, low),
            ("rewrite", "(add $a #c)", &TWO[1..], "(sub $a #(0 - c))"),
        ]
        .choose(rng)
        .unwrap();
        let condition = random_condition(rng, constants);
        format!("{kind} random{index}\n  {pattern}\n  if {condition}\n  {body}\n")
    }

    /// The same for rules whose conditions overlap in ways that nobody would write.
    #[test]
    fn facts_change_no_list_of_random_rules() {
        let (machine, abi) = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let hand_written = hand_written_rules(&model);
        let mut rng = StdRng::seed_from_u64(1);
        let (mut skipped, mut lists) = (0, 0);
        for round in 0..30 {
            let count = rng.random_range(1..=6);
            let text: Vec<_> = (0..count)
                .map(|index| random_rule(&mut rng, index))
                .collect();
            let text = text.join("\n");
            let mut rules = RuleSet::parse(&model, &text).unwrap();
            // The first rule in the file wins if two are equal, so both orders matter.
            let at = [0, rules.rules.len()][round % 2];
            rules
                .rules
                .splice(at..at, hand_written.rules.iter().cloned());
            println!("round {round}:\n{text}");
            let [known, asked] = compare_facts(&model, &rules);
            println!("{known} questions, not {asked}");
            skipped += asked - known;
            lists += usize::from(WorkList::decided(&model, &rules).is_ok());
        }
        println!("{skipped} questions skipped, {lists} lists");
        // Otherwise, this test would compare nothing.
        assert!(skipped > 100 && lists > 15);
    }

    /// To count the values of a stack access, the search goes through the same rules again for
    /// each case. Without [`Path::facts`](crate::paths::Path), it asked about them each time.
    #[test]
    fn counting_values_asks_nothing_that_is_decided() {
        let (machine, abi) = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let mut rules = hand_written_rules(&model);
        let masks = ["0xffffff00", "0xfffffc03", "0xfffff00f", "0xffffc03f"];
        let more = masks.iter().enumerate().map(|(index, mask)| {
            format!(
                "select value{index}\n  (value #c)\n  if (c & {mask}) != 0\n  \
                 LUI rd=$t imm=c & 0xff\n  ADDI rd=$dst ra=$t imm=c & 0xfff\n"
            )
        });
        let more = more.collect::<Vec<_>>().join("\n");
        let more = RuleSet::parse(&model, &more).unwrap();
        // `constant` costs the same, and the first rule in the file wins. After it, each of these
        // rules is never used, and to find that out takes more questions of another kind.
        rules.rules.splice(0..0, more.rules);
        let [known, asked] = compare_facts(&model, &rules);
        // A solver that is asked anyway gets the questions from before: 37.
        assert!(known <= 12, "{known} questions, not {asked}");
    }
}
