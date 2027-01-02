//! What the generated compiler does with an operation, for all constants at once.
//!
//! This follows `RuleSelector` in `Rules.cpp` step by step, with the same names.
//! There, each constant is known. Here, it is a calculation with unknown
//! constants, and a [`Path`] has the values for which everything went the same way
//! so far. Where a rule applies only to some of them, the path splits. There, a search
//! compares first and then the best way is written. Here, both are one, because nothing
//! is inserted.
//!
//! The compiler reads trees of operations that end in registers. An operand of
//! the program that no pattern looks into is always such a register, so a tree
//! with the operations of a rule's pattern stands for every program that has
//! them.
mod cheapest;
mod used;
mod worthwhile;

use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet, HashMap},
    panic,
    rc::Rc,
    sync::Arc,
    thread,
};

use isa_spec::{
    instruction_semantics::{constant, equal as same, extract},
    isa_specification::ArchitecturalRegister,
};
use model::{
    TargetModel,
    conditions::{all, negate},
};

pub use crate::paths::{Path, everything};
pub use cheapest::{Case, FEW_REWRITES, MAX_DEPTH, MAX_STEPS, NoCosts};
use cheapest::{Program, Search, Searched};
pub use used::Used;
pub use worthwhile::{NotCompared, Side, Sides};

use crate::{
    Action, Node, Operand, Place, RESULT, Rule, RuleSet, Slots, Step,
    cases::KnownCases,
    cost::RuleCost,
    frame_values::{self, AtOnce, Inserted, Written},
    number::{Calculated, Constants, Number, NumberOperator, Unknowns},
    operation::{Binary, Operation},
    paths::{Condition, Failure, Solver, name, unknowns},
    pseudo::Pseudo,
    registers::{Overlap, Registers, is_early_clobber},
    stack_pointer::StackPointer,
};

const ADD: Operation = Operation::Binary(Binary::Add);

/// So many rewrites inside each other are not followed further, also in the compiler. How
/// many there are in all has no limit of its own, only the steps do.
pub const MAX_REWRITES: usize = 20;

/// So many steps are allowed to find out whether one rule is ever used. This is only a
/// warning, and our rules need at most 734 (31 December 2026).
const MAX_STEPS_FOR_WARNING: usize = 2_000;

/// So many steps are allowed to find out whether a rewrite leads back to itself (Q622). Our
/// rules need at most 1,250. With more steps, three rewrites on Lanai needed hours, because
/// each step can have a question to the solver.
pub const MAX_STEPS_FOR_CYCLES: usize = 3_000;

/// So many examples are tried before the question whether one other rule is better than a
/// hidden one for all constants. This only saves time.
const MAX_EXAMPLES_FOR_WARNING: usize = 10;

/// For each of [`MAX_DEPTH`] operations inside each other. With all checks of a
/// build for tests, one needs up to 13 KB (31 December 2026).
const STACK: usize = MAX_DEPTH * 80 * 1024;

/// Runs something that asks a [`Compiler`], in a thread whose stack is large enough for every
/// search. Other threads can have much less, and then a deep expression would end the program.
pub fn with_enough_stack<T: Send>(run: impl FnOnce() -> T + Send) -> T {
    thread::scope(|scope| {
        let thread = thread::Builder::new().stack_size(STACK);
        let thread = thread.spawn_scoped(scope, run);
        let result = thread.expect("the system has a thread").join();
        result.unwrap_or_else(|panic| panic::resume_unwind(panic))
    })
}

/// A register in the program.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Register {
    /// Chosen later, so it can be any that the instructions need.
    Virtual(u32),
    Physical(ArchitecturalRegister),
}

/// A `SelectNode`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Tree {
    Operation(Operation, Vec<Rc<Tree>>),
    Value(Register),
    /// A calculation with the unknown constants, whose value is that of a signed
    /// 32-bit number.
    Constant(Number),
    Symbol,
    Label,
}

impl Tree {
    pub fn operation(operation: Operation, operands: impl IntoIterator<Item = Self>) -> Self {
        Self::Operation(operation, operands.into_iter().map(Rc::new).collect())
    }

    /// The unknown constant with this number.
    pub fn unknown(constant: usize) -> Self {
        Self::Constant(Number::Constant(name(constant)))
    }

    /// The low 32 bits of a number.
    pub fn constant(number: Number) -> Result<Self, String> {
        Ok(Self::Constant(match number.has_constants() {
            true => signed(number),
            false => literal(number.evaluate(&Constants::new())?),
        }))
    }

    /// The compiler's fallbacks and the rules' numbers are correct.
    fn small(number: i32) -> Rc<Self> {
        Rc::new(Self::Constant(Number::Literal(number.into())))
    }

    fn root(&self) -> Option<Operation> {
        match self {
            Self::Operation(operation, _) => Some(*operation),
            _ => None,
        }
    }

    pub fn has_unknown(&self) -> bool {
        match self {
            Self::Operation(_, operands) => operands.iter().any(|operand| operand.has_unknown()),
            Self::Constant(number) => number.has_constants(),
            _ => false,
        }
    }

    /// Whether every register in it can still be chosen.
    fn is_virtual(&self) -> bool {
        match self {
            Self::Operation(_, operands) => operands.iter().all(|operand| operand.is_virtual()),
            Self::Value(register) => matches!(register, Register::Virtual(_)),
            _ => true,
        }
    }
}

fn literal(number: i64) -> Number {
    Number::Literal((number as i32).into())
}

fn signed(number: Number) -> Number {
    match number {
        Number::Constant(_) => number,
        _ => Number::Extend {
            signed: true,
            bits: 32,
            number: Box::new(number),
        },
    }
}

/// A condition that is true for equal numbers, of which only 32 bits count.
fn equal(a: &Number, b: &Number) -> Number {
    let [a, b] = [a, b].map(|number| Box::new(signed(number.clone())));
    Number::Binary(NumberOperator::Equal, a, b)
}

/// How far LLVM is with pseudo-instructions. Later, fewer rules apply.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Stage {
    /// They will still be expanded, and no flag is in use between two
    /// instructions.
    BeforeExpansion,
    /// `useAfterExpansion` with nothing in use.
    DuringExpansion,
    /// `useAfterExpansion` at the end of a block, where LLVM knows what is in use.
    /// That can be what the instructions of a rule pass to each other, if it is no
    /// branch. Branches are expanded later.
    AfterExpansion,
    /// `useAfterExpansion` where everything can be in use.
    InsideRule,
}

/// Which registers a selector can take, besides those that the program gives.
#[derive(Clone, Debug)]
pub enum Free {
    /// Any number of new ones, before register allocation or if the scavenger
    /// finds them later. `is_allocated` says that the others are chosen.
    New { is_allocated: bool },
    /// Only these, after `useOnly`.
    Only(Vec<ArchitecturalRegister>, Stage),
}

/// How far a selector is: for which constants, and with which registers left.
#[derive(Clone, Debug)]
struct State {
    path: Path,
    free: Vec<ArchitecturalRegister>,
    used: Used,
    /// The instructions so far, if [`Mode::counts_values`].
    inserted: Vec<Inserted>,
    searched: Searched,
    /// The best way so far that uses the last resort of another operation, see
    /// [`Selector::apply`]. The caller of that still compares it with what comes next.
    circle: Option<Rc<State>>,
}

/// What `RuleSelector::select` returns in each case.
#[derive(Debug, Default)]
struct Outcome {
    done: Vec<State>,
    failed: Vec<State>,
}

impl Outcome {
    fn extend(&mut self, other: Self) {
        self.done.extend(other.done);
        self.failed.extend(other.failed);
    }
}

/// A rule with what is worked out once.
struct Prepared<'a> {
    rule: &'a Rule,
    /// Its place in the file.
    position: usize,
    cost: RuleCost,
    slots: Slots,
    overlaps: Vec<Overlap>,
    /// See [`Registers::input_classes`] and [`Registers::result_class`].
    inputs: Vec<Vec<ArchitecturalRegister>>,
    result: Option<Vec<ArchitecturalRegister>>,
    /// The additional registers if the result is the stack pointer. None if it cannot be.
    additional_for_sp: Option<usize>,
    /// The pattern's operations that commute, by their address. The compiler
    /// numbers them in this order.
    commuting: Vec<*const Node>,
    /// If its instructions stay together until LLVM expands them.
    pseudo: Option<Pseudo>,
    /// The last stage at which it applies.
    latest: Stage,
}

/// What the parts of a pattern stand for.
#[derive(Clone, Debug, Default)]
struct Match {
    values: BTreeMap<String, Rc<Tree>>,
    constants: BTreeMap<String, Number>,
    /// They must not be 0.
    conditions: Vec<Number>,
}

/// The rules as the compiler sees them.
pub struct Compiler<'a> {
    pub model: &'a TargetModel<'a>,
    rules: Vec<Prepared<'a>>,
    solver: Solver<'a>,
    /// The conditions that [`Compiler::split`] has built.
    conditions: RefCell<HashMap<Asked, Condition>>,
    /// The same for [`Compiler::can_calculate`], for a rule, one of its numbers and how many
    /// constants there are. The rule is only there so that an error names the right one.
    validities: RefCell<HashMap<(usize, Number, usize), Condition>>,
    /// For a test: [`Compiler::why_hidden`] searches for all constants at once even if an
    /// example is enough.
    asks_everything: bool,
    /// What the search for one example may take in [`Compiler::why_hidden`]. Only a test changes
    /// it.
    most_steps_for_example: usize,
    /// See [`Compiler::set_limits`].
    limits: Cell<[usize; 2]>,
}

/// Everything that a condition on constants depends on.
#[derive(PartialEq, Eq, Hash)]
struct Asked {
    /// The rule that must apply, if it is about one.
    rule: Option<usize>,
    /// From the [`Match`].
    constants: BTreeMap<String, Number>,
    conditions: Vec<Number>,
    /// How many unknown constants there are.
    unknowns: usize,
}

/// A case without a way, where one was left out because it needs more rewrites than
/// this and the compiler follow.
#[derive(Debug)]
pub struct Undecided {
    /// The rewrites that led to each other, the first one first.
    pub chain: Vec<String>,
    pub example: Constants,
}

/// Rewrites that lead back to each other, at least for some constants.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endless {
    /// Each one leads to the next, and the last one to the first.
    pub cycle: Vec<String>,
    /// Constants for which this happens.
    pub example: Constants,
}

impl Endless {
    /// What to tell the author of these rules.
    pub fn text(cycle: &[String]) -> String {
        let names: Vec<_> = cycle.iter().map(|name| format!("`{name}`")).collect();
        match &names[..] {
            [name] => format!("the rewrite {name} leads back to itself"),
            _ => format!(
                "the rewrites {} lead back to each other, in this order",
                names.join(", ")
            ),
        }
    }
}

/// What happens to a tree.
#[derive(Debug, Default)]
pub struct Answer {
    /// Constants for which no rule helps, in one example for each case.
    pub failed: Vec<Constants>,
    /// The first rewrites that lead back to each other, if `failed` has something. They can
    /// be the reason.
    pub endless: Option<Endless>,
    /// Where there is no way, but some rewrites were not followed any further.
    pub undecided: Vec<Undecided>,
    /// Why the search has no answer at all, if it gave up. Then the rest is empty.
    pub gave_up: Option<String>,
    /// Whether it needs a branch around a copy.
    pub uses_branch: bool,
    /// Whether it cannot have such a branch, because registers are allocated already. If
    /// `failed` has something, this can be the reason.
    pub lacks_late_branch: bool,
    /// Rules that match, but nobody knows whether they may move the stack pointer. So the
    /// compiler does not use them for that.
    pub unanswered: BTreeSet<usize>,
    /// If the tree has no unknown constants: the rules whose instructions the
    /// compiler inserts, in this order, and `None` for a branch around a copy.
    /// `Compiler::rules` has them in the same order. A test compares this with
    /// the compiler.
    pub used: Vec<Option<usize>>,
    /// Only from [`Compiler::frame_values`]: the most new values at once, and constants
    /// for which this many are needed.
    pub most: Option<(AtOnce, Constants)>,
}

/// What a selector may do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Mode {
    makes_registers: bool,
    is_allocated: bool,
    /// The operation that uses the stack frame, if the program is one. Then
    /// copies, operations on registers that can still be chosen, and other
    /// operations on the stack frame count as done, because other entries of the
    /// list are about them.
    frame_access: Option<Operation>,
    is_copying: bool,
    stage: Stage,
    /// Whether to count how many values there are at once.
    counts_values: bool,
}

/// One use of the compiler's rules.
struct Selector<'c> {
    compiler: &'c Compiler<'c>,
    /// Which rules there are.
    is_used: &'c [bool],
    mode: Mode,
    next_register: u32,
    /// The rewrites that led to the current operation.
    rewrites: Vec<Followed>,
    /// The first rewrites that lead back to each other.
    endless: Option<Endless>,
    /// The first rewrites that were too many inside each other.
    limited: Option<Vec<String>>,
    /// Whether operations with an entry of their own count as done in a frame access. To count
    /// the values that it needs, each must be written, and also the way must be one that can be.
    stops_at_entries: bool,
    /// Whether a last resort only needed rules for a branch and a copy.
    lacks_branch: bool,
    /// Whether to go on as if there were some, see [`Selector::add_branch`].
    assumes_branch: bool,
    answer: Answer,
    search: Search,
}

/// A rewrite, and how many operations were open when it was followed.
struct Followed {
    index: usize,
    open: usize,
}

fn value_in(slot: Option<Register>) -> Rc<Tree> {
    Rc::new(Tree::Value(slot.expect("all slots are filled")))
}

/// The operation that calculates a tree.
fn root_of(tree: &Rc<Tree>) -> Rc<Tree> {
    match **tree {
        Tree::Operation(..) => tree.clone(),
        Tree::Value(_) => copy_of(tree),
        _ => Rc::new(Tree::Operation(Operation::Value, vec![tree.clone()])),
    }
}

fn copy_of(value: &Rc<Tree>) -> Rc<Tree> {
    Rc::new(Tree::Operation(Operation::Copy, vec![value.clone()]))
}

fn changes_what_it_reads(prepared: &Prepared) -> String {
    let name = &prepared.rule.name;
    format!("`{name}` changes a register that it also reads")
}

impl<'a> Prepared<'a> {
    /// `passed` has the fixed registers that can be in use between the instructions
    /// of a rule after LLVM has expanded it.
    fn new(
        model: &TargetModel,
        rules: &'a RuleSet,
        (cost, rule): (RuleCost, &'a Rule),
        passed: &[ArchitecturalRegister],
    ) -> Result<Self, String> {
        let mut open = vec![&rule.pattern];
        let mut next = 0;
        while let Some(&node) = open.get(next) {
            if let Node::Operation(_, operands) = node {
                open.extend(operands);
            }
            next += 1;
        }
        let commutes = |node: &&Node| matches!(node, Node::Operation(o, _) if o.commutes());
        let commuting = open.into_iter().filter(commutes);
        let slots = rule.slots();
        let registers = Registers::new(model, rule)?;
        let pseudo = Pseudo::new(model, rule, &slots, &registers)?;
        let told = pseudo.iter().flat_map(|pseudo| &pseudo.overlaps);
        let changes = rule.changes(model);
        let is_passed = |register| passed.contains(register);
        let sp = model.abi.registers.stack_pointer;
        Ok(Self {
            overlaps: registers.overlaps().iter().chain(told).cloned().collect(),
            inputs: registers.input_classes().map(<[_]>::to_vec).collect(),
            result: registers.result_class().map(<[_]>::to_vec),
            latest: if pseudo.is_some() {
                Stage::BeforeExpansion
            } else if changes.iter().any(is_passed) {
                Stage::DuringExpansion
            } else if !changes.is_empty() {
                Stage::AfterExpansion
            } else {
                Stage::InsideRule
            },
            rule,
            position: rules.position(rule),
            cost,
            slots,
            additional_for_sp: registers.additional_with_result_in(sp, model, rule)?,
            pseudo,
            commuting: commuting.map(|node| node as *const Node).collect(),
        })
    }

    fn register_of(&self, place: &Place, slots: &[Option<Register>]) -> Option<Register> {
        match place {
            Place::Virtual(name) => slots[self.slots.index(name)],
            Place::Fixed(register) => Some(Register::Physical(*register)),
        }
    }

    /// `shareOperand`: whether two slots always have the same register.
    fn share_operand(&self, a: usize, b: usize) -> bool {
        let operands = self.pseudo.as_ref().map(|pseudo| &pseudo.operands);
        a == b || operands.is_some_and(|operands| operands[a] == operands[b])
    }

    /// `setSlot`
    fn set_slot(&self, slot: usize, register: Register, slots: &mut [Option<Register>]) {
        for (other, place) in slots.iter_mut().enumerate() {
            if self.share_operand(slot, other) {
                *place = Some(register);
            }
        }
    }

    /// Whether every instruction that uses the slot, or one that shares its operand,
    /// can name the register.
    fn allows(&self, model: &TargetModel, slot: &str, register: Register) -> bool {
        let Register::Physical(register) = register else {
            return true;
        };
        let slot = self.slots.index(slot);
        let is_slot = |place: &Option<Place>| match place {
            Some(Place::Virtual(name)) => self.share_operand(slot, self.slots.index(name)),
            _ => false,
        };
        self.rule.steps().iter().all(|step| {
            let facts = &model.instructions[step.form].operands;
            step.operands.iter().zip(facts).all(|(operand, facts)| {
                let Operand::Register { input, output } = operand else {
                    return true;
                };
                let uses = is_slot(input) || is_slot(output);
                !uses || facts.registers.iter().any(|(_, named)| *named == register)
            })
        })
    }

    /// Whether the rule is right with these registers. Slots without one do not
    /// count.
    fn keeps_apart(&self, model: &TargetModel, slots: &[Option<Register>]) -> bool {
        let register = |place: &Place| self.register_of(place, slots);
        let is_distinct = |step: &Step| {
            let mut pairs = model.syntax.forms[step.form].distinct.iter();
            !pairs.any(|pair| {
                let [a, b] = pair.map(|operand| step.operands[operand].register());
                let [a, b] = [a, b].map(|place| place.and_then(register));
                a.is_some() && a == b
            })
        };
        let is_destroyed = |overlap: &Overlap| {
            let written = register(&overlap.written);
            written.is_some()
                && written == register(&overlap.other)
                && written != overlap.copied.as_ref().and_then(register)
        };
        self.rule.steps().iter().all(is_distinct) && !self.overlaps.iter().any(is_destroyed)
    }

    /// Every way in which the pattern can stand for a tree, in the order in which
    /// the compiler tries them. `program` has the parts of the tree that the compiler has
    /// not made itself.
    fn matches(&self, root: &Rc<Tree>, program: &Program) -> Result<Vec<Match>, String> {
        let mut matches = vec![];
        for swaps in 0..1u32 << self.commuting.len() {
            let start = vec![Match::default()];
            matches.extend(self.match_node(&self.rule.pattern, root, program, swaps, start)?);
        }
        Ok(matches)
    }

    /// Continues each of the matches so far with one more node.
    fn match_node(
        &self,
        pattern: &Node,
        tree: &Rc<Tree>,
        program: &Program,
        swaps: u32,
        so_far: Vec<Match>,
    ) -> Result<Vec<Match>, String> {
        let is_target = matches!(**tree, Tree::Symbol | Tree::Label);
        let mut found = so_far;
        match pattern {
            Node::Operation(wanted, patterns) => {
                let index = self
                    .commuting
                    .iter()
                    .position(|node| std::ptr::eq(*node, pattern));
                let mut swap = index.is_some_and(|index| swaps >> index & 1 == 1);
                let mut operands = match &**tree {
                    Tree::Operation(operation, operands) if operation == wanted => operands.clone(),
                    // Tried without swapping.
                    _ if swap => return Ok(vec![]),
                    Tree::Operation(operation, operands) if operation.swapped() == *wanted => {
                        swap = true;
                        operands.clone()
                    }
                    // Any address can have an offset of 0.
                    _ if *wanted == ADD
                        && !is_target
                        && matches!(patterns[1], Node::Constant(_)) =>
                    {
                        vec![tree.clone(), Tree::small(0)]
                    }
                    _ => return Ok(vec![]),
                };
                if swap {
                    operands.swap(0, 1);
                }
                for (pattern, operand) in patterns.iter().zip(&operands) {
                    found = self.match_node(pattern, operand, program, swaps, found)?;
                }
            }
            Node::Register(name) => {
                if is_target {
                    return Ok(vec![]);
                }
                // An offset of 0 is left out. The compiler does this only for additions
                // that it makes itself: one in the program has a register, and its
                // instructions are there anyway.
                let mut choices = vec![(None, tree.clone())];
                if let Some((base, offset)) = with_offset(tree)
                    && !program.has(tree)
                {
                    let is_zero = equal(offset, &Number::Literal(0));
                    let is_other = equal(&is_zero, &Number::Literal(0));
                    choices = vec![
                        (Some(is_zero), base.clone()),
                        (Some(is_other), tree.clone()),
                    ];
                }
                let mut next = vec![];
                for one in found {
                    for (condition, tree) in &choices {
                        let mut one = one.clone();
                        one.conditions.extend(condition.clone());
                        match one.values.get(name).cloned() {
                            None => {
                                one.values.insert(name.clone(), tree.clone());
                            }
                            Some(value) => match (&*value, &**tree) {
                                _ if program.is_same_node(&value, tree) => {}
                                (Tree::Constant(a), Tree::Constant(b)) => {
                                    one.conditions.push(equal(a, b));
                                }
                                _ => continue,
                            },
                        }
                        next.push(one);
                    }
                }
                found = next;
            }
            Node::Constant(name) => {
                let Tree::Constant(number) = &**tree else {
                    return Ok(vec![]);
                };
                for one in &mut found {
                    one.constants.insert(name.clone(), number.clone());
                }
            }
            Node::Number(wanted) => {
                let Tree::Constant(number) = &**tree else {
                    return Ok(vec![]);
                };
                for one in &mut found {
                    one.conditions.push(equal(number, wanted));
                }
            }
            Node::Fixed(wanted) => match **tree {
                Tree::Value(Register::Physical(register)) if register == *wanted => {}
                _ => return Ok(vec![]),
            },
            Node::Symbol(_) if !matches!(**tree, Tree::Symbol) => return Ok(vec![]),
            Node::Label(_) if !matches!(**tree, Tree::Label) => return Ok(vec![]),
            Node::Symbol(_) | Node::Label(_) => {}
        }
        // Without those that no constants can meet, and conditions that all do.
        let mut error = None;
        found.retain_mut(|one| {
            one.conditions
                .retain(|c| c.has_constants() || !is_true(c, &mut error));
            one.conditions.iter().all(Number::has_constants)
        });
        error.map_or(Ok(found), Err)
    }
}

/// The parts of an addition of a constant, whose offset can be 0.
fn with_offset(tree: &Tree) -> Option<(&Rc<Tree>, &Number)> {
    match tree {
        Tree::Operation(ADD, operands) => match &*operands[1] {
            Tree::Constant(offset) => Some((&operands[0], offset)),
            _ => None,
        },
        _ => None,
    }
}

/// The value of a condition without constants.
fn is_true(condition: &Number, error: &mut Option<String>) -> bool {
    match condition.evaluate(&Constants::new()) {
        Ok(value) => value != 0,
        Err(problem) => {
            *error = Some(problem);
            false
        }
    }
}

impl<'a> Compiler<'a> {
    /// The first question to the solver that had no answer, see [`Solver::failure`].
    pub fn failure(&self) -> Option<Failure> {
        self.solver.failure()
    }

    /// See [`Solver::fail`].
    pub fn fail(&self, failure: Failure) -> String {
        self.solver.fail(failure)
    }

    #[cfg(test)]
    pub fn set_question_limit(&mut self, limit: std::time::Duration) {
        self.solver.set_limit(limit);
    }

    #[cfg(test)]
    pub fn ask_everything(&mut self) {
        self.asks_everything = true;
    }

    /// See [`Solver::check_facts`].
    #[cfg(test)]
    pub fn check_facts(&mut self) {
        self.solver.check_facts();
    }

    /// For a test: no search for an example finds an answer.
    #[cfg(test)]
    pub fn give_up_on_examples(&mut self) {
        self.most_steps_for_example = 0;
    }

    /// For tests: how many steps a search may have, and how many rewrites inside each other.
    pub fn set_limits(&self, steps: usize, rewrites: usize) {
        self.limits.set([steps, rewrites]);
    }

    /// For one set of rules alone.
    pub fn new(model: &'a TargetModel<'a>, rules: &'a RuleSet) -> Result<Self, String> {
        Self::with_cases(&KnownCases::new(model), rules)
    }

    /// The same, but it asks the solver nothing that is known already, and others can use its
    /// answers.
    pub fn with_cases(cases: &Arc<KnownCases<'a>>, rules: &'a RuleSet) -> Result<Self, String> {
        let model = cases.model;
        let is_passing = |rule: &&Rule| {
            let is_branch = matches!(rule.pattern, Node::Operation(Operation::Branch, _));
            rule.is_pseudo(model) && !is_branch
        };
        let passing = rules.rules.iter().filter(is_passing);
        let passed: Vec<_> = passing.flat_map(|rule| rule.changes(model)).collect();
        let prepared = rules.with_costs(model)?.into_iter().map(|rule| {
            let prepared = Prepared::new(model, rules, rule, &passed);
            prepared.map_err(|error| format!("{}: {error}", rule.1.name))
        });
        Ok(Self {
            model,
            rules: prepared.collect::<Result<_, _>>()?,
            solver: Solver::new(Arc::clone(cases)),
            conditions: RefCell::default(),
            validities: RefCell::default(),
            asks_everything: false,
            most_steps_for_example: MAX_STEPS_FOR_WARNING,
            limits: Cell::new([MAX_STEPS, MAX_REWRITES]),
        })
    }

    /// The rules in the order in which the compiler tries them. Functions that
    /// take a list of the rules in use have one item for each of these.
    pub fn rules(&self) -> impl Iterator<Item = &'a Rule> {
        self.rules.iter().map(|prepared| prepared.rule)
    }

    /// The same rules in the order of their file, which decides between two that cost the same.
    pub fn rules_of_file(&self) -> Vec<&'a Rule> {
        let mut rules: Vec<_> = self.rules.iter().collect();
        rules.sort_by_key(|prepared| prepared.position);
        rules.into_iter().map(|prepared| prepared.rule).collect()
    }

    /// Allocatable registers, in the ABI's order. Of those that all rules treat
    /// alike, only the first two, because no question needs more.
    pub fn representatives(&self) -> Vec<ArchitecturalRegister> {
        let roles = self.model.abi.registers.roles.iter();
        let registers = roles.map(|role| role.register);
        let registers = registers.filter(|register| self.model.is_allocatable(*register));
        let mut kinds = BTreeMap::<Vec<bool>, usize>::new();
        let mut kept = vec![];
        for register in registers {
            let mut kind = vec![];
            for Prepared { rule, overlaps, .. } in &self.rules {
                let is_this = |place: &Place| *place == Place::Fixed(register);
                kind.push(rule.into == Some(register));
                rule.pattern.visit(&mut |node| {
                    kind.push(matches!(node, Node::Fixed(fixed) if *fixed == register));
                });
                let places = overlaps.iter().flat_map(|o| [&o.written, &o.other]);
                kind.extend(places.map(is_this));
                for step in rule.steps() {
                    let facts = &self.model.instructions[step.form].operands;
                    for (operand, facts) in step.operands.iter().zip(facts) {
                        if let Operand::Register { input, output } = operand {
                            let places = [input, output].into_iter().flatten();
                            kind.extend(places.map(is_this));
                            let mut named = facts.registers.iter();
                            kind.push(named.any(|(_, named)| *named == register));
                        }
                    }
                }
            }
            let count = kinds.entry(kind).or_default();
            *count += 1;
            if *count <= 2 {
                kept.push(register);
            }
        }
        kept
    }

    /// Selects instructions for a tree, for all values of its `constants` unknown
    /// constants that meet a condition. A fixed `result` is where its value must
    /// go. An error is a reason why this can never work.
    pub fn select(
        &self,
        is_used: &[bool],
        tree: Tree,
        constants: usize,
        limits: Option<&Number>,
        result: Option<ArchitecturalRegister>,
        free: &Free,
    ) -> Result<Answer, String> {
        let tree = Rc::new(tree);
        let mut selector = self.selector(is_used, &tree, &[], free);
        let path = everything(constants);
        let path = match limits {
            Some(limits) => {
                let [path, _] = selector.split(path, limits)?;
                path.ok_or("no constants meet the condition")?
            }
            None => path,
        };
        let mut outcome = match selector.run(&tree, result, path) {
            Ok(outcome) => outcome,
            error => return selector.answer(&tree, error),
        };
        // Only for what has no way otherwise, because nobody knows what this branch costs.
        if selector.lacks_branch {
            selector.assumes_branch = true;
            for state in std::mem::take(&mut outcome.failed) {
                match selector.run(&tree, result, state.path) {
                    Ok(more) => outcome.extend(more),
                    error => return selector.answer(&tree, error),
                }
            }
        }
        selector.answer(&tree, Ok(outcome))
    }

    /// Counts the new values that the instructions for an access to the stack frame need
    /// at the same time, with everything that they are made of. `failed` also has cases
    /// that other entries of the work list are about.
    pub fn frame_values(
        &self,
        is_used: &[bool],
        tree: Tree,
        constants: usize,
        result: Option<ArchitecturalRegister>,
    ) -> Result<Answer, String> {
        let tree = Rc::new(tree);
        let mut selector = self.selector(is_used, &tree, &[], &Free::New { is_allocated: true });
        selector.mode.counts_values = true;
        selector.stops_at_entries = false;
        selector.search.named = usize::MAX;
        let outcome = selector.run(&tree, result, everything(constants));
        selector.answer(&tree, outcome)
    }

    /// For which constants there is a way at all, for any registers. This is much faster than
    /// [`Compiler::select`] if a tree has several unknown constants: the costs of each one
    /// can depend on its value, and then every combination is a case of its own.
    pub fn has_way(
        &self,
        is_used: &[bool],
        tree: Tree,
        constants: usize,
    ) -> Result<Answer, String> {
        let free = Free::New {
            is_allocated: false,
        };
        let tree = Rc::new(tree);
        let mut selector = self.selector(is_used, &tree, &[], &free);
        selector.search.takes_any = true;
        let outcome = selector.run(&tree, None, everything(constants));
        selector.answer(&tree, outcome)
    }

    /// Rewrites that lead back to each other, if a tree leads to some. An error says why the
    /// search gave up before it found any. Then nobody knows whether there are some.
    pub fn endless(
        &self,
        tree: Tree,
        constants: usize,
        result: Option<ArchitecturalRegister>,
    ) -> Result<Option<Endless>, String> {
        let free = Free::New {
            is_allocated: false,
        };
        let is_used = vec![true; self.rules.len()];
        let tree = Rc::new(tree);
        let mut selector = self.selector(&is_used, &tree, &[], &free);
        // As soon as something has a way, the compiler does not need to go around. So these
        // rewrites are refused only if no other rule has one.
        selector.search.takes_any = true;
        selector.search.most_steps = MAX_STEPS_FOR_CYCLES;
        // An error says nothing against what came before it. One that is no limit of the search
        // is about the rules or the solver, and the caller hears of it elsewhere.
        let _ = selector.run(&tree, result, everything(constants));
        match (selector.endless, selector.search.gave_up) {
            (None, Some(why)) => Err(why),
            (endless, _) => Ok(endless),
        }
    }

    /// `shared` is as in [`Compiler::costs`]. The caller must keep the tree, see [`Program`].
    fn selector<'c>(
        &'c self,
        is_used: &'c [bool],
        tree: &Rc<Tree>,
        shared: &[Rc<Tree>],
        free: &Free,
    ) -> Selector<'c> {
        let (makes_registers, is_allocated, stage) = match free {
            Free::New { is_allocated } => (true, *is_allocated, Stage::BeforeExpansion),
            Free::Only(_, stage) => (false, true, *stage),
        };
        Selector {
            compiler: self,
            is_used,
            mode: Mode {
                makes_registers,
                is_allocated,
                frame_access: tree.root().filter(|_| is_allocated),
                is_copying: false,
                stage,
                counts_values: false,
            },
            next_register: 1 << 16,
            rewrites: vec![],
            endless: None,
            limited: None,
            stops_at_entries: true,
            lacks_branch: false,
            assumes_branch: false,
            answer: Answer::default(),
            search: Search::new(
                match is_allocated {
                    // The compiler makes an access to the stack frame itself.
                    true => Program::default(),
                    false => Program::new(tree, shared),
                },
                tree.has_unknown(),
                match free {
                    Free::New { .. } => vec![],
                    Free::Only(registers, _) => registers.clone(),
                },
                self.limits.get(),
            ),
        }
    }

    /// The program that a rule's pattern describes, with a register of its own for
    /// each name, and the names of its unknown constants. `known` has names of
    /// registers with a constant instead, such as `$a`.
    pub fn program(&self, index: usize, known: &[String]) -> Result<(Tree, Vec<String>), String> {
        let pattern = &self.rules[index].rule.pattern;
        let mut constants = known.to_vec();
        pattern.visit(&mut |node| {
            if let Node::Constant(name) = node {
                constants.push(name.clone());
            }
        });
        let slots = &self.rules[index].slots.names;
        Ok((tree_of(pattern, &constants, slots)?, constants))
    }

    /// Why the compiler never uses a rule for the program that its pattern
    /// describes, if it does not, beside the rules that can be used wherever it can, and
    /// also beside all of them (Q650). If one of the two needs too many steps, or has no way at
    /// all, nobody hears about it.
    pub fn why_hidden(&self, index: usize) -> Result<Option<String>, String> {
        let prepared = &self.rules[index];
        let (tree, path) = self.own_program(index)?;
        let tree = Rc::new(tree);
        let Some(path) = path else {
            return Ok(Some("no constants meet its conditions".into()));
        };
        // The rules that the best ways start with, for these constants of the path. The last
        // resort of the compiler is none of them.
        let best = |left: &mut usize, is_used: &[bool], tree: &Rc<Tree>, path: Path| {
            let free = Free::New {
                is_allocated: false,
            };
            let mut selector = self.selector(is_used, tree, &[], &free);
            selector.search.named = 1;
            selector.search.most_steps = *left;
            let outcome = selector.run(tree, prepared.rule.into, path);
            *left = left.saturating_sub(selector.search.steps);
            let outcome = match outcome {
                // Nobody knows, so there is nothing to warn about.
                Err(_) if selector.search.gave_up.is_some() => return Ok(None),
                outcome => outcome?,
            };
            let first = outcome.done.iter().map(|state| {
                let chosen = state.searched.outermost;
                chosen.map(|chosen| chosen.rule)
            });
            Ok::<_, String>(Some(first.collect::<BTreeSet<_>>()))
        };
        let is_needed = |best: &Option<BTreeSet<_>>| {
            let is_best = |best: &BTreeSet<_>| best.contains(&Some(index));
            best.as_ref().is_none_or(is_best)
        };
        // None if the rule is needed beside these rules, or if nobody knows. Otherwise what the
        // best ways start with, and the steps that are left. Each list of rules has the whole limit.
        let without = |is_used: &[bool]| {
            let mut left = MAX_STEPS_FOR_WARNING;
            // Most rules are the best for an example, and this needs no solver.
            if !self.asks_everything {
                for example in path.examples() {
                    let known = Rc::new(with_values(&tree, example)?);
                    if is_needed(&best(&mut left, is_used, &known, everything(0))?) {
                        return Ok(None);
                    }
                }
            }
            let found = best(&mut left, is_used, &tree, path.clone())?;
            // No way at all is not a better one. A `rewrite` has none if the rules for its result
            // do not count (Q643).
            let found = found.filter(|best| !best.is_empty() && !best.contains(&Some(index)));
            Ok::<_, String>(found.map(|found| (found, left)))
        };
        let lists = self.compared_with(index);
        let Some((found, mut left)) = without(&lists[0])? else {
            return Ok(None);
        };
        for all in &lists[1..] {
            if without(all)?.is_none() {
                return Ok(None);
            }
        }
        if self.can_reverse(index)? {
            return Ok(None);
        }
        // The names are of rules that can be used wherever this one can.
        let is_used = &lists[0];
        let found: Option<Vec<_>> = found.into_iter().collect();
        let mut rules = found.unwrap_or_default();
        // Each constant has its best rule, but one of them can be better than this one for all
        // constants. If the search gives up, all of them are still right.
        if rules.len() > 1 {
            // This rule applies to all of them: [`Self::split_by_own`] has calculated that.
            let examples = path.examples().take(MAX_EXAMPLES_FOR_WARNING);
            let examples = examples.filter_map(|example| with_values(&tree, example).ok());
            let examples: Vec<_> = examples.map(Rc::new).collect();
            // Whether the best way for one of the examples starts with another rule. Then this
            // rule is not the best for all constants, and the long search would say the same: of
            // two ways that cost the same, both take the one whose rule is first in the file
            // (`Way::position`). Without a way or an answer, an example says nothing. Each search
            // has the limit of a whole warning, and its steps do not count for the warning.
            let is_beaten = |is_used: &[bool], rule| {
                examples.iter().any(|known| {
                    let mut left = self.most_steps_for_example;
                    let is_other = |first: &Option<usize>| first.is_some_and(|first| first != rule);
                    match best(&mut left, is_used, known, everything(0)) {
                        Ok(Some(first)) => !first.is_empty() && first.iter().all(is_other),
                        Ok(None) | Err(_) => false,
                    }
                })
            };
            for rule in rules.clone() {
                let is_other = |other| other != rule && rules.contains(&other);
                let used = is_used.iter().enumerate();
                let used: Vec<_> = used.map(|(at, is)| *is && !is_other(at)).collect();
                if !self.asks_everything && is_beaten(&used, rule) {
                    continue;
                }
                if best(&mut left, &used, &tree, path.clone())? == Some([Some(rule)].into()) {
                    rules = vec![rule];
                    break;
                }
            }
        }
        rules.sort_by_key(|rule| self.rules[*rule].position);
        let names = rules.iter().map(|rule| &self.rules[*rule].rule.name);
        let names: Vec<_> = names.map(|name| format!("`{name}`")).collect();
        let with = match names.len() {
            // The compiler writes it without a rule for it.
            0 => String::new(),
            1 => format!(", with the rule {}", names[0]),
            _ => format!(", with one of the rules {}", names.join(", ")),
        };
        Ok(Some(format!(
            "there is always a better way without it{with}"
        )))
    }

    /// The program that a rule's pattern describes, and for which constants the rule
    /// applies to it, if there are any.
    fn own_program(&self, index: usize) -> Result<(Tree, Option<Path>), String> {
        let (tree, constants) = self.program(index, &[])?;
        let path = everything(constants.len());
        let [path, _] = self.split_by_own(path, index, &constants)?;
        Ok((tree, path))
    }

    /// The part of the path for which a rule applies to its own program, whose
    /// constants have these names in the rule.
    fn split_by_own(
        &self,
        path: Path,
        index: usize,
        constants: &[String],
    ) -> Result<[Option<Path>; 2], String> {
        let own = Match {
            constants: own_constants(constants),
            ..Match::default()
        };
        self.split_by_rule(path, index, &own)
    }

    /// Whether each number of a rewrite can be calculated wherever it applies. A shift by too
    /// much would stop the compiler. The prover asks this about each rule too, and this finds
    /// it before a proof.
    pub fn check_numbers(&self, index: usize) -> Result<(), String> {
        let Action::Rewrite(replacement) = &self.rules[index].rule.action else {
            return Ok(());
        };
        let (_, constants) = self.program(index, &[])?;
        let (_, Some(path)) = self.own_program(index)? else {
            return Ok(());
        };
        let numbers = numbers_of(replacement, &own_constants(&constants));
        self.can_calculate(index, &numbers, &path)
    }

    /// The same for the numbers of one replacement, for some constants of the program.
    fn can_calculate(&self, index: usize, numbers: &[Number], path: &Path) -> Result<(), String> {
        let name = &self.rules[index].rule.name;
        for number in numbers {
            let question = format!("for which constants the rewrite `{name}` can be calculated");
            let is_valid = self.validity(index, number, path.example().len(), &question)?;
            let [_, invalid] = self.solver.split(path.clone(), &is_valid, &question)?;
            if invalid.is_some() {
                return Err(format!(
                    "`{name}` shifts a number by less than 0 or more than 63"
                ));
            }
        }
        Ok(())
    }

    /// The condition that a number of a rule can be calculated.
    fn validity(
        &self,
        rule: usize,
        number: &Number,
        count: usize,
        question: &str,
    ) -> Result<Condition, String> {
        let asked = (rule, number.clone(), count);
        if let Some(known) = self.validities.borrow().get(&asked) {
            return Ok(known.clone());
        }
        let is_valid = number.calculated(&unknowns(count))?.is_valid;
        let number = number.clone();
        let condition = (self.solver).condition(is_valid, count, question, move |_, example| {
            number.evaluate(example).is_ok()
        });
        let mut known = self.validities.borrow_mut();
        Ok(known.entry(asked).or_insert(condition).clone())
    }

    /// Whether `RuleSelector::oppositeBranch` can take the rule. It does when LLVM
    /// turns around a branch that another rule selected. This leaves out its
    /// conditions on registers, so it is only good enough for a warning.
    fn can_reverse(&self, index: usize) -> Result<bool, String> {
        let is_select = |rule: &Prepared| match rule.rule.action {
            Action::Select(_) => true,
            Action::Rewrite(_) | Action::Combine(_) => false,
        };
        let (tree, Some(path)) = self.own_program(index)? else {
            return Ok(false);
        };
        if tree.root() != Some(Operation::Branch) || !is_select(&self.rules[index]) {
            return Ok(false);
        }
        let reversed = reversed(&tree);
        for (other, prepared) in self.rules.iter().enumerate() {
            if !prepared.rule.serves(Operation::Branch) || !is_select(prepared) {
                continue;
            }
            let (tree, constants) = self.program(other, &[])?;
            if tree == reversed
                && let [Some(_), _] = self.split_by_own(path.clone(), other, &constants)?
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The part of the path for which a rule applies to a tree that its pattern
    /// can stand for, and the rest.
    fn split_by_rule(
        &self,
        path: Path,
        index: usize,
        found: &Match,
    ) -> Result<[Option<Path>; 2], String> {
        let name = &self.rules[index].rule.name;
        let question = format!("for which constants the rule `{name}` applies");
        self.split(path, found, Some(index), &question)
    }

    /// The part of the path that meets the conditions of a match, and where a rule, if
    /// there is one, applies to the constants that it found, and the rest.
    fn split(
        &self,
        path: Path,
        found: &Match,
        rule: Option<usize>,
        question: &str,
    ) -> Result<[Option<Path>; 2], String> {
        let is_known = !found.constants.values().any(Number::has_constants);
        if is_known && found.conditions.is_empty() {
            let rule = rule.map(|index| self.rules[index].rule);
            return Ok(
                match holds(self.model, &found.constants, &[], rule, path.example()) {
                    true => [Some(path), None],
                    false => [None, Some(path)],
                },
            );
        }
        let condition = self.condition(found, rule, path.example().len(), question)?;
        self.solver.split(path, &condition, question)
    }

    /// What [`Self::split`] asks for this many unknown constants. It is large for some
    /// rules, and many questions have the same.
    fn condition(
        &self,
        found: &Match,
        rule: Option<usize>,
        count: usize,
        question: &str,
    ) -> Result<Condition, String> {
        let asked = Asked {
            rule,
            constants: found.constants.clone(),
            conditions: found.conditions.clone(),
            unknowns: count,
        };
        if let Some(known) = self.conditions.borrow().get(&asked) {
            return Ok(known.clone());
        }
        let unknowns = unknowns(count);
        let mut conditions = vec![];
        for condition in &found.conditions {
            let Calculated { is_valid, value } = condition.calculated(&unknowns)?;
            conditions.extend([is_valid, negate(same(value, constant(0, 64)))]);
        }
        let mut constants = Unknowns::new();
        for (name, number) in &found.constants {
            let Calculated { is_valid, value } = number.calculated(&unknowns)?;
            conditions.push(is_valid);
            constants.insert(name.clone(), extract(value, 31, 0));
        }
        if let Some(index) = rule {
            let rule = self.rules[index].rule;
            conditions.push(rule.applicability(self.model, &constants)?);
        }
        let rule = rule.map(|index| self.rules[index].rule.clone());
        let (constants, own) = (found.constants.clone(), found.conditions.clone());
        let condition = all(conditions);
        let condition =
            (self.solver).condition(condition, count, question, move |model, example| {
                holds(model, &constants, &own, rule.as_ref(), example)
            });
        let mut known = self.conditions.borrow_mut();
        Ok(known.entry(asked).or_insert(condition).clone())
    }
}

/// Whether these values of the program's constants meet the conditions of a match, and a rule,
/// if there is one, applies to the constants that it found.
fn holds(
    model: &TargetModel,
    constants: &BTreeMap<String, Number>,
    conditions: &[Number],
    rule: Option<&Rule>,
    example: &Constants,
) -> bool {
    let is_met = |c: &Number| c.evaluate(example).is_ok_and(|value| value != 0);
    let applies = |constants: &Constants| {
        rule.is_none_or(|rule| rule.applies(model, constants).unwrap_or(false))
    };
    let constants = constants.iter().map(|(name, number)| {
        let value = number.evaluate(example).ok()?;
        Some((name.clone(), value))
    });
    let constants: Option<Constants> = constants.collect();
    conditions.iter().all(is_met) && constants.as_ref().is_some_and(applies)
}

/// See [`Compiler::program`].
fn tree_of(pattern: &Node, constants: &[String], slots: &[String]) -> Result<Tree, String> {
    let position = |names: &[String], name: &str| names.iter().position(|other| other == name);
    Ok(match pattern {
        Node::Operation(operation, operands) => {
            let operands = operands.iter();
            let operands = operands.map(|operand| tree_of(operand, constants, slots));
            Tree::operation(*operation, operands.collect::<Result<Vec<_>, _>>()?)
        }
        Node::Register(name) => match position(constants, &format!("${name}")) {
            Some(index) => Tree::unknown(index),
            None => {
                let slot = position(slots, name).expect("the pattern has it");
                Tree::Value(Register::Virtual(slot as u32))
            }
        },
        Node::Constant(name) => {
            Tree::unknown(position(constants, name).expect("the pattern has it"))
        }
        Node::Fixed(register) => Tree::Value(Register::Physical(*register)),
        Node::Number(number) => Tree::constant(number.clone())?,
        Node::Symbol(_) => Tree::Symbol,
        Node::Label(_) => Tree::Label,
    })
}

/// The same tree for these values of its constants.
fn with_values(tree: &Tree, values: &Constants) -> Result<Tree, String> {
    Ok(match tree {
        Tree::Operation(operation, operands) => {
            let operands = operands.iter().map(|operand| with_values(operand, values));
            Tree::operation(*operation, operands.collect::<Result<Vec<_>, _>>()?)
        }
        Tree::Constant(number) => Tree::Constant(literal(number.evaluate(values)?)),
        Tree::Value(_) | Tree::Symbol | Tree::Label => tree.clone(),
    })
}

/// The pseudo-instruction for a rule, once every slot has a register.
fn pseudo_inserted(
    prepared: &Prepared,
    pseudo: &Pseudo,
    rule: usize,
    slots: &[Option<Register>],
) -> Inserted {
    let writes = pseudo.outs.iter().enumerate().map(|(operand, out)| {
        let mut operands = pseudo.operands.iter();
        let slot = operands.position(|other| *other == operand);
        Written {
            register: slots[slot.expect("every output has a slot")].expect("it is filled"),
            is_early: out.is_early_clobber,
        }
    });
    Inserted {
        rule,
        writes: writes.collect(),
        reads: slots[..prepared.slots.inputs]
            .iter()
            .flatten()
            .copied()
            .collect(),
    }
}

/// An instruction of a rule without a pseudo-instruction, once every slot has a register.
/// An operand that it changes was copied to the output's register before.
fn step_inserted(
    model: &TargetModel,
    prepared: &Prepared,
    step: &Step,
    rule: usize,
    slots: &[Option<Register>],
) -> Inserted {
    let register = |place| prepared.register_of(place, slots).expect("it is filled");
    let (mut reads, mut writes) = (vec![], vec![]);
    for (index, operand) in step.operands.iter().enumerate() {
        let Operand::Register { input, output } = operand else {
            continue;
        };
        if let Some(input) = input {
            reads.push(register(output.as_ref().unwrap_or(input)));
        }
        if let Some(output) = output {
            writes.push(Written {
                register: register(output),
                is_early: is_early_clobber(model, step, index),
            });
        }
    }
    Inserted {
        rule,
        reads,
        writes,
    }
}

impl Selector<'_> {
    /// What [`Compiler::select`] says about it.
    fn answer(self, tree: &Rc<Tree>, outcome: Result<Outcome, String>) -> Result<Answer, String> {
        let mut answer = self.answer;
        let outcome = match outcome {
            Err(_) if self.search.gave_up.is_some() => {
                return Ok(Answer {
                    gave_up: self.search.gave_up,
                    ..Answer::default()
                });
            }
            outcome => outcome?,
        };
        if let ([state], false) = (&*outcome.done, tree.has_unknown()) {
            answer.used = state.used.iter().collect();
        }
        let stored = match &**tree {
            Tree::Operation(Operation::Store(_), operands) => match *operands[1] {
                Tree::Value(register) => Some(register),
                _ => None,
            },
            _ => None,
        };
        for state in &outcome.done {
            answer.uses_branch |= state.searched.uses_branch;
            if self.mode.counts_values {
                let values = frame_values::count(&state.inserted, stored);
                let most = answer.most.as_ref();
                if most.is_none_or(|(most, _)| values.count > most.count) {
                    answer.most = Some((values, state.path.example().clone()));
                }
            }
        }
        for state in outcome.failed {
            let example = state.path.example().clone();
            match &self.limited {
                Some(chain) if state.searched.is_limited() => answer.undecided.push(Undecided {
                    chain: chain.clone(),
                    example,
                }),
                _ => answer.failed.push(example),
            }
        }
        if !answer.failed.is_empty() {
            answer.endless = self.endless;
        }
        Ok(answer)
    }

    /// The cheapest instructions for a whole tree.
    fn run(
        &mut self,
        tree: &Rc<Tree>,
        result: Option<ArchitecturalRegister>,
        path: Path,
    ) -> Result<Outcome, String> {
        let mut outcome = Outcome {
            done: vec![],
            failed: vec![State::new(path, self.search.free.clone())],
        };
        let makes_registers = self.mode.makes_registers;
        for (makes_new, saves_registers) in [(false, false), (true, false), (false, true)] {
            let is_tried = match (makes_new, saves_registers) {
                // `selectWithFew`: a way that needs no new register wins. This changes only
                // how many values there are.
                // It wins against a cheaper one too: there, each value can cost a place in
                // the stack frame.
                (false, false) => !makes_registers || self.mode.counts_values,
                (true, _) => makes_registers,
                // `select`: the cheapest way may take more registers than there are.
                // Then one that takes few of them is better than none.
                (false, true) => !makes_registers && !self.search.free.is_empty(),
            };
            if !is_tried {
                continue;
            }
            self.mode.makes_registers = makes_new;
            self.search.restart(saves_registers);
            for state in std::mem::take(&mut outcome.failed) {
                outcome.extend(self.select_root(tree, result, state.fresh())?);
            }
        }
        self.mode.makes_registers = makes_registers;
        Ok(outcome)
    }

    fn select_root(
        &mut self,
        tree: &Rc<Tree>,
        result: Option<ArchitecturalRegister>,
        state: State,
    ) -> Result<Outcome, String> {
        match **tree {
            Tree::Operation(Operation::Branch, _) => self.branch(tree, state),
            Tree::Operation(Operation::Store(_), _) => self.select(tree, None, state),
            _ => {
                let result = result.map_or_else(|| self.new_virtual(), Register::Physical);
                self.select(tree, Some(result), state)
            }
        }
    }

    /// The part of a path where a condition on its constants holds, and the rest.
    fn split(&self, path: Path, condition: &Number) -> Result<[Option<Path>; 2], String> {
        let found = Match {
            conditions: vec![condition.clone()],
            ..Match::default()
        };
        self.split_all(path, &found)
    }

    /// The same for the conditions of a match.
    fn split_all(&self, path: Path, found: &Match) -> Result<[Option<Path>; 2], String> {
        let compiler = self.compiler;
        let question = "for which constants the tree meets a condition of the compiler";
        compiler.split(path, found, None, question)
    }

    fn new_virtual(&mut self) -> Register {
        self.next_register += 1;
        Register::Virtual(self.next_register)
    }

    /// `newRegister`. None if none is left.
    fn new_register(&mut self, state: &mut State) -> Option<Register> {
        match self.mode.makes_registers {
            true => Some(self.new_virtual()),
            false if state.free.is_empty() => None,
            false => Some(Register::Physical(state.free.remove(0))),
        }
    }

    /// `RuleSelector::branch`, which needs no jump after it here.
    fn branch(&mut self, tree: &Rc<Tree>, mut state: State) -> Result<Outcome, String> {
        // That of the `select` that needs this branch, if there is one.
        let outer = state.circle.take();
        let opposite = Rc::new(reversed(tree));
        let mut outcome = self.apply(tree, None, state)?;
        self.retry(&mut outcome, |this, state| {
            this.apply(&opposite, None, state)
        })?;
        self.compare_circles(&mut outcome);
        for state in outcome.done.iter_mut().chain(&mut outcome.failed) {
            state.circle = outer.clone();
        }
        Ok(outcome)
    }

    /// Continues each case with another attempt.
    fn retry(
        &mut self,
        outcome: &mut Outcome,
        mut attempt: impl FnMut(&mut Self, State) -> Result<Outcome, String>,
    ) -> Result<(), String> {
        for state in std::mem::take(&mut outcome.failed) {
            match state.searched.is_final {
                true => outcome.failed.push(state),
                false => outcome.extend(attempt(self, state)?),
            }
        }
        Ok(())
    }

    /// Two steps that must both work.
    fn then(
        &mut self,
        first: Outcome,
        mut second: impl FnMut(&mut Self, State) -> Result<Outcome, String>,
    ) -> Result<Outcome, String> {
        let mut outcome = Outcome {
            failed: first.failed,
            ..Outcome::default()
        };
        for state in first.done {
            outcome.extend(second(self, state)?);
        }
        Ok(outcome)
    }

    fn select(
        &mut self,
        tree: &Rc<Tree>,
        result: Option<Register>,
        state: State,
    ) -> Result<Outcome, String> {
        let root = root_of(tree);
        let is_copy = matches!(*root, Tree::Operation(Operation::Copy, _));
        let is_virtual = !matches!(result, Some(Register::Physical(_)));
        let has_own_entry =
            is_copy || is_virtual && (root.is_virtual() || root.root() != self.mode.frame_access);
        let is_done = self.stops_at_entries && self.mode.frame_access.is_some();
        if is_done && self.mode.makes_registers && has_own_entry {
            return Ok(Outcome {
                done: vec![state],
                failed: vec![],
            });
        }
        self.cheapest(tree, result, state)
    }

    /// What `select` does if no rule applies.
    fn fall_back(
        &mut self,
        root: &Rc<Tree>,
        result: Option<Register>,
        outcome: &mut Outcome,
    ) -> Result<(), String> {
        let Tree::Operation(operation, operands) = &**root else {
            unreachable!("the root is an operation");
        };
        if *operation == Operation::Copy {
            let sum = vec![operands[0].clone(), Tree::small(0)];
            let sum = Rc::new(Tree::Operation(ADD, sum));
            self.mode.is_copying = true;
            self.retry(outcome, |this, state| this.apply(&sum, result, state))?;
            self.mode.is_copying = false;
        }
        match operation {
            Operation::Compare(_) => self.retry(outcome, |this, state| {
                let mut start = state.clone();
                let Some(register) = this.new_register(&mut start) else {
                    return Ok(Outcome {
                        done: vec![],
                        failed: vec![state],
                    });
                };
                start.circle = None;
                let first = this.apply(&opposite(root), Some(register), start)?;
                let value = Rc::new(Tree::Value(register));
                let xor = Operation::Binary(Binary::Xor);
                let negated = Rc::new(Tree::Operation(xor, vec![value, Tree::small(1)]));
                let mut outcome = Outcome::default();
                for mut none in first.failed {
                    let way = std::mem::replace(&mut none.circle, state.circle.clone());
                    let Some(way) = way else {
                        outcome.failed.push(none);
                        continue;
                    };
                    let way = State {
                        path: none.path.clone(),
                        ..(*way).clone()
                    };
                    let ways = this.select(&negated, result, way)?;
                    for way in ways.done {
                        let mut none = none.clone();
                        none.path = way.path.clone();
                        none.circle = Some(this.search.best_circle(none.circle, way));
                        outcome.failed.push(none);
                    }
                    for failed in ways.failed {
                        let mut none = none.clone();
                        none.path = failed.path;
                        none.searched.leave_out_too(&failed.searched);
                        outcome.failed.push(none);
                    }
                }
                let choice = vec![root.clone(), Tree::small(1), Tree::small(0)];
                let choice = Rc::new(Tree::Operation(Operation::Select, choice));
                this.retry(&mut outcome, |this, state| {
                    this.select(&choice, result, state)
                })?;
                for mut way in first.done {
                    way.circle = state.circle.clone();
                    outcome.extend(this.select(&negated, result, way)?);
                }
                Ok(outcome)
            }),
            Operation::Select => {
                let other = vec![
                    opposite(&operands[0]),
                    operands[2].clone(),
                    operands[1].clone(),
                ];
                let other = Rc::new(Tree::Operation(Operation::Select, other));
                self.retry(outcome, |this, state| this.apply(&other, result, state))?;
                self.retry(outcome, |this, state| {
                    this.select_by_branch(operands, state)
                })
            }
            // The value can be in any register already, so another copy changes
            // nothing. The compiler would try this forever.
            Operation::Copy if matches!(*operands[0], Tree::Value(Register::Virtual(_))) => Ok(()),
            // Perhaps only a copy can write the result's register.
            _ if matches!(result, Some(Register::Physical(_))) => {
                self.retry(outcome, |this, mut state| {
                    let Some(register) = this.new_register(&mut state) else {
                        return Ok(Outcome {
                            done: vec![],
                            failed: vec![state],
                        });
                    };
                    let first = this.select(root, Some(register), state)?;
                    let value = Rc::new(Tree::Value(register));
                    this.then(first, |this, state| this.select(&value, result, state))
                })
            }
            _ => Ok(()),
        }
    }

    /// The values that the branch needs. The branch itself is another entry of
    /// the list. After register allocation, this is no way.
    fn select_by_branch(&mut self, operands: &[Rc<Tree>], state: State) -> Result<Outcome, String> {
        if self.mode.is_allocated {
            self.answer.lacks_late_branch = true;
            return Ok(Outcome {
                done: vec![],
                failed: vec![state],
            });
        }
        let Tree::Operation(_, compared) = &*operands[0] else {
            unreachable!("the condition is a comparison");
        };
        let chosen = operands[1..].iter().map(|value| (value, false));
        let compared = compared.iter().map(|value| (value, true));
        let mut outcome = Outcome {
            done: vec![state],
            failed: vec![],
        };
        for (value, can_be_constant) in chosen.chain(compared) {
            match **value {
                Tree::Value(_) => continue,
                Tree::Constant(_) if can_be_constant => continue,
                _ => {}
            }
            outcome = self.then(outcome, |this, mut state| {
                let Some(register) = this.new_register(&mut state) else {
                    return Ok(Outcome {
                        done: vec![],
                        failed: vec![state],
                    });
                };
                this.select(value, Some(register), state)
            })?;
        }
        self.then(outcome, |this, state| this.add_branch(&operands[0], state))
    }

    /// Whether a rule for this operation exists now, and its result can be there. Its
    /// pattern and its conditions are not checked.
    fn can_write(
        &mut self,
        index: usize,
        root: &Rc<Tree>,
        result: Option<Register>,
    ) -> Result<bool, String> {
        let model = self.compiler.model;
        let prepared = &self.compiler.rules[index];
        let Tree::Operation(operation, _) = &**root else {
            unreachable!("the root is an operation");
        };
        if !self.is_used[index]
            || !prepared.rule.serves(*operation)
            || prepared.latest < self.mode.stage
        {
            return Ok(false);
        }
        let can_write = match (prepared.rule.into, result) {
            (Some(into), _) => result == Some(Register::Physical(into)),
            (None, Some(result)) => prepared.allows(model, RESULT, result),
            (None, None) => true,
        };
        if !can_write {
            return Ok(false);
        }
        let sp = Register::Physical(model.abi.registers.stack_pointer);
        if result == Some(sp) && !prepared.rule.may_move_sp()? {
            if prepared.rule.moves_sp == Some(StackPointer::Unknown)
                && !prepared.matches(root, &self.search.program)?.is_empty()
            {
                self.answer.unanswered.insert(index);
            }
            return Ok(false);
        }
        Ok(true)
    }

    /// Registers that are known already. Other values are copied or calculated.
    fn known_slots(
        &self,
        prepared: &Prepared,
        found: &Match,
        result: Option<Register>,
    ) -> Vec<Option<Register>> {
        let slots = prepared.slots.names.iter().enumerate();
        let known = slots.map(|(index, name)| {
            if index < prepared.slots.inputs {
                let Tree::Value(register) = *found.values[name] else {
                    return None;
                };
                let fits = prepared.allows(self.compiler.model, name, register);
                fits.then_some(register)
            } else {
                None
            }
        });
        let mut known: Vec<_> = known.collect();
        if let (Some(slot), Some(result)) = (prepared.slots.result, result) {
            prepared.set_slot(slot, result, &mut known);
        }
        known
    }

    /// Whether the compiler takes the rule, or tries another one, with these
    /// registers.
    fn is_usable(
        &self,
        prepared: &Prepared,
        slots: &[Option<Register>],
        free: &[ArchitecturalRegister],
    ) -> bool {
        let has_no_register = !self.mode.makes_registers && free.is_empty();
        let needs_copy = slots[..prepared.slots.inputs].contains(&None);
        !((self.mode.is_copying || has_no_register) && needs_copy)
            && prepared.keeps_apart(self.compiler.model, slots)
            && !(has_no_register && slots.contains(&None))
    }

    /// Fills the slots, and copies operands that an instruction changes.
    fn emit(
        &mut self,
        index: usize,
        found: &Match,
        slots: Vec<Option<Register>>,
        state: State,
    ) -> Result<Outcome, String> {
        let compiler = self.compiler;
        let (model, prepared) = (compiler.model, &compiler.rules[index]);
        let mut outcome = Outcome::default();
        let mut cases = vec![(state, slots)];
        for (slot, name) in prepared.slots.names.iter().enumerate() {
            let mut next = vec![];
            for (mut state, mut slots) in cases {
                if slots[slot].is_some() {
                    next.push((state, slots));
                    continue;
                }
                let register = if self.mode.makes_registers {
                    Some(self.new_virtual())
                } else {
                    let fits = |register: &ArchitecturalRegister| {
                        let register = Register::Physical(*register);
                        let mut slots = slots.clone();
                        prepared.set_slot(slot, register, &mut slots);
                        prepared.allows(model, name, register)
                            && prepared.keeps_apart(model, &slots)
                    };
                    let place = state.free.iter().position(fits);
                    place.map(|place| Register::Physical(state.free.remove(place)))
                };
                let Some(chosen) = register else {
                    outcome.failed.push(state);
                    continue;
                };
                prepared.set_slot(slot, chosen, &mut slots);
                if slot >= prepared.slots.inputs {
                    next.push((state, slots));
                    continue;
                }
                // One in a register that does not fit is copied, also if the search says that
                // having it in any register costs nothing.
                let value = &found.values[name];
                let value = match **value {
                    Tree::Value(_) => copy_of(value),
                    _ => value.clone(),
                };
                let value = self.select(&value, register, state)?;
                outcome.failed.extend(value.failed);
                next.extend(value.done.into_iter().map(|state| (state, slots.clone())));
            }
            cases = next;
        }
        for (mut state, slots) in cases {
            state.used.push(Some(index));
            outcome.extend(self.copy_changed(index, &slots, state)?);
        }
        Ok(outcome)
    }

    /// `insert`: after register allocation, an operand that an instruction
    /// changes is copied first. For a pseudo-instruction, this happens when it is
    /// inserted, and again for its own instructions when it is expanded.
    ///
    /// These copies are real instructions, also between two new registers: LLVM does not
    /// join registers any more.
    fn copy_changed(
        &mut self,
        rule: usize,
        slots: &[Option<Register>],
        state: State,
    ) -> Result<Outcome, String> {
        let compiler = self.compiler;
        let (model, prepared) = (compiler.model, &compiler.rules[rule]);
        let mut outcome = Outcome {
            done: vec![state],
            failed: vec![],
        };
        if !self.mode.is_allocated {
            return Ok(outcome);
        }
        let mut slots = slots.to_vec();
        if let Some(pseudo) = &prepared.pseudo {
            let first = |operand| pseudo.operands.iter().position(|other| *other == operand);
            for (index, out) in pseudo.outs.iter().enumerate() {
                let to = slots[first(index).expect("every output has a slot")];
                let Some(input) = out.tied_to.filter(|input| slots[*input] != to) else {
                    continue;
                };
                // `keeps_apart` has refused such registers, because LLVM is told so.
                assert!(!slots[..prepared.slots.inputs].contains(&to));
                let value = copy_of(&value_in(slots[input]));
                outcome = self.then(outcome, |this, state| this.select(&value, to, state))?;
                slots[input] = to;
            }
            self.note(&mut outcome, || {
                pseudo_inserted(prepared, pseudo, rule, &slots)
            });
        }
        let slots = &*slots;
        for (index, step) in prepared.rule.steps().iter().enumerate() {
            let stage = match index {
                0 => Stage::DuringExpansion,
                _ => Stage::InsideRule,
            };
            for operand in &step.operands {
                let Operand::Register {
                    input: Some(input),
                    output: Some(output),
                } = operand
                else {
                    continue;
                };
                let from = prepared.register_of(input, slots);
                let to = prepared.register_of(output, slots);
                if from == to {
                    continue;
                }
                let is_read = |operand: &Operand| match operand {
                    Operand::Register {
                        input: Some(place),
                        output: None,
                    } => prepared.register_of(place, slots) == to,
                    _ => false,
                };
                if step.operands.iter().any(is_read) {
                    return Err(changes_what_it_reads(prepared));
                }
                let value = copy_of(&value_in(from));
                outcome = self.then(outcome, |this, state| match prepared.pseudo.is_some() {
                    true => this.copy_inside(&value, to, stage, state),
                    false => this.select(&value, to, state),
                })?;
            }
            if prepared.pseudo.is_none() {
                self.note(&mut outcome, || {
                    step_inserted(model, prepared, step, rule, slots)
                });
            }
        }
        Ok(outcome)
    }

    /// Remembers an instruction in each case, if values are counted.
    fn note(&self, outcome: &mut Outcome, instruction: impl Fn() -> Inserted) {
        if self.mode.counts_values {
            for state in &mut outcome.done {
                state.inserted.push(instruction());
            }
        }
    }

    /// A copy by the selector of `RuleSelector::expand`, which has no free register.
    fn copy_inside(
        &mut self,
        value: &Rc<Tree>,
        to: Option<Register>,
        stage: Stage,
        mut state: State,
    ) -> Result<Outcome, String> {
        let mode = Mode {
            makes_registers: false,
            is_allocated: true,
            frame_access: None,
            is_copying: false,
            stage,
            counts_values: false,
        };
        let mode = std::mem::replace(&mut self.mode, mode);
        let free = std::mem::take(&mut state.free);
        let mut outcome = self.select(value, to, state)?;
        self.mode = mode;
        for state in outcome.done.iter_mut().chain(&mut outcome.failed) {
            state.free.clone_from(&free);
        }
        Ok(outcome)
    }

    /// Calculates the replacement and selects it.
    fn replace(
        &mut self,
        index: usize,
        replacement: &Node,
        result: Option<Register>,
        found: &Match,
        state: State,
    ) -> Result<Outcome, String> {
        let numbers = numbers_of(replacement, &found.constants);
        self.count_operations(&numbers)?;
        (self.compiler).can_calculate(index, &numbers, &state.path)?;
        let open = self.search.open_count();
        self.rewrites.push(Followed { index, open });
        let (shared, failed) = self.share_values(index, replacement, found, state)?;
        let mut outcome = Outcome {
            done: vec![],
            failed,
        };
        for (state, found) in shared {
            let tree = replacement_of(replacement, &found)?;
            outcome.extend(self.select(&tree, result, state)?);
        }
        self.rewrites.pop();
        Ok(outcome)
    }

    /// `RuleSelector::shareValues`: a value that the replacement uses more than once
    /// is calculated first, in a register of its own. If the pattern has a `select`,
    /// one use is enough. Also returns where this fails.
    fn share_values(
        &mut self,
        index: usize,
        replacement: &Node,
        found: &Match,
        state: State,
    ) -> Result<(Vec<(State, Match)>, Vec<State>), String> {
        let Prepared { rule, slots, .. } = &self.compiler.rules[index];
        let mut has_select = false;
        rule.pattern.visit(&mut |node| {
            has_select |= matches!(node, Node::Operation(Operation::Select, _));
        });
        let least = if has_select { 1 } else { 2 };
        let (mut cases, mut failed) = (vec![(state, found.clone())], vec![]);
        for name in &slots.names[..slots.inputs] {
            let mut uses = 0;
            replacement.visit(&mut |node| {
                uses += usize::from(matches!(node, Node::Register(used) if used == name));
            });
            let value = &found.values[name];
            if uses < least || !matches!(**value, Tree::Operation(..)) {
                continue;
            }
            let mut next = vec![];
            for (mut state, found) in cases {
                // An operation from another replacement has no register yet.
                let known = self.search.program.register_of(value);
                let Some(register) = known.or_else(|| self.new_register(&mut state)) else {
                    failed.push(state);
                    continue;
                };
                let outcome = self.select(value, Some(register), state)?;
                failed.extend(outcome.failed);
                next.extend(outcome.done.into_iter().map(|state| {
                    let mut found = found.clone();
                    let register = Rc::new(Tree::Value(register));
                    found.values.insert(name.clone(), register);
                    (state, found)
                }));
            }
            cases = next;
        }
        Ok((cases, failed))
    }
}

/// The numbers in a replacement that depend on constants.
fn numbers_of(replacement: &Node, constants: &BTreeMap<String, Number>) -> Vec<Number> {
    let mut numbers = vec![];
    replacement.visit(&mut |node| {
        if let Node::Number(number) = node {
            numbers.push(number.substitute(constants));
        }
    });
    numbers.retain(Number::has_constants);
    numbers
}

/// The constants of a rule in its own program, where they have numbers instead of names.
fn own_constants(names: &[String]) -> BTreeMap<String, Number> {
    let numbered = names.iter().enumerate();
    let constants = numbered.map(|(index, own)| (own.clone(), Number::Constant(name(index))));
    constants.collect()
}

/// `RuleSelector::replacement`.
fn replacement_of(node: &Node, found: &Match) -> Result<Rc<Tree>, String> {
    Ok(match node {
        Node::Operation(operation, operands) => {
            let operands = operands
                .iter()
                .map(|operand| replacement_of(operand, found));
            Rc::new(Tree::Operation(
                *operation,
                operands.collect::<Result<_, _>>()?,
            ))
        }
        Node::Register(name) => found.values[name].clone(),
        Node::Fixed(register) => Rc::new(Tree::Value(Register::Physical(*register))),
        Node::Constant(name) => Rc::new(Tree::constant(found.constants[name].clone())?),
        Node::Number(number) => Rc::new(Tree::constant(number.substitute(&found.constants))?),
        Node::Symbol(_) => Rc::new(Tree::Symbol),
        Node::Label(_) => Rc::new(Tree::Label),
    })
}

/// The branch that jumps exactly if this one does not.
fn reversed(tree: &Tree) -> Tree {
    let Tree::Operation(operation, operands) = tree else {
        unreachable!("the root is a branch");
    };
    let operands = vec![opposite(&operands[0]), operands[1].clone()];
    Tree::Operation(*operation, operands)
}

/// The comparison that is true exactly if this one is not.
fn opposite(tree: &Rc<Tree>) -> Rc<Tree> {
    let Tree::Operation(Operation::Compare(comparison), operands) = &**tree else {
        unreachable!("only comparisons have an opposite");
    };
    let opposite = Operation::Compare(comparison.opposite());
    Rc::new(Tree::Operation(opposite, operands.clone()))
}
