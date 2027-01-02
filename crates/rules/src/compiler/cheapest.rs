//! The cheapest way to write a whole expression, for all constants at once.
//!
//! The [`Selector`] tries every rule that applies, with the cheapest way for each value
//! that the rule needs, and takes the cheapest of these ways. docs/decisions.md, "Choosing
//! by the cost of whole expressions", has the order and what counts.
use std::{
    cmp::Reverse,
    collections::{BTreeSet, HashMap},
    rc::Rc,
};

use isa_spec::isa_specification::ArchitecturalRegister;

use super::{
    ADD, Action, Compiler, Constants, Endless, Free, Match, Mode, Node, Operation, Outcome,
    Prepared, Register, Selector, State, Tree, Used, copy_of, equal, root_of, with_offset,
};
use crate::{
    cost::{Cost, RuleCost},
    number::Number,
    paths::{Kept, Path},
};

/// So many steps are allowed for one expression, see [`Selector::count_steps`]. The compiler
/// has the same number.
pub const MAX_STEPS: usize = 1_000_000;

/// After [`MAX_STEPS`] or at [`MAX_DEPTH`], [`Compiler::costs`] searches again with at most so
/// many rewrites inside each other, each time with new steps. The compiler has the same numbers.
pub const FEW_REWRITES: [usize; 3] = [1, 2, 4];

/// The search does not look at more operations inside each other. It calls itself for each of
/// them, and [`with_enough_stack`](super::with_enough_stack) has enough for so many.
/// The compiler has the same number.
pub const MAX_DEPTH: usize = 200;

/// One constant that rewrites calculate may have so many operations. Without this limit, a few
/// rewrites inside each other can need more than 4 GB, long before the limit of steps.
const MAX_OPERATIONS: usize = 1_000;

/// What a [`Selector`] needs to compare whole expressions.
#[derive(Default)]
pub(super) struct Search {
    pub(super) program: Program,
    /// The only registers that it can take, if it makes no new ones.
    pub(super) free: Vec<ArchitecturalRegister>,
    /// Whether the way that takes the fewest free registers is the best.
    saves_registers: bool,
    /// Whether only the constants that have a way matter, and not which one it is. Then the
    /// first way is taken, and rules with instructions are tried before rewrites.
    pub(super) takes_any: bool,
    /// Whether a branch around a copy is no way, see [`Answer::uses_branch`](super::Answer).
    pub(super) avoids_branch: bool,
    /// Somebody asks for the rule that a way starts with, for operations with fewer open ones
    /// than this around them. Then cases with different rules stay apart, also if they cost
    /// the same.
    pub(super) named: usize,
    /// The operations for which the rules are being compared, the outermost one first.
    open: Vec<Open>,
    looked: Looked,
    /// The best ways, see [`Selector::cheapest`].
    remembered: HashMap<Question, Remembered>,
    /// See [`Self::number_of`].
    numbers: HashMap<(Rc<Described>, bool), usize>,
    /// Whether an answer is remembered only for the same open operations.
    has_circles: bool,
    pub(super) steps: usize,
    /// How many operations the search is inside of.
    depth: usize,
    /// How many steps are allowed.
    pub(super) most_steps: usize,
    /// How many rewrites inside each other are allowed.
    pub(super) most_rewrites: usize,
    /// Why it has no answer, if it gave up.
    pub(super) gave_up: Option<String>,
}

/// An operation for which the rules are being compared.
struct Open {
    operation: Rc<Described>,
    /// Whether its last resorts count too. Otherwise it is a last resort itself, and only rules
    /// for it count, see [`Selector::apply`].
    is_whole: bool,
    /// See [`Search::number_of`].
    number: Option<usize>,
}

/// The parts of the program that an expression has, by their address, and whether something
/// else uses them too. Everything else is made by the compiler. Each part has a register, and a
/// rule can name the part and this register the same.
///
/// The caller keeps the expression, so nothing new can have one of these addresses.
#[derive(Default)]
pub(super) struct Program(HashMap<*const Tree, (bool, Register)>);

/// Ways that did not count only because of what is around an operation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct LeftOut {
    /// Whether one needed more rewrites inside each other than the limit.
    is_limited: bool,
    /// Whether one needed a branch after register allocation.
    needs_late_branch: bool,
}

/// What the search depended on since [`Selector::cheapest`] started for the innermost
/// operation, besides the operation itself.
#[derive(Default)]
struct Looked {
    left_out: LeftOut,
    /// The places in [`Search::open`] of the operations that a way came back to.
    back_to: BTreeSet<usize>,
    /// The most rewrites that were inside each other.
    rewrites: usize,
}

/// What a [`State`] needs only for the search.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Searched {
    /// Of the instructions so far.
    cost: Cost,
    /// If there is no way for these constants: what was left out. This belongs to the
    /// constants, because the ways for others can have another reason.
    left_out: LeftOut,
    /// Whether the instructions so far have a branch around a copy.
    pub(super) uses_branch: bool,
    /// Whether the rules for such a branch are missing, so that nobody knows what it costs.
    /// This is worse than every cost.
    is_assumed: bool,
    /// The rule that the best way starts with. None for a last resort.
    pub(super) outermost: Option<Chosen>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Chosen {
    pub(super) rule: usize,
    /// Which one of its matches.
    found: usize,
}

impl Searched {
    /// Whether a way was left out because it needs too many rewrites.
    pub(super) fn is_limited(&self) -> bool {
        self.left_out.is_limited
    }

    /// Whether a way was left out because LLVM cannot insert a branch any more.
    pub(super) fn needs_late_branch(&self) -> bool {
        self.left_out.needs_late_branch
    }
}

/// A question about an operation, with everything around it that the answer depends on.
#[derive(PartialEq, Eq, Hash)]
struct Question {
    operation: Rc<Described>,
    conditions: Vec<Kept>,
    /// How many rewrites it is inside of, if the limit for them mattered.
    rewrites: Option<usize>,
    /// The numbers of all open operations in rising order, if a way came back to one of them.
    /// Otherwise empty. See [`Selector::question_here`].
    open: Vec<usize>,
}

/// An operation and everything that decides which ways there are, without anything that
/// changes no cost: the numbers of new registers, and constants that it does not have. So two
/// of them are equal exactly if they are the same operation for the search, wherever they are.
#[derive(Debug, PartialEq, Eq, Hash)]
struct Described {
    parts: Vec<Part>,
    mode: Mode,
    /// The registers that are still free.
    free: Vec<ArchitecturalRegister>,
}

/// First the result of an operation, and then its parts in the order of the program. The order
/// of two operands is no cost, but it decides which instructions come first.
///
/// A search can remember many millions of these, so they are small.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Part {
    /// Its operands follow.
    Operation(Operation),
    /// The same node as the operation with this number. An equal one is not enough, because
    /// a rule can name a value twice only if it is the same one.
    Again(u32),
    /// The operation at this place of the parts is in the register that follows. Only for
    /// one that is a value elsewhere in the expression, because a rule can name both the same.
    WithRegister(u32),
    /// Something else uses the next part too, whatever it is.
    Shared,
    /// The next part is an addition of a constant in the program. If the constant is 0, the
    /// compiler leaves out only its own additions.
    InProgram,
    /// A new register, by the order in which they appear.
    Virtual(u32),
    Physical(ArchitecturalRegister),
    /// This tree is a constant.
    Constant(Rc<Tree>),
    Symbol,
    Label,
    NoResult,
}

/// The answer to one [`Question`].
struct Remembered {
    cases: Vec<Known>,
    /// Whether a way was left out because of the limit for rewrites.
    is_limited: bool,
    /// The numbers of the open operations that a way came back to, see [`Search::number_of`].
    back_to: Vec<usize>,
    /// How many more rewrites were inside each other while looking for them.
    rewrites: usize,
}

struct Known {
    /// None if the cases do not depend on unknown constants. Then it is the path of whoever asks.
    path: Option<Path>,
    /// Whether there is a way. Otherwise, only [`Searched::left_out`] counts.
    is_done: bool,
    /// Which registers are still free after it.
    free: Vec<ArchitecturalRegister>,
    used: Used,
    searched: Searched,
}

/// The best way so far for some constants.
#[derive(Clone)]
struct Way {
    cost: RuleCost,
    /// The place of its outermost rule in the file. This decides between ways that are
    /// otherwise equal, and if they start with the same rule, the first one stays.
    position: usize,
    state: State,
}

/// Constants for which the cheapest way to write an expression costs the same.
#[derive(Clone, Debug)]
pub struct Case {
    pub path: Path,
    /// None if the rules cannot write it.
    pub cost: Option<Cost>,
    /// The search reached its limit, so there can be a cheaper way.
    pub is_estimate: bool,
    /// The rules that write it, if the expression has no unknown constants. Otherwise it is
    /// empty.
    pub used: Used,
}

/// Everything that decides between two ways. The least one is the best. First whether a cost is
/// not known, then the registers that are left, if they are saved.
type Order<C> = (bool, Option<Reverse<usize>>, C);

/// Why [`Compiler::costs`] has no answer. This is not the same as no way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoCosts {
    /// After the limit of steps, or if a cost does not fit into 32 bits. Both are the same
    /// every time, and say nothing about anything else. So only the entry that needs this
    /// answer is undecided.
    Undecided(String),
    /// See [`Compiler::failure`], which has it too.
    Failed(String),
}

impl Search {
    pub(super) fn new(
        program: Program,
        free: Vec<ArchitecturalRegister>,
        [most_steps, most_rewrites]: [usize; 2],
    ) -> Self {
        Self {
            program,
            free,
            most_steps,
            most_rewrites,
            ..Self::default()
        }
    }

    /// Forgets everything, for another search about the same program.
    pub(super) fn restart(&mut self, saves_registers: bool) {
        *self = Self {
            saves_registers,
            takes_any: self.takes_any,
            avoids_branch: self.avoids_branch,
            named: self.named,
            ..Self::new(
                std::mem::take(&mut self.program),
                std::mem::take(&mut self.free),
                [self.most_steps, self.most_rewrites],
            )
        };
    }

    /// Whether it took too many steps, or looked at too many operations inside each other.
    fn is_over(&self) -> bool {
        self.steps > self.most_steps || self.depth > MAX_DEPTH
    }

    pub(super) fn open_count(&self) -> usize {
        self.open.len()
    }

    /// The number of the operation that is open at this place. Each operation has two, because
    /// it can be open as a whole or not.
    fn number_of(&mut self, place: usize) -> usize {
        let open = &mut self.open[place];
        let next = self.numbers.len();
        *open.number.get_or_insert_with(|| {
            let key = (open.operation.clone(), open.is_whole);
            *self.numbers.entry(key).or_insert(next)
        })
    }

    /// The order of a way with this state.
    fn order<C>(&self, state: &State, cost: C) -> Order<C> {
        let free = self.saves_registers.then_some(Reverse(state.free.len()));
        (state.searched.is_assumed, free, cost)
    }

    fn order_of(&self, way: &Way) -> Order<(RuleCost, usize)> {
        self.order(&way.state, (way.cost, way.position))
    }

    /// The order of the best way that could start with this rule: its values cost nothing.
    fn least(&self, before: &State, rule: &Prepared) -> Order<(RuleCost, usize)> {
        self.order(before, (rule.cost, rule.position))
    }

    /// The first one if both are equal.
    fn better(&self, old: Option<Way>, new: Way) -> Way {
        match old {
            Some(old) if self.order_of(&old) <= self.order_of(&new) => old,
            _ => new,
        }
    }

    /// Whether a last resort is better than the best way until now. No rule decides between
    /// them, because some start with none.
    fn is_better(&self, new: &State, old: &State) -> bool {
        self.order(new, new.searched.cost) < self.order(old, old.searched.cost)
    }
}

impl Compiler<'_> {
    /// What the cheapest instructions for an expression cost, by cases of its unknown
    /// constants. Together, the cases have exactly the constants of `path`, each one once.
    /// So the costs of several expressions can be compared: take the path of each case for
    /// the next expression.
    ///
    /// `shared` are parts of the expression that something else uses too, also constants and
    /// symbols, so they may be in a register anyway and cost nothing here. A rule can still
    /// cover them. These must be the same nodes, not equal ones.
    ///
    /// If the result must be in the register `result`, a copy to it can be necessary.
    ///
    /// If the search takes too many steps or goes too deep, the answer is an estimate: the
    /// cheapest way with few rewrites inside each other, see [`FEW_REWRITES`]. Each case
    /// says so. The instructions of the compiler can cost less, because it
    /// also knows the best way until the limit. In rare cases they cost more: both count steps
    /// differently, so one of these searches can reach a limit only there.
    pub fn costs(
        &self,
        is_used: &[bool],
        tree: &Rc<Tree>,
        shared: &[Rc<Tree>],
        result: Option<ArchitecturalRegister>,
        path: Path,
    ) -> Result<Vec<Case>, NoCosts> {
        let free = Free::New {
            is_allocated: false,
        };
        let new_case = |state: State, cost, is_estimate| Case {
            path: state.path,
            cost,
            is_estimate,
            used: match tree.has_unknown() || cost.is_none() {
                true => Used::default(),
                false => state.used,
            },
        };
        let path = path.brief();
        let mut selector = self.selector(is_used, tree, shared, &free);
        let error = match selector.run(tree, result, path.clone()) {
            Ok(outcome) => {
                let done = outcome.done.into_iter().map(|state| {
                    let cost = state.searched.cost;
                    new_case(state, Some(cost), false)
                });
                let failed = outcome
                    .failed
                    .into_iter()
                    .map(|state| new_case(state, None, false));
                return Ok(done.chain(failed).collect());
            }
            Err(error) => error,
        };
        let search = &mut selector.search;
        let Some(gave_up) = search.gave_up.take() else {
            return Err(NoCosts::Failed(error));
        };
        // Not for a constant or a cost that is too large.
        if !search.is_over() {
            return Err(NoCosts::Undecided(gave_up));
        }
        let most_rewrites = search.most_rewrites;
        let mut best = vec![Case {
            path,
            cost: None,
            is_estimate: true,
            used: Used::default(),
        }];
        for rewrites in FEW_REWRITES.into_iter().filter(|few| *few < most_rewrites) {
            let mut selector = self.selector(is_used, tree, shared, &free);
            selector.search.most_rewrites = rewrites;
            // All cases together are one search, so they share its steps.
            let cases = best.iter().map(|known| {
                let state = State::new(known.path.clone(), vec![]);
                let outcome = selector.select_root(tree, result, state)?;
                let old = |path| Case {
                    path,
                    ..known.clone()
                };
                let done = outcome.done.into_iter().map(|state| {
                    let cost = state.searched.cost;
                    match known.cost.is_some_and(|known| known <= cost) {
                        true => old(state.path),
                        false => new_case(state, Some(cost), true),
                    }
                });
                let failed = outcome.failed.into_iter().map(|state| old(state.path));
                Ok(done.chain(failed).collect::<Vec<_>>())
            });
            let cases: Result<Vec<_>, String> = cases.collect();
            match cases {
                Ok(cases) => best = cases.concat(),
                // What it has found until its limit is not known here, so it does not count.
                Err(_) if selector.search.gave_up.is_some() => {}
                Err(error) => return Err(NoCosts::Failed(error)),
            }
        }
        // For a case without a way, there can still be one with more rewrites.
        match best.iter().all(|case| case.cost.is_some()) {
            true => Ok(best),
            false => Err(NoCosts::Undecided(gave_up)),
        }
    }
}

impl Program {
    pub(super) fn new(tree: &Rc<Tree>, shared: &[Rc<Tree>]) -> Self {
        let (mut parts, mut open) = (HashMap::new(), vec![tree]);
        while let Some(part) = open.pop() {
            // The expression itself has to be calculated here, whoever uses it.
            let is_shared =
                !Rc::ptr_eq(part, tree) && shared.iter().any(|shared| Rc::ptr_eq(shared, part));
            // New registers count from below.
            let register = Register::Virtual(u32::MAX - parts.len() as u32);
            parts
                .entry(Rc::as_ptr(part))
                .or_insert((is_shared, register));
            if let Tree::Operation(_, operands) = &**part {
                open.extend(operands);
            }
        }
        Self(parts)
    }

    pub(super) fn has(&self, tree: &Rc<Tree>) -> bool {
        self.0.contains_key(&Rc::as_ptr(tree))
    }

    fn is_shared(&self, tree: &Rc<Tree>) -> bool {
        self.0.get(&Rc::as_ptr(tree)).is_some_and(|known| known.0)
    }

    /// The register that has the value of a tree already, or gets it.
    pub(super) fn register_of(&self, tree: &Rc<Tree>) -> Option<Register> {
        match **tree {
            Tree::Value(register) => Some(register),
            Tree::Operation(..) => self.0.get(&Rc::as_ptr(tree)).map(|known| known.1),
            _ => None,
        }
    }

    /// An equal node is not enough, see [`Part::Again`] and [`Part::Shared`].
    pub(super) fn is_same_node(&self, a: &Rc<Tree>, b: &Rc<Tree>) -> bool {
        let register = || self.register_of(a);
        Rc::ptr_eq(a, b) || self.register_of(b).is_some_and(|b| register() == Some(b))
    }
}

impl LeftOut {
    fn add(&mut self, other: Self) {
        self.is_limited |= other.is_limited;
        self.needs_late_branch |= other.needs_late_branch;
    }
}

impl Looked {
    fn add(&mut self, other: &Self) {
        self.left_out.add(other.left_out);
        self.back_to.extend(&other.back_to);
        self.rewrites = self.rewrites.max(other.rewrites);
    }
}

impl Described {
    /// What must hold for the constants so that both are the same operation. None if they
    /// never are.
    fn same_if(&self, other: &Self) -> Option<Match> {
        let mut same = Match::default();
        let is_same = self.mode == other.mode
            && self.free == other.free
            && self.parts.len() == other.parts.len()
            && self.parts.iter().zip(&other.parts).all(|parts| {
                let (Part::Constant(a), Part::Constant(b)) = parts else {
                    return parts.0 == parts.1;
                };
                let (Tree::Constant(a), Tree::Constant(b)) = (&**a, &**b) else {
                    unreachable!("both are constants");
                };
                let is_equal = equal(a, b);
                if a != b && is_equal.has_constants() {
                    same.conditions.push(is_equal);
                    return true;
                }
                a == b || is_equal.evaluate(&Constants::new()) == Ok(1)
            });
        is_same.then_some(same)
    }
}

impl Part {
    fn all(root: &Rc<Tree>, result: Option<Register>, program: &Program) -> Vec<Self> {
        let (mut parts, mut registers, mut operations) = (vec![], vec![], vec![]);
        parts.push(match result {
            Some(result) => Self::register(result, &mut registers),
            None => Self::NoResult,
        });
        Self::add(root, program, &mut operations, &mut registers, &mut parts);
        // Usually, no part of the program is a value elsewhere.
        let first = u32::MAX - program.0.len() as u32;
        if registers.iter().all(|number| *number <= first) {
            return parts;
        }
        // Only the root has no register yet.
        let places = (0..parts.len()).filter(|at| matches!(parts[*at], Self::Operation(_)));
        let places: Vec<_> = places.zip(operations).skip(1).collect();
        for (place, operation) in places {
            if let Some(Register::Virtual(number)) = program.register_of(operation)
                && registers.contains(&number)
            {
                parts.push(Self::WithRegister(place as u32));
                parts.push(Self::register(Register::Virtual(number), &mut registers));
            }
        }
        parts
    }

    fn add<'t>(
        tree: &'t Rc<Tree>,
        program: &Program,
        operations: &mut Vec<&'t Rc<Tree>>,
        registers: &mut Vec<u32>,
        parts: &mut Vec<Self>,
    ) {
        let mut known = operations.iter();
        if let Some(place) = known.position(|known| Rc::ptr_eq(known, tree)) {
            parts.push(Self::Again(place as u32));
            return;
        }
        if program.is_shared(tree) {
            parts.push(Self::Shared);
        }
        // This says nothing about the root, which is not left out in any case.
        if !operations.is_empty() && with_offset(tree).is_some() && program.has(tree) {
            parts.push(Self::InProgram);
        }
        parts.push(match &**tree {
            Tree::Operation(operation, operands) => {
                operations.push(tree);
                parts.push(Self::Operation(*operation));
                for operand in operands {
                    Self::add(operand, program, operations, registers, parts);
                }
                return;
            }
            Tree::Value(register) => Self::register(*register, registers),
            Tree::Constant(_) => Self::Constant(tree.clone()),
            Tree::Symbol => Self::Symbol,
            Tree::Label => Self::Label,
        });
    }

    fn register(register: Register, known: &mut Vec<u32>) -> Self {
        match register {
            Register::Physical(register) => Self::Physical(register),
            Register::Virtual(number) => {
                let place = known.iter().position(|known| *known == number);
                let place = place.unwrap_or_else(|| {
                    known.push(number);
                    known.len() - 1
                });
                Self::Virtual(place as u32)
            }
        }
    }
}

impl State {
    pub(super) fn new(path: Path, free: Vec<ArchitecturalRegister>) -> Self {
        Self {
            path,
            free,
            used: Used::default(),
            inserted: vec![],
            searched: Searched::default(),
        }
    }

    /// The same constants, but nothing is done yet.
    pub(super) fn fresh(self) -> Self {
        Self {
            used: Used::default(),
            searched: Searched::default(),
            ..self
        }
    }

    /// The same before anything was done for these constants, for which there was no way.
    fn with_none(&self, none: State) -> Self {
        let mut state = Self {
            path: none.path,
            ..self.clone()
        };
        state.searched.left_out.add(none.searched.left_out);
        state
    }
}

impl Remembered {
    /// `has_paths` says whether the cases can depend on unknown constants. `looked` is what the
    /// search depended on, inside of so many rewrites.
    fn new(
        outcome: &Outcome,
        has_paths: bool,
        looked: &Looked,
        rewrites: usize,
        back_to: Vec<usize>,
    ) -> Self {
        let known = |state: &State, is_done| Known {
            path: has_paths.then(|| state.path.clone()),
            is_done,
            free: state.free.clone(),
            used: state.used.clone(),
            searched: state.searched,
        };
        let done = outcome.done.iter().map(|state| known(state, true));
        let failed = outcome.failed.iter().map(|state| known(state, false));
        Self {
            cases: done.chain(failed).collect(),
            is_limited: looked.left_out.is_limited,
            back_to,
            rewrites: looked.rewrites - rewrites,
        }
    }

    /// The same for this state, with nothing done before.
    fn outcome(&self, state: &State) -> Outcome {
        let mut outcome = Outcome::default();
        for known in &self.cases {
            let state = State {
                path: known.path.as_ref().unwrap_or(&state.path).clone(),
                free: known.free.clone(),
                used: known.used.clone(),
                inserted: state.inserted.clone(),
                searched: known.searched,
            };
            match known.is_done {
                true => outcome.done.push(state),
                false => outcome.failed.push(state),
            }
        }
        outcome
    }
}

impl Selector<'_> {
    /// The search gives up. This is no answer, and not that there is no way.
    fn give_up(&mut self, error: String) -> String {
        self.search.gave_up = Some(error.clone());
        error
    }

    fn costs_too_much(&mut self) -> String {
        self.give_up("the instructions for an expression cost too much to count".into())
    }

    /// A step is one operation that the search looks at, or one rule that it tries there.
    /// Rewrites can make an expression larger in so many ways that this would never end.
    fn count_steps(&mut self, steps: usize) -> Result<(), String> {
        self.search.steps += steps;
        let most = self.search.most_steps;
        if self.search.steps <= most {
            return Ok(());
        }
        Err(self.give_up(format!(
            "the search for the cheapest instructions took more than {most} steps, \
             probably because rewrites make the expression or its constants larger in several ways"
        )))
    }

    /// Counts the operations in the new constants of a rewrite as steps, because one that names
    /// a constant twice can double it each time. One that is too large ends the search.
    pub(super) fn count_operations(&mut self, numbers: &[Number]) -> Result<(), String> {
        let sizes = || numbers.iter().map(Number::operations);
        if sizes().any(|size| size > MAX_OPERATIONS) {
            return Err(self.give_up(format!(
                "rewrites make a constant with more than {MAX_OPERATIONS} operations"
            )));
        }
        self.count_steps(sizes().sum())
    }

    /// Ways that started with nothing, after everything until `before`.
    fn after(&mut self, before: &State, mut outcome: Outcome) -> Result<Outcome, String> {
        for state in &mut outcome.done {
            let used = std::mem::replace(&mut state.used, before.used.clone());
            state.used.extend(&used);
            let cost = before.searched.cost.checked_add(state.searched.cost);
            let cost = cost.ok_or_else(|| self.costs_too_much())?;
            state.searched = Searched {
                cost,
                uses_branch: before.searched.uses_branch || state.searched.uses_branch,
                is_assumed: before.searched.is_assumed || state.searched.is_assumed,
                outermost: state.searched.outermost,
                ..Searched::default()
            };
        }
        for state in &mut outcome.failed {
            state.used = before.used.clone();
            let left_out = state.searched.left_out;
            state.searched = before.searched;
            state.searched.left_out.add(left_out);
        }
        Ok(outcome)
    }

    /// The best way for each case of the constants.
    pub(super) fn cheapest(
        &mut self,
        tree: &Rc<Tree>,
        result: Option<Register>,
        state: State,
    ) -> Result<Outcome, String> {
        // It is in a register, or may be. Then a copy is only necessary if the result must be
        // in a certain one.
        let is_shared = self.search.program.is_shared(tree);
        let root = match is_shared {
            true => copy_of(&Rc::new(Tree::Value(self.new_virtual()))),
            false => root_of(tree),
        };
        let is_there = is_shared || matches!(**tree, Tree::Value(_));
        if is_there && !matches!(result, Some(Register::Physical(_))) {
            return self.after(
                &state,
                Outcome {
                    done: vec![state.clone().fresh()],
                    failed: vec![],
                },
            );
        }
        self.count_steps(1)?;
        let next = self.describe(&root, result, &state);
        let has_unknown = root.has_unknown();
        let mut question = Question::new(&next, has_unknown, &state);
        // The instructions of what is remembered are not known, see `write`.
        if !self.mode.counts_values {
            for rewrites in [None, Some(self.rewrites.len())] {
                question.rewrites = rewrites;
                if let Some(outcome) = self.recall(&question, &state) {
                    return self.after(&state, outcome);
                }
            }
            if self.search.has_circles {
                let question = self.question_here(&next, &state);
                if let Some(outcome) = self.recall(&question, &state) {
                    return self.after(&state, outcome);
                }
            }
        }
        let looked = Looked {
            rewrites: self.rewrites.len(),
            ..Looked::default()
        };
        let outside = std::mem::replace(&mut self.search.looked, looked);
        self.search.depth += 1;
        if self.search.depth > MAX_DEPTH {
            return Err(self.give_up(format!(
                "the search for the cheapest instructions looked at more than {MAX_DEPTH} \
                 operations inside each other"
            )));
        }
        let outcome = match self.mode.counts_values {
            true => self.write(&next, &root, result, &state)?,
            false => self.compare(&next, &root, result, state.clone().fresh(), None)?,
        };
        self.search.depth -= 1;
        let mut looked = std::mem::replace(&mut self.search.looked, outside);
        // What came back to the operation itself does not matter outside of it.
        looked.back_to.split_off(&self.search.open.len());
        self.search.looked.add(&looked);
        // Values are only counted with the real instructions, which are not remembered.
        if !self.mode.counts_values {
            let depth = self.rewrites.len();
            let is_in_circle = !looked.back_to.is_empty();
            if is_in_circle {
                // There can be a better way where not all of these are open.
                question = self.question_here(&next, &state);
                self.search.has_circles = true;
            } else {
                question.rewrites = looked.left_out.is_limited.then_some(depth);
            }
            let places = looked.back_to.iter();
            let back_to = places.map(|place| self.search.number_of(*place)).collect();
            let has_paths = has_unknown || is_in_circle;
            let remembered = Remembered::new(&outcome, has_paths, &looked, depth, back_to);
            self.search.remembered.insert(question, remembered);
        }
        self.after(&state, outcome)
    }

    /// The same question, but only for where the same operations are open, each in the same way,
    /// and as many rewrites are inside each other.
    ///
    /// The answer depends on nothing else. [`Self::not_open`] asks only whether an operation is
    /// open, and not in which order they were opened. What a [`Search`] looks for never changes
    /// while it has the same answers, and [`Search::named`] counts the open operations. An open
    /// operation can have unknown constants also if this one has none, so all conditions count.
    /// At a limit of the steps or the depth, the search has no answer, and remembers none.
    fn question_here(&mut self, operation: &Rc<Described>, state: &State) -> Question {
        let places = 0..self.search.open.len();
        let mut open: Vec<_> = places.map(|place| self.search.number_of(place)).collect();
        open.sort_unstable();
        Question {
            rewrites: Some(self.rewrites.len()),
            open,
            ..Question::new(operation, true, state)
        }
    }

    /// Searches first, and then follows only the best ways to get their instructions, as the
    /// compiler does. Instructions cannot be remembered, so everything would be looked at
    /// again and again otherwise.
    fn write(
        &mut self,
        next: &Rc<Described>,
        root: &Rc<Tree>,
        result: Option<Register>,
        state: &State,
    ) -> Result<Outcome, String> {
        self.mode.counts_values = false;
        let ways = self.cheapest(root, result, state.clone().fresh())?;
        self.mode.counts_values = true;
        let mut outcome = Outcome {
            done: vec![],
            failed: ways.failed,
        };
        for way in ways.done {
            let mut state = state.clone().fresh();
            state.path = way.path;
            let only = Some(way.searched.outermost);
            outcome.extend(self.compare(next, root, result, state, only)?);
        }
        Ok(outcome)
    }

    /// The best ways from before, if they are the best ones here too.
    fn recall(&mut self, question: &Question, state: &State) -> Option<Outcome> {
        let depth = self.rewrites.len();
        let search = &mut self.search;
        let known = search.remembered.get(question)?;
        let rewrites = depth + known.rewrites;
        if question.rewrites.is_none() && rewrites > search.most_rewrites {
            return None;
        }
        let is_back = |open: &Open| {
            open.number
                .is_some_and(|open| known.back_to.contains(&open))
        };
        let places = search.open.iter().enumerate();
        let back_to = places.filter_map(|(place, open)| is_back(open).then_some(place));
        let back_to: BTreeSet<_> = back_to.collect();
        // A new search would note that rewrites lead back, and nobody has done so yet. The
        // operations can have been open in another order before.
        let is_inside = |rewrite: usize| back_to.iter().any(|place| rewrite > *place);
        if self.endless.is_none() && self.rewrites.iter().any(|rewrite| is_inside(rewrite.open)) {
            return None;
        }
        // If one of these ways leads back to another open operation, it is only not cheaper than
        // the rest of it alone.
        search.looked.add(&Looked {
            left_out: LeftOut {
                is_limited: known.is_limited,
                ..LeftOut::default()
            },
            back_to,
            rewrites,
        });
        Some(known.outcome(state))
    }

    /// The constants for which an operation is not open already, and the others, which have no
    /// way here. Costs are never negative, so a way that comes back to an operation that is
    /// still open is never cheaper than the rest of that way alone.
    ///
    /// The rest must be allowed where the operation was open. Where only rules count, that is not
    /// so for a way with a last resort of the whole operation. So an operation can be open twice:
    /// once with rules alone, and inside of that once as a whole. Never more often, so the search
    /// ends: only rewrites make new operations, and their number inside each other has a limit.
    fn not_open(
        &mut self,
        next: &Rc<Described>,
        is_whole: bool,
        state: State,
    ) -> Result<(Option<State>, Vec<State>), String> {
        let open = self.search.open.iter().enumerate();
        let same: Vec<_> = open
            .filter(|(_, open)| open.is_whole || !is_whole)
            .filter_map(|(place, open)| Some((place, open.operation.same_if(next)?)))
            .collect();
        let mut back = vec![];
        let mut left = Some(state);
        for (place, same) in same {
            let Some(state) = left.take() else { break };
            let [yes, no] = self.split_all(state.path.clone(), &same)?;
            if let Some(path) = yes {
                self.note_circle(place, &path);
                self.search.looked.back_to.insert(place);
                back.push(State {
                    path,
                    ..state.clone()
                });
            }
            left = no.map(|path| State { path, ..state });
        }
        Ok((left, back))
    }

    /// Looks for the best ways to write an operation, which is `root` with its description. If
    /// the best way is known already, `only` is the rule that it starts with, or none for a last
    /// resort.
    fn compare(
        &mut self,
        next: &Rc<Described>,
        root: &Rc<Tree>,
        result: Option<Register>,
        state: State,
        only: Option<Option<Chosen>>,
    ) -> Result<Outcome, String> {
        let (state, back) = self.not_open(next, true, state)?;
        let Some(state) = state else {
            return Ok(Outcome {
                done: vec![],
                failed: back,
            });
        };
        let path = state.path.clone();
        self.search.open.push(Open {
            operation: next.clone(),
            is_whole: true,
            number: None,
        });
        let mut outcome = match only {
            Some(None) => Outcome::none(state.clone()),
            _ => self.cheapest_rule(root, result, state.clone(), only.flatten())?,
        };
        if !self.mode.is_copying && !matches!(only, Some(Some(_))) {
            self.fall_back(root, result, &state, &mut outcome)?;
        }
        self.search.open.pop();
        outcome.failed.extend(back);
        // The cases need not stay apart if nothing differs that anybody asks for.
        let takes_any = self.search.takes_any;
        let is_named = self.search.open.len() < self.search.named;
        if outcome.failed.is_empty()
            && !self.mode.counts_values
            && let [first, others @ ..] = &mut *outcome.done
            && others.iter().all(|other| {
                let facts = |state: &State| {
                    let searched = &state.searched;
                    (searched.cost, searched.uses_branch, searched.is_assumed)
                };
                let rule = |state: &State| state.searched.outermost;
                (takes_any || facts(other) == facts(first))
                    && (!is_named || rule(other) == rule(first))
                    && other.free == first.free
            })
        {
            first.path = path;
            outcome.done.truncate(1);
        }
        Ok(outcome)
    }

    /// Compares a last resort with the best ways until now, for all constants. Of two that cost
    /// the same, the one from before stays. `before` is the state before the operation.
    pub(super) fn or_else(
        &mut self,
        before: &State,
        outcome: &mut Outcome,
        mut attempt: impl FnMut(&mut Self, State) -> Result<Outcome, String>,
    ) -> Result<(), String> {
        let mut attempt = |this: &mut Self, state| {
            let mut ways = attempt(this, state)?;
            for way in &mut ways.done {
                way.searched.outermost = None;
            }
            Ok::<_, String>(ways)
        };
        let known = std::mem::take(outcome);
        for none in known.failed {
            let ways = attempt(self, before.with_none(none))?;
            outcome.done.extend(ways.done);
            let failed = ways.failed.into_iter();
            outcome
                .failed
                .extend(failed.map(|none| before.with_none(none)));
        }
        for old in known.done {
            if self.search.takes_any {
                outcome.done.push(old);
                continue;
            }
            let state = State {
                path: old.path.clone(),
                ..before.clone()
            };
            let ways = attempt(self, state)?;
            // Then the constants stay one case.
            if !(ways.done.iter()).any(|new| self.search.is_better(new, &old)) {
                outcome.done.push(old);
                continue;
            }
            let with_old = |path| State {
                path,
                ..old.clone()
            };
            for new in ways.done {
                outcome.done.push(match self.search.is_better(&new, &old) {
                    true => new,
                    false => with_old(new.path),
                });
            }
            let failed = ways.failed.into_iter();
            outcome.done.extend(failed.map(|none| with_old(none.path)));
        }
        Ok(())
    }

    /// Notes if rewrites have led back to this open operation.
    fn note_circle(&mut self, place: usize, path: &Path) {
        let inside = self.rewrites.iter().filter(|rewrite| rewrite.open > place);
        let cycle: Vec<_> = inside
            .map(|rewrite| self.compiler.rules[rewrite.index].rule.name.clone())
            .collect();
        if self.endless.is_none() && !cycle.is_empty() {
            self.endless = Some(Endless {
                cycle,
                example: path.example().clone(),
            });
        }
    }

    /// Notes that a way does not count here.
    fn leave_out(&mut self, mut state: State, left_out: LeftOut) -> State {
        self.search.looked.left_out.add(left_out);
        state.searched.left_out.add(left_out);
        state
    }

    /// A branch around a copy is no way after register allocation: LLVM cannot insert one any more.
    pub(super) fn without_late_branch(&mut self, state: State) -> Outcome {
        let left_out = LeftOut {
            needs_late_branch: true,
            ..LeftOut::default()
        };
        Outcome::none(self.leave_out(state, left_out))
    }

    /// The best way for a last resort of an operation that is another one, such as the opposite
    /// condition. Only rules for this very operation count, and not its own last resorts.
    pub(super) fn apply(
        &mut self,
        root: &Rc<Tree>,
        result: Option<Register>,
        state: State,
    ) -> Result<Outcome, String> {
        let operation = self.describe(root, result, &state);
        let (state, back) = self.not_open(&operation, false, state)?;
        let mut outcome = Outcome::default();
        if let Some(state) = state {
            self.search.open.push(Open {
                operation,
                is_whole: false,
                number: None,
            });
            outcome = self.cheapest_rule(root, result, state, None)?;
            self.search.open.pop();
        }
        outcome.failed.extend(back);
        Ok(outcome)
    }

    fn describe(&self, root: &Rc<Tree>, result: Option<Register>, state: &State) -> Rc<Described> {
        Rc::new(Described {
            parts: Part::all(root, result, &self.search.program),
            // This changes no choice.
            mode: Mode {
                counts_values: false,
                ..self.mode
            },
            free: state.free.clone(),
        })
    }

    /// The cheapest way that starts with a rule for this very operation, or none. If there is an
    /// `only`, no other rule counts.
    fn cheapest_rule(
        &mut self,
        root: &Rc<Tree>,
        result: Option<Register>,
        before: State,
        only: Option<Chosen>,
    ) -> Result<Outcome, String> {
        let compiler = self.compiler;
        // The state is what is left if there is no way.
        let mut cases: Vec<(State, Option<Way>)> = vec![(before.clone().fresh(), None)];
        // The order of the rules changes no result, but with a good way early, more of them
        // can be skipped.
        let takes_any = self.search.takes_any;
        let mut rules: Vec<_> = compiler.rules.iter().enumerate().collect();
        if takes_any {
            rules.sort_by_key(|(_, prepared)| matches!(prepared.rule.action, Action::Rewrite(_)));
        }
        for (index, prepared) in rules {
            if only.is_some_and(|only| only.rule != index) {
                continue;
            }
            if !self.can_write(index, root, result)? {
                continue;
            }
            let mut matches = prepared.matches(root, &self.search.program)?;
            let replacement = match &prepared.rule.action {
                Action::Rewrite(replacement) => Some(replacement),
                _ => None,
            };
            if let Some(replacement) = replacement {
                matches = without_swapped(&self.search.program, replacement, matches);
            }
            for (number, found) in matches.into_iter().enumerate() {
                let chosen = Chosen {
                    rule: index,
                    found: number,
                };
                if only.is_some_and(|only| only != chosen) {
                    continue;
                }
                let slots = self.known_slots(prepared, &found, result);
                if replacement.is_none() && !self.is_usable(prepared, &slots, &before.free) {
                    continue;
                }
                let mut next = vec![];
                for (none, best) in cases {
                    // The values can only add to the cost of the rule.
                    let least = self.search.least(&before, prepared);
                    if best
                        .as_ref()
                        .is_some_and(|best| takes_any || self.search.order_of(best) <= least)
                    {
                        next.push((none, best));
                        continue;
                    }
                    let with = |path| State {
                        path,
                        ..none.clone()
                    };
                    let [yes, no] = compiler.split_by_rule(none.path.clone(), index, &found)?;
                    next.extend(no.map(|path| (with(path), best.clone())));
                    let Some(path) = yes else {
                        continue;
                    };
                    self.count_steps(1)?;
                    let start = with(path).fresh();
                    let outcome = match &prepared.rule.action {
                        Action::Rewrite(_) => self.follow(index, result, &found, start)?,
                        Action::Select(_) => self.emit(index, &found, slots.clone(), start)?,
                        Action::Combine(_) => unreachable!("`Compiler::new` refuses them"),
                    };
                    for state in outcome.failed {
                        let mut none = with(state.path);
                        none.searched.left_out.add(state.searched.left_out);
                        next.push((none, best.clone()));
                    }
                    for mut state in outcome.done {
                        state.searched.outermost = Some(chosen);
                        let cost = prepared.cost.with(state.searched.cost);
                        let way = Way {
                            cost: cost.ok_or_else(|| self.costs_too_much())?,
                            position: prepared.position,
                            state,
                        };
                        let none = with(way.state.path.clone());
                        next.push((none, Some(self.search.better(best.clone(), way))));
                    }
                }
                cases = next;
            }
        }
        let mut outcome = Outcome::default();
        for (none, way) in cases {
            let Some(mut way) = way else {
                outcome.failed.push(none);
                continue;
            };
            way.state.path = none.path;
            way.state.searched.cost = way.cost.cost;
            outcome.done.push(way.state);
        }
        self.after(&before, outcome)
    }

    /// Selects the replacement of a rewrite. A way with more rewrites inside each other than
    /// the limit does not count.
    pub(super) fn follow(
        &mut self,
        index: usize,
        result: Option<Register>,
        found: &Match,
        state: State,
    ) -> Result<Outcome, String> {
        let Action::Rewrite(replacement) = &self.compiler.rules[index].rule.action else {
            unreachable!("only rewrites are followed");
        };
        if self.rewrites.len() >= self.search.most_rewrites {
            let chain = self.rewrites.iter().map(|rewrite| rewrite.index);
            let names = chain.chain([index]);
            let names = names.map(|index| self.compiler.rules[index].rule.name.clone());
            self.limited.get_or_insert_with(|| names.collect());
            let left_out = LeftOut {
                is_limited: true,
                ..LeftOut::default()
            };
            return Ok(Outcome::none(self.leave_out(state, left_out)));
        }
        self.replace(index, replacement, result, found, state)
    }

    /// What `select_by_branch` still needs after its values: the branch on `condition`, whose
    /// operands are in registers now, and a copy. Both are other entries of the work list. So
    /// if the rules for them are missing, that is no mistake of this one.
    pub(super) fn add_branch(
        &mut self,
        condition: &Rc<Tree>,
        state: State,
    ) -> Result<Outcome, String> {
        let Tree::Operation(comparison, compared) = &**condition else {
            unreachable!("the condition is a comparison");
        };
        let compared = compared.iter().map(|value| match **value {
            Tree::Value(_) | Tree::Constant(_) => value.clone(),
            _ => Rc::new(Tree::Value(self.new_virtual())),
        });
        let condition = Rc::new(Tree::Operation(*comparison, compared.collect()));
        let branch = vec![condition, Rc::new(Tree::Label)];
        let branch = Rc::new(Tree::Operation(Operation::Branch, branch));
        let mut used = state.used.clone();
        used.push(None);
        let branch = self.branch(&branch, state)?;
        let copied = copy_of(&Rc::new(Tree::Value(self.new_virtual())));
        let to = self.new_virtual();
        let mut outcome = self.then(branch, |this, state| this.select(&copied, Some(to), state))?;
        self.lacks_branch |= !outcome.failed.is_empty();
        if self.assumes_branch || self.search.takes_any {
            for mut state in std::mem::take(&mut outcome.failed) {
                state.searched.is_assumed = true;
                outcome.done.push(state);
            }
        }
        // The compiler inserts these later.
        for state in &mut outcome.done {
            state.used = used.clone();
            state.searched.uses_branch = true;
        }
        Ok(outcome)
    }
}

impl Question {
    fn new(operation: &Rc<Described>, has_unknown: bool, state: &State) -> Self {
        Self {
            operation: operation.clone(),
            conditions: match has_unknown {
                true => state.path.conditions().to_vec(),
                false => vec![],
            },
            rewrites: None,
            open: vec![],
        }
    }
}

/// Leaves out matches of a rewrite that only swap operands in its result, such as
/// `(xor $b $a)` for `(xor $a $b)`. Rules match both orders, so the costs are the same, and
/// the first one wins. But a rewrite that can follow itself, such as
/// `(eq $a $b)` to `(eq (xor $a $b) 0)`, would have twice as many results each time.
fn without_swapped(program: &Program, replacement: &Node, matches: Vec<Match>) -> Vec<Match> {
    let mut kept: Vec<Match> = vec![];
    for found in matches {
        let is_known = |old: &Match| {
            old.constants == found.constants
                && old.conditions == found.conditions
                && (has_same_nodes(program, old, &found)
                    || names_are_different(program, old)
                        && names_are_different(program, &found)
                        && gives_same(program, [replacement, replacement], [old, &found]))
        };
        if !kept.iter().any(is_known) {
            kept.push(found);
        }
    }
    kept
}

/// Whether each name stands for the same node in both.
fn has_same_nodes(program: &Program, a: &Match, b: &Match) -> bool {
    let mut values = a.values.iter().zip(&b.values);
    values.all(|((_, a), (_, b))| program.is_same_node(a, b))
}

/// Whether no two names stand for the same node. Then the names that a rewrite uses twice,
/// whose values are calculated first, also stand for the same nodes in two matches with the
/// same result.
fn names_are_different(program: &Program, found: &Match) -> bool {
    let values: Vec<_> = found.values.values().collect();
    let others = |place: usize| &values[place + 1..];
    let mut all = values.iter().enumerate();
    all.all(|(place, value)| {
        !others(place)
            .iter()
            .any(|other| program.is_same_node(value, other))
    })
}

/// Whether two results are the same, except for the order of operands that can be swapped.
fn gives_same(program: &Program, nodes: [&Node; 2], found: [&Match; 2]) -> bool {
    match nodes {
        [Node::Register(a), Node::Register(b)] => {
            program.is_same_node(&found[0].values[a], &found[1].values[b])
        }
        [Node::Operation(operation, a), Node::Operation(other, b)] => {
            let is_same = |swap: usize| {
                let pairs = a.iter().enumerate();
                let mut pairs = pairs.map(|(place, a)| [a, &b[place ^ swap]]);
                pairs.all(|pair| gives_same(program, pair, found))
            };
            // Only an offset of 0 that is the second operand is left out.
            let is_constant = |node: &Node| match node {
                Node::Constant(_) | Node::Number(_) => true,
                Node::Register(name) => matches!(*found[0].values[name], Tree::Constant(_)),
                _ => false,
            };
            let can_swap =
                operation.commutes() && !(*operation == ADD && a.iter().any(is_constant));
            operation == other && a.len() == b.len() && (is_same(0) || can_swap && is_same(1))
        }
        [a, b] => a == b,
    }
}
