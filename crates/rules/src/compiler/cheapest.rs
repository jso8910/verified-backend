//! The cheapest way to write a whole expression, for all constants at once.
//!
//! The [`Selector`] tries every rule that applies, with the cheapest way for each value
//! that the rule needs, and takes the cheapest of these ways. docs/decisions.md, "Choosing
//! by the cost of whole expressions", has the order and what counts.
use std::{cmp::Reverse, collections::HashMap, ops::Range, rc::Rc};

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
    /// Somebody asks for the rule that a way starts with, for operations with fewer open ones
    /// than this around them. Then cases with different rules stay apart, also if they cost
    /// the same.
    pub(super) named: usize,
    /// The operations for which the rules are being compared, the outermost one first.
    open: Vec<Open>,
    /// Whether the expression has unknown constants.
    has_unknown: bool,
    looked: Looked,
    /// The best ways, see [`Selector::cheapest`].
    remembered: HashMap<Question, Remembered>,
    /// The answers of [`Selector::by_rules`], with the operation that this is a last resort of.
    by_rules: HashMap<(Option<Rc<Described>>, Question), Remembered>,
    /// See [`Selector::by_rules`].
    is_strict: bool,
    /// In which step a strict search looked at an operation for the first time. If there are
    /// unknown constants, this leaves out all constants: two operations could be the same one.
    seen: HashMap<Rc<Described>, usize>,
    pub(super) steps: usize,
    /// How many operations the search is inside of, also outside of a strict search.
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
    /// The step in which this started.
    since: usize,
    /// See [`Search::seen`].
    seen: Option<usize>,
}

/// The parts of the program that an expression has, by their address, and whether something
/// else uses them too. Everything else is made by the compiler. Each part has a register, and a
/// rule can name the part and this register the same.
///
/// The caller keeps the expression, so nothing new can have one of these addresses.
#[derive(Default)]
pub(super) struct Program(HashMap<*const Tree, (bool, Register)>);

/// Ways that did not count only because of what is around an operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LeftOut {
    /// The outermost open operation that one of them came back to.
    back_to: usize,
    /// Whether one needed more rewrites inside each other than the limit.
    is_limited: bool,
}

/// What the search depended on since [`Selector::cheapest`] started for the innermost
/// operation, besides the operation itself.
#[derive(Default)]
struct Looked {
    left_out: LeftOut,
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
    /// If no rule has a way for these constants: nothing else may be tried instead, see
    /// [`Selector::apply`].
    pub(super) is_final: bool,
    /// Whether the instructions so far have a branch around a copy.
    pub(super) uses_branch: bool,
    /// What the best way starts with, if the last step was a rule.
    pub(super) outermost: Option<Chosen>,
    /// Whether the best way uses the last resort of another operation, see
    /// [`Selector::apply`].
    in_circle: bool,
    /// The only rule to try next. A search has chosen it already, and whether it is one of
    /// those ways.
    only: Option<(Chosen, bool)>,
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

    /// Another way does not count either.
    pub(super) fn leave_out_too(&mut self, other: &Self) {
        self.left_out.add(other.left_out);
    }
}

/// A question about an operation, whose answer does not depend on what is around it.
#[derive(PartialEq, Eq, Hash)]
struct Question {
    operation: Rc<Described>,
    conditions: Vec<Kept>,
    /// How many rewrites it is inside of, if the limit for them mattered.
    rewrites: Option<usize>,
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
    /// See [`Search::seen`].
    AnyConstant,
    Symbol,
    Label,
    NoResult,
}

/// The answer to one [`Question`].
struct Remembered {
    cases: Vec<Known>,
    /// How many more rewrites were inside each other while looking for them.
    rewrites: usize,
    /// The steps that looked for them.
    steps: Range<usize>,
}

struct Known {
    /// None if the question has no unknown constant. Then it is the path of whoever asks.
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

/// Everything that decides between two ways. The least one is the best. The first number
/// only counts if registers are saved.
type Order = (Option<Reverse<usize>>, RuleCost, usize);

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
        has_unknown: bool,
        free: Vec<ArchitecturalRegister>,
        [most_steps, most_rewrites]: [usize; 2],
    ) -> Self {
        Self {
            program,
            has_unknown,
            free,
            most_steps,
            most_rewrites,
            ..Self::default()
        }
    }

    /// Whether any way will do. For [`Selector::by_rules`], only the cases count.
    fn is_any_enough(&self) -> bool {
        self.takes_any || self.is_strict
    }

    /// Forgets everything, for another search about the same program.
    pub(super) fn restart(&mut self, saves_registers: bool) {
        *self = Self {
            saves_registers,
            takes_any: self.takes_any,
            named: self.named,
            ..Self::new(
                std::mem::take(&mut self.program),
                self.has_unknown,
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

    /// The order of a way that leaves these registers.
    fn order(&self, free: &[ArchitecturalRegister], cost: RuleCost, position: usize) -> Order {
        let free = self.saves_registers.then_some(Reverse(free.len()));
        (free, cost, position)
    }

    fn order_of(&self, way: &Way) -> Order {
        self.order(&way.state.free, way.cost, way.position)
    }

    /// The order of the best way that could start with this rule: its values cost nothing.
    fn least(&self, free: &[ArchitecturalRegister], rule: &Prepared) -> Order {
        self.order(free, rule.cost, rule.position)
    }

    /// The first one if both are equal.
    fn better(&self, old: Option<Way>, new: Way) -> Way {
        match old {
            Some(old) if self.order_of(&old) <= self.order_of(&new) => old,
            _ => new,
        }
    }

    /// The better one of two ways, each for the constants of its own path. The first one if
    /// both are equal. No rule decides between them, because some start with none.
    fn better_state(&self, old: Rc<State>, new: State) -> Rc<State> {
        let order = |state: &State| {
            let free = self.saves_registers.then_some(Reverse(state.free.len()));
            (free, state.searched.cost)
        };
        match order(&old) <= order(&new) {
            true => old,
            false => Rc::new(new),
        }
    }

    /// Adds a way for [`State::circle`].
    pub(super) fn best_circle(&self, old: Option<Rc<State>>, new: State) -> Rc<State> {
        let new = State {
            circle: None,
            ..new
        };
        match old {
            Some(old) => self.better_state(old, new),
            None => Rc::new(new),
        }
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

impl Search {
    /// The key for [`Search::seen`].
    fn seen_as(&self, operation: &Rc<Described>) -> Rc<Described> {
        match self.has_unknown {
            true => Rc::new(operation.without_constants()),
            false => operation.clone(),
        }
    }

    fn open(&mut self, operation: &Rc<Described>) {
        let seen = match self.is_strict {
            true => self.seen.get(&self.seen_as(operation)).copied(),
            false => None,
        };
        self.open.push(Open {
            operation: operation.clone(),
            since: self.steps,
            seen,
        });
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

impl Default for LeftOut {
    fn default() -> Self {
        Self {
            back_to: usize::MAX,
            is_limited: false,
        }
    }
}

impl LeftOut {
    fn add(&mut self, other: Self) {
        self.back_to = self.back_to.min(other.back_to);
        self.is_limited |= other.is_limited;
    }
}

impl Looked {
    fn add(&mut self, other: &Self) {
        self.left_out.add(other.left_out);
        self.rewrites = self.rewrites.max(other.rewrites);
    }
}

impl Described {
    fn without_constants(&self) -> Self {
        let parts = self.parts.iter().map(|part| match part {
            Part::Constant(_) => Part::AnyConstant,
            part => part.clone(),
        });
        Self {
            parts: parts.collect(),
            mode: self.mode,
            free: self.free.clone(),
        }
    }

    fn has_unknown(&self) -> bool {
        let mut parts = self.parts.iter();
        parts.any(|part| matches!(part, Part::Constant(constant) if constant.has_unknown()))
    }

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
            circle: None,
        }
    }

    /// The same constants, but nothing is done yet.
    pub(super) fn fresh(self) -> Self {
        Self {
            used: Used::default(),
            searched: Searched::default(),
            circle: None,
            ..self
        }
    }
}

impl Remembered {
    /// `has_unknown` says whether the question has unknown constants.
    fn new(outcome: &Outcome, has_unknown: bool, rewrites: usize, steps: Range<usize>) -> Self {
        let known = |state: &State, is_done| {
            let mut searched = state.searched;
            // What came back only came back to the operation itself.
            searched.left_out.back_to = usize::MAX;
            searched.is_final = false;
            Known {
                path: has_unknown.then(|| state.path.clone()),
                is_done,
                free: state.free.clone(),
                used: state.used.clone(),
                searched,
            }
        };
        let done = outcome.done.iter().map(|state| known(state, true));
        let failed = outcome.failed.iter().map(|state| known(state, false));
        Self {
            cases: done.chain(failed).collect(),
            rewrites,
            steps,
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
                circle: None,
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
                outermost: state.searched.outermost,
                in_circle: state.searched.in_circle,
                ..Searched::default()
            };
            state.circle = before.circle.clone();
        }
        for state in &mut outcome.failed {
            state.used = before.used.clone();
            let left_out = state.searched.left_out;
            state.searched = before.searched;
            state.searched.left_out.add(left_out);
            state.circle = before.circle.clone();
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
        let search = &mut self.search;
        let start = search.steps;
        // Whether a way leads back can depend on the constants of what is open. This decides
        // about last resorts only while the search is strict.
        let has_unknown = root.has_unknown() || search.is_strict && search.has_unknown;
        if search.is_strict {
            let key = search.seen_as(&next);
            search.seen.entry(key).or_insert(start);
        }
        let mut question = Question::new(&next, has_unknown, &state);
        for rewrites in [None, Some(self.rewrites.len())] {
            question.rewrites = rewrites;
            // The instructions of what is remembered are not known, see `write`.
            if !self.mode.counts_values
                && let Some(outcome) = self.recall(&question, &state)
            {
                return self.after(&state, outcome);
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
            false => self.compare(&next, &root, result, state.clone().fresh())?,
        };
        self.search.depth -= 1;
        let looked = std::mem::replace(&mut self.search.looked, outside);
        self.search.looked.add(&looked);
        // Otherwise, there can be a better way when the outer operation is not open. Values
        // are only counted with the real instructions, which are not remembered.
        if looked.left_out.back_to >= self.search.open.len() && !self.mode.counts_values {
            let depth = self.rewrites.len();
            question.rewrites = looked.left_out.is_limited.then_some(depth);
            let rewrites = looked.rewrites - depth;
            let steps = start..self.search.steps;
            let remembered = Remembered::new(&outcome, has_unknown, rewrites, steps);
            self.search.remembered.insert(question, remembered);
        }
        self.after(&state, outcome)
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
            let only = way.searched.outermost;
            state.searched.only = only.map(|only| (only, way.searched.in_circle));
            outcome.extend(self.compare(next, root, result, state)?);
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
        // If one of these ways leads back to an open operation, it is only not cheaper than the
        // rest of it alone. But in a strict search, what leads back also decides which last
        // resorts there are. So no operation may be open that these steps looked at. If it was
        // open during all of them, they did not: such an answer is not remembered.
        let may_lead_back = |open: &Open| {
            open.since >= known.steps.start && open.seen.is_some_and(|seen| seen <= known.steps.end)
        };
        if search.is_strict && search.open.iter().any(may_lead_back) {
            return None;
        }
        search.looked.add(&Looked {
            left_out: LeftOut {
                is_limited: question.rewrites.is_some(),
                ..LeftOut::default()
            },
            rewrites,
        });
        Some(known.outcome(state))
    }

    /// Looks for the best ways to write an operation, which is `root` with its description.
    fn compare(
        &mut self,
        next: &Rc<Described>,
        root: &Rc<Tree>,
        result: Option<Register>,
        state: State,
    ) -> Result<Outcome, String> {
        // Costs are never negative, so a way that comes back to an operation that is still
        // open is never cheaper than the rest of that way alone.
        let open = self.search.open.iter().enumerate();
        let same: Vec<_> = open
            .filter_map(|(place, open)| Some((place, open.operation.same_if(next)?)))
            .collect();
        let mut back = vec![];
        let mut left = Some(state);
        for (place, same) in same {
            let Some(state) = left.take() else { break };
            let [yes, no] = self.split_all(state.path.clone(), &same)?;
            if let Some(path) = yes {
                self.note_circle(place, &path);
                let left_out = LeftOut {
                    back_to: place,
                    ..LeftOut::default()
                };
                let state = State {
                    path,
                    ..state.clone()
                };
                back.push(self.leave_out(state, left_out));
            }
            left = no.map(|path| State { path, ..state });
        }
        let Some(state) = left else {
            return Ok(Outcome {
                done: vec![],
                failed: back,
            });
        };
        let path = state.path.clone();
        self.search.open(next);
        let mut outcome = self.apply(root, result, state)?;
        if !self.mode.is_copying && !outcome.failed.is_empty() {
            self.fall_back(root, result, &mut outcome)?;
        }
        self.compare_circles(&mut outcome);
        self.search.open.pop();
        outcome.failed.extend(back);
        // The cases need not stay apart if nothing differs that anybody asks for.
        let is_any_enough = self.search.is_any_enough();
        let is_named = self.search.open.len() < self.search.named;
        if outcome.failed.is_empty()
            && !self.mode.counts_values
            && let [first, others @ ..] = &mut *outcome.done
            && others.iter().all(|other| {
                let facts = |state: &State| (state.searched.cost, state.searched.uses_branch);
                let rule = |state: &State| state.searched.outermost;
                (is_any_enough || facts(other) == facts(first))
                    && (!is_named || rule(other) == rule(first))
                    && other.free == first.free
            })
        {
            first.path = path;
            outcome.done.truncate(1);
        }
        Ok(outcome)
    }

    /// Everything was tried: takes [`State::circle`] if it is the best way.
    pub(super) fn compare_circles(&self, outcome: &mut Outcome) {
        let take = |none: State, way: &State| State {
            path: none.path,
            ..way.clone()
        };
        for mut state in std::mem::take(&mut outcome.done) {
            // Otherwise, a rule can be the reason for this, but of another operation.
            state.searched.in_circle = false;
            outcome.done.push(match state.circle.take() {
                Some(circle) => {
                    let best = self.search.better_state(circle, state.clone());
                    take(state, &best)
                }
                None => state,
            });
        }
        for mut state in std::mem::take(&mut outcome.failed) {
            state.searched.is_final = false;
            match state.circle.take() {
                Some(circle) => outcome.done.push(take(state, &circle)),
                None => outcome.failed.push(state),
            }
        }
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

    /// The best way that starts with a rule for this very operation. The caller tries
    /// something else for constants without a way, such as the opposite condition or a branch.
    ///
    /// Such a last resort never wins against a rule. But a rule can have no way only because
    /// it leads back to something that is open. Then the operation has no way here at all: the
    /// last resort could be cheaper, and the cost would depend on where the search started. So
    /// [`Selector::by_rules`] decides, for which nothing is around the operation.
    ///
    /// If rules cannot write it, they can still lead to another operation that has a last
    /// resort. The best of these ways is in [`State::circle`] of a state without a way, and the
    /// caller compares it with the last resorts of this operation. So one more rewrite can
    /// never take away the only way, or make it dearer.
    ///
    /// The last resort of an operation can be another one, such as the `select` with the
    /// opposite condition. If rules can only write that one by leading back to the first one,
    /// they cannot write it at all, and the next last resort is tried.
    pub(super) fn apply(
        &mut self,
        root: &Rc<Tree>,
        result: Option<Register>,
        state: State,
    ) -> Result<Outcome, String> {
        let operation = &self.describe(root, result, &state);
        // `compare` has opened the operation itself, but not its last resorts. They are other
        // operations for all constants, so no condition decides this.
        let innermost = self.search.open.last();
        let is_new = innermost.is_none_or(|open| open.operation != *operation);
        let has_last_resort = matches!(result, Some(Register::Physical(_)))
            || matches!(
                root.root(),
                Some(
                    Operation::Branch | Operation::Compare(_) | Operation::Copy | Operation::Select
                )
            );
        if !has_last_resort {
            return self.cheapest_rule(operation, root, result, state, is_new);
        }
        if self.search.is_strict {
            // The innermost open operation is this one, or the one that this is a last resort
            // of. There is none around a branch of the program.
            let itself = self.search.open.len().saturating_sub(1);
            let is_inside = !self.rewrites.is_empty();
            let mut outcome = self.cheapest_rule(operation, root, result, state, is_new)?;
            for state in &mut outcome.failed {
                let left_out = state.searched.left_out;
                state.searched.is_final =
                    left_out.back_to < itself || left_out.is_limited && is_inside;
            }
            return Ok(outcome);
        }
        let alone = self.by_rules(operation, root, result, &state, is_new)?;
        let again = |cases: Vec<State>| {
            let cases = cases.into_iter().map(|case| State {
                path: case.path,
                ..state.clone()
            });
            cases.collect()
        };
        let with_rules = match alone.failed.is_empty() {
            true => vec![state.clone()],
            false => again(alone.done),
        };
        let mut outcome = Outcome::default();
        for state in again(alone.failed) {
            let only = state.searched.only;
            if only.is_some_and(|(_, in_circle)| !in_circle) {
                outcome.failed.push(state);
                continue;
            }
            let ways = self.cheapest_rule(operation, root, result, state.clone(), is_new)?;
            outcome
                .failed
                .extend(ways.failed.into_iter().map(|mut none| {
                    none.searched.only = only;
                    none
                }));
            for mut way in ways.done {
                way.searched.in_circle = true;
                if self.search.takes_any || only.is_some() {
                    outcome.done.push(way);
                    continue;
                }
                let none = State {
                    path: way.path.clone(),
                    ..state.clone()
                };
                let circle = self.search.best_circle(state.circle.clone(), way);
                outcome.failed.push(State {
                    circle: Some(circle),
                    ..none
                });
            }
        }
        for state in with_rules {
            let mut ways = self.cheapest_rule(operation, root, result, state, is_new)?;
            for state in &mut ways.failed {
                state.searched.is_final = true;
            }
            outcome.extend(ways);
        }
        Ok(outcome)
    }

    /// For which constants rules can write an operation if nothing is around it, except the
    /// operation that it is a last resort of. Only which cases have a way counts here, not
    /// their costs.
    ///
    /// The operations inside may need a last resort too. While this looks for an answer, one
    /// is only taken if it depends on nothing that is open. Otherwise, two operations that
    /// only lead to each other would each have a way if the other one has none. So neither
    /// has one, and each takes the cheapest last resort of both, see [`Selector::apply`].
    ///
    /// Nothing that was found before may be used, because the answer would then depend on
    /// what was asked before.
    fn by_rules(
        &mut self,
        operation: &Rc<Described>,
        root: &Rc<Tree>,
        result: Option<Register>,
        state: &State,
        is_new: bool,
    ) -> Result<Outcome, String> {
        let innermost = self.search.open.last();
        let around = innermost
            .filter(|_| is_new)
            .map(|open| open.operation.clone());
        // A way can lead back to the operation around it only for some of its constants.
        let has_unknown = root.has_unknown() || around.as_ref().is_some_and(|it| it.has_unknown());
        let question = Question::new(operation, has_unknown, state);
        let question = (around.clone(), question);
        if let Some(known) = self.search.by_rules.get(&question) {
            return Ok(known.outcome(state));
        }
        let rewrites = std::mem::take(&mut self.rewrites);
        let search = &mut self.search;
        let open = std::mem::take(&mut search.open);
        let looked = std::mem::take(&mut search.looked);
        let remembered = std::mem::take(&mut search.remembered);
        search.is_strict = true;
        if let Some(around) = &around {
            search.open(around);
        }
        let counts_values = std::mem::take(&mut self.mode.counts_values);
        let state = state.clone().fresh();
        let outcome = self.cheapest_rule(operation, root, result, state, true)?;
        self.mode.counts_values = counts_values;
        self.rewrites = rewrites;
        let search = &mut self.search;
        search.open = open;
        search.looked = looked;
        search.remembered = remembered;
        search.seen.clear();
        search.is_strict = false;
        let answer = Remembered::new(&outcome, has_unknown, 0, 0..0);
        search.by_rules.insert(question, answer);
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

    /// The cheapest way that starts with a rule for this very operation, or none.
    /// `is_new` says that it is not open already.
    fn cheapest_rule(
        &mut self,
        operation: &Rc<Described>,
        root: &Rc<Tree>,
        result: Option<Register>,
        mut before: State,
        is_new: bool,
    ) -> Result<Outcome, String> {
        let compiler = self.compiler;
        let only = before.searched.only.take().map(|(only, _)| only);
        if is_new {
            self.search.open(operation);
        }
        // The state is what is left if there is no way.
        let mut cases: Vec<(State, Option<Way>)> = vec![(before.clone().fresh(), None)];
        // The order of the rules changes no result, but with a good way early, more of them
        // can be skipped.
        let is_any_enough = self.search.is_any_enough();
        let mut rules: Vec<_> = compiler.rules.iter().enumerate().collect();
        if is_any_enough {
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
                    let least = self.search.least(&before.free, prepared);
                    if best
                        .as_ref()
                        .is_some_and(|best| is_any_enough || self.search.order_of(best) <= least)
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
        if is_new {
            self.search.open.pop();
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
            return Ok(Outcome {
                done: vec![],
                failed: vec![self.leave_out(state, left_out)],
            });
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
            outcome.done.append(&mut outcome.failed);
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
