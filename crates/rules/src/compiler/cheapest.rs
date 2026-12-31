//! The cheapest way to write a whole expression, for all constants at once.
//!
//! The [`Selector`] takes the first rule that applies. Here, it tries every rule that
//! applies, with the cheapest way for each value that the rule needs, and takes the
//! cheapest of these ways. Only the choice differs: rules match, are inserted and are
//! replaced by the same functions. docs/decisions.md, "Choosing by the cost of whole
//! expressions", has the order and what counts.
use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    mem::discriminant,
    rc::Rc,
};

use isa_spec::isa_specification::ArchitecturalRegister;

use super::{
    ADD, Action, Compiler, Constants, Cost, Followed, Free, MAX_REWRITES, Match, Operation,
    Outcome, Prepared, Register, Selector, State, Tree, equal, is_same_register, is_same_tree,
};
use crate::{
    cost::WayCost,
    number::Number,
    paths::{Kept, Path},
};

/// What a [`Selector`] needs only to compare whole expressions.
#[derive(Default)]
pub(super) struct Search {
    /// The operations for which the rules are being compared, the outermost one first.
    open: Vec<Open>,
    /// Values that something else uses too. Each is this very node, not an equal one.
    shared: Vec<Rc<Tree>>,
    /// All rules, by [`Prepared::least`]. The order changes no result, but with a good way
    /// early, more rules can be skipped.
    cheap_first: Rc<[usize]>,
    looked: Looked,
    remembered: HashMap<Question, Remembered>,
}

/// What the search depended on since [`Selector::cheapest`] started for the innermost
/// operation, besides the operation itself.
struct Looked {
    /// The outermost open operation that a way came back to, so that it did not count.
    back_to: usize,
    /// The most rewrites that were inside each other.
    rewrites: usize,
    /// Whether a way needed more rewrites than the limit.
    is_limited: bool,
}

/// An operation for which the best ways are known, without anything that changes no cost:
/// the numbers of new registers, and constants that it does not have.
/// [`Compiler::costs`] always makes new registers, so none run out, and there are no free ones
/// to compare.
#[derive(PartialEq, Eq, Hash)]
struct Question {
    parts: Vec<Part>,
    is_copying: bool,
    conditions: Vec<Kept>,
    /// How many rewrites it is inside of, if the limit for them mattered.
    rewrites: Option<usize>,
}

/// One part of an operation, in the order of [`Part::all`].
#[derive(PartialEq, Eq, Hash)]
enum Part {
    /// Its operands follow.
    Operation(Operation, usize),
    /// The same node as the operation with this number. An equal one is not enough, because
    /// a rule can name a value twice only if it is the same one.
    Again(usize),
    /// Something else uses the next operation too.
    Shared,
    /// A new register, by the order in which they appear.
    Virtual(usize),
    Physical(ArchitecturalRegister),
    Constant(Number),
    Symbol,
    Label,
    NoResult,
}

/// The best ways for one [`Question`].
struct Remembered {
    /// The path is that of the question if the operation has no unknown constant. A case
    /// without a way has nothing else.
    cases: Vec<(Option<Path>, Option<Found>)>,
    /// How many more rewrites were inside each other while looking for them.
    rewrites: usize,
}

struct Found {
    used: Vec<Option<usize>>,
    cost: Cost,
}

/// An operation, and everything that decides which ways there are.
#[derive(Clone, Debug)]
struct Open {
    root: Rc<Tree>,
    result: Option<Register>,
    free: Vec<ArchitecturalRegister>,
    is_copying: bool,
}

/// The best way so far for some constants.
#[derive(Clone)]
struct Way {
    cost: WayCost,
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
    /// If the expression has no unknown constants, see [`super::Answer::used`].
    pub used: Vec<Option<usize>>,
}

impl Way {
    /// The least one is the best.
    fn order(&self) -> (WayCost, usize) {
        (self.cost, self.position)
    }
}

impl Prepared<'_> {
    /// [`Way::order`] of a way that starts with this rule, if its values cost nothing.
    fn least(&self) -> (WayCost, usize) {
        (self.cost.with(Cost::default()), self.position)
    }
}

impl Compiler<'_> {
    /// What the cheapest instructions for an expression cost, by cases of its unknown
    /// constants. Together, the cases have exactly the constants of `path`, each one once.
    /// So the costs of several expressions can be compared: take the path of each case for
    /// the next expression.
    ///
    /// `shared` are parts of the expression that something else uses too, so they may be in a
    /// register anyway and cost nothing here. A rule can still cover them. These must be the
    /// same nodes, not equal ones.
    pub fn costs(
        &self,
        is_used: &[bool],
        tree: &Rc<Tree>,
        shared: &[Rc<Tree>],
        path: Path,
    ) -> Result<Vec<Case>, String> {
        let free = Free::New {
            is_allocated: false,
        };
        let mut selector = self.selector(is_used, tree, &free);
        let shared = shared.iter().filter(|part| !Rc::ptr_eq(part, tree));
        let mut cheap_first: Vec<_> = (0..self.rules.len()).collect();
        cheap_first.sort_by_key(|index| self.rules[*index].least());
        selector.search = Some(Search {
            cheap_first: cheap_first.into(),
            shared: shared.cloned().collect(),
            ..Search::default()
        });
        let state = State {
            path: path.brief(),
            free: vec![],
            used: vec![],
            inserted: vec![],
            cost: Cost::default(),
        };
        let outcome = selector.select_root(tree, None, state)?;
        let done = outcome.done.into_iter().map(|state| Case {
            path: state.path,
            cost: Some(state.cost),
            used: match tree.has_unknown() {
                true => vec![],
                false => state.used,
            },
        });
        let failed = outcome.failed.into_iter().map(|state| Case {
            path: state.path,
            cost: None,
            used: vec![],
        });
        Ok(done.chain(failed).collect())
    }
}

impl Default for Looked {
    fn default() -> Self {
        Self {
            back_to: usize::MAX,
            rewrites: 0,
            is_limited: false,
        }
    }
}

impl Looked {
    fn add(&mut self, other: &Self) {
        self.back_to = self.back_to.min(other.back_to);
        self.rewrites = self.rewrites.max(other.rewrites);
        self.is_limited |= other.is_limited;
    }
}

impl Part {
    /// Everything about an operation that can change what it costs.
    fn all(open: &Open, shared: &[Rc<Tree>]) -> Vec<Self> {
        let (mut parts, mut registers) = (vec![], vec![]);
        match open.result {
            Some(result) => parts.push(Self::register(result, &mut registers)),
            None => parts.push(Self::NoResult),
        }
        Self::add(&open.root, shared, &mut vec![], &mut registers, &mut parts);
        parts
    }

    fn add<'t>(
        tree: &'t Rc<Tree>,
        shared: &[Rc<Tree>],
        operations: &mut Vec<&'t Rc<Tree>>,
        registers: &mut Vec<u32>,
        parts: &mut Vec<Self>,
    ) {
        parts.push(match &**tree {
            Tree::Operation(operation, operands) => {
                let mut known = operations.iter();
                if let Some(place) = known.position(|known| Rc::ptr_eq(known, tree)) {
                    parts.push(Self::Again(place));
                    return;
                }
                operations.push(tree);
                if shared.iter().any(|part| Rc::ptr_eq(part, tree)) {
                    parts.push(Self::Shared);
                }
                parts.push(Self::Operation(*operation, operands.len()));
                let mut operands: Vec<_> = operands.iter().collect();
                if can_swap(*operation, &operands) {
                    operands.sort_by_key(|operand| shape(operand));
                }
                for operand in operands {
                    Self::add(operand, shared, operations, registers, parts);
                }
                return;
            }
            Tree::Value(register) => Self::register(*register, registers),
            Tree::Constant(number) => Self::Constant(number.clone()),
            Tree::Symbol => Self::Symbol,
            Tree::Label => Self::Label,
        });
    }

    fn register(register: Register, known: &mut Vec<u32>) -> Self {
        match register {
            Register::Physical(register) => Self::Physical(register),
            Register::Virtual(number) => {
                let place = known.iter().position(|known| *known == number);
                Self::Virtual(place.unwrap_or_else(|| {
                    known.push(number);
                    known.len() - 1
                }))
            }
        }
    }
}

/// Whether the order of the operands changes nothing. Rules match both orders, but only an
/// offset of 0 that is the second operand is left out.
fn can_swap(operation: Operation, operands: &[&Rc<Tree>]) -> bool {
    let is_constant = |operand: &&Rc<Tree>| matches!(***operand, Tree::Constant(_));
    operation.commutes() && !(operation == ADD && operands.iter().any(is_constant))
}

/// A number to order operands by. It leaves out which registers there are, because their
/// numbers mean nothing. If two operands have the same one, their order stays, and then an
/// operation can only be compared twice.
fn shape(tree: &Tree) -> u64 {
    let mut hasher = DefaultHasher::new();
    discriminant(tree).hash(&mut hasher);
    match tree {
        Tree::Operation(operation, operands) => {
            operation.hash(&mut hasher);
            let mut shapes: Vec<_> = operands.iter().map(|operand| shape(operand)).collect();
            if can_swap(*operation, &operands.iter().collect::<Vec<_>>()) {
                shapes.sort();
            }
            shapes.hash(&mut hasher);
        }
        Tree::Value(Register::Physical(register)) => register.hash(&mut hasher),
        Tree::Constant(number) => number.hash(&mut hasher),
        Tree::Value(Register::Virtual(_)) | Tree::Symbol | Tree::Label => {}
    }
    hasher.finish()
}

impl Open {
    /// What must hold for the constants so that both are the same operation. None if they
    /// never are. New registers can have other numbers, but no cost depends on those.
    fn same_if(&self, other: &Self) -> Option<Match> {
        let mut renamed = vec![];
        let mut same = Match::default();
        let is_same = self.free == other.free
            && self.is_copying == other.is_copying
            && is_same_tree(&self.root, &other.root, &mut renamed, &mut |a, b| {
                let is_equal = equal(a, b);
                if is_equal.has_constants() && a != b {
                    same.conditions.push(is_equal);
                    return true;
                }
                a == b || is_equal.evaluate(&Constants::new()) == Ok(1)
            })
            && match (self.result, other.result) {
                (Some(a), Some(b)) => is_same_register(a, b, &mut renamed),
                (a, b) => a == b,
            };
        is_same.then_some(same)
    }
}

impl State {
    /// Ways that started with nothing, after everything until here.
    fn then(&self, mut outcome: Outcome) -> Outcome {
        for state in &mut outcome.done {
            let mut used = self.used.clone();
            used.append(&mut state.used);
            state.used = used;
            state.cost = self.cost + state.cost;
        }
        for state in &mut outcome.failed {
            state.used.clone_from(&self.used);
            state.cost = self.cost;
        }
        outcome
    }
}

impl Selector<'_> {
    fn search(&mut self) -> &mut Search {
        self.search.as_mut().expect("only a search calls this")
    }

    /// `select` for the search. `root` is the operation that calculates `tree`.
    pub(super) fn cheapest(
        &mut self,
        tree: &Rc<Tree>,
        root: &Rc<Tree>,
        result: Option<Register>,
        state: State,
    ) -> Result<Outcome, String> {
        if self
            .search()
            .shared
            .iter()
            .any(|part| Rc::ptr_eq(part, tree))
        {
            return Ok(Outcome {
                done: vec![state],
                failed: vec![],
            });
        }
        let next = self.open(root, result, &state);
        let mut question = Question {
            parts: Part::all(&next, &self.search().shared),
            is_copying: next.is_copying,
            conditions: match root.has_unknown() {
                true => state.path.conditions().to_vec(),
                false => vec![],
            },
            rewrites: None,
        };
        for rewrites in [None, Some(self.rewrites.len())] {
            question.rewrites = rewrites;
            if let Some(outcome) = self.recall(&question, &state) {
                return Ok(outcome);
            }
        }
        let looked = Looked {
            rewrites: self.rewrites.len(),
            ..Looked::default()
        };
        let outside = std::mem::replace(&mut self.search().looked, looked);
        let before = state.clone();
        let outcome = self.compare(
            &next,
            State {
                used: vec![],
                cost: Cost::default(),
                ..state
            },
        )?;
        let looked = std::mem::replace(&mut self.search().looked, outside);
        self.search().looked.add(&looked);
        // Otherwise, there can be a better way when the outer operation is not open.
        if looked.back_to >= self.search().open.len() {
            question.rewrites = looked.is_limited.then_some(self.rewrites.len());
            let found = |state: &State| Found {
                used: state.used.clone(),
                cost: state.cost,
            };
            let path = |state: &State| root.has_unknown().then(|| state.path.clone());
            let done = outcome
                .done
                .iter()
                .map(|state| (path(state), Some(found(state))));
            let failed = outcome.failed.iter().map(|state| (path(state), None));
            let remembered = Remembered {
                cases: done.chain(failed).collect(),
                rewrites: looked.rewrites - self.rewrites.len(),
            };
            self.search().remembered.insert(question, remembered);
        }
        Ok(before.then(outcome))
    }

    /// The best ways from before, if they are the best ones here too.
    fn recall(&mut self, question: &Question, state: &State) -> Option<Outcome> {
        let depth = self.rewrites.len();
        let search = self.search.as_mut()?;
        let known = search.remembered.get(question)?;
        let rewrites = depth + known.rewrites;
        if question.rewrites.is_none() && rewrites > MAX_REWRITES {
            return None;
        }
        // Nothing else depends on what is open here. If one of these ways leads back to an
        // open operation, it is only not cheaper than the rest of it alone.
        search.looked.add(&Looked {
            rewrites,
            is_limited: question.rewrites.is_some(),
            ..Looked::default()
        });
        let mut outcome = Outcome::default();
        for (path, way) in &known.cases {
            let mut state = State {
                path: path.as_ref().unwrap_or(&state.path).clone(),
                ..state.clone()
            };
            let Some(way) = way else {
                outcome.failed.push(state);
                continue;
            };
            state.used.extend(&way.used);
            state.cost = state.cost + way.cost;
            outcome.done.push(state);
        }
        Some(outcome)
    }

    /// Looks for the best ways to write an operation.
    fn compare(&mut self, next: &Open, state: State) -> Result<Outcome, String> {
        // Costs are never negative, so a way that comes back to an operation that is still
        // open is never cheaper than the rest of that way alone.
        let open = self.search().open.iter().enumerate();
        let same: Vec<_> = open
            .filter_map(|(place, open)| Some((place, open.same_if(next)?)))
            .collect();
        let mut back = vec![];
        let mut left = Some(state);
        for (place, same) in same {
            let Some(state) = left.take() else { break };
            let [yes, no] = self.split_all(state.path.clone(), &same)?;
            if let Some(path) = yes {
                let looked = &mut self.search().looked;
                looked.back_to = looked.back_to.min(place);
                back.push(State {
                    path,
                    ..state.clone()
                });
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
        self.search().open.push(next.clone());
        let mut outcome = self.apply_rules(&next.root, next.result, state)?;
        if !self.mode.is_copying && !outcome.failed.is_empty() {
            self.fall_back(&next.root, next.result, &mut outcome)?;
        }
        self.search().open.pop();
        // The cases need not stay apart if nothing differs.
        if outcome.failed.is_empty()
            && let [first, others @ ..] = &mut *outcome.done
            && others.iter().all(|other| other.cost == first.cost)
        {
            first.path = path;
            outcome.done.truncate(1);
        }
        outcome.failed.extend(back);
        Ok(outcome)
    }

    fn open(&self, root: &Rc<Tree>, result: Option<Register>, state: &State) -> Open {
        Open {
            root: root.clone(),
            result,
            free: state.free.clone(),
            is_copying: self.mode.is_copying,
        }
    }

    /// `apply_rules` for the search: the cheapest way that starts with a rule for this very
    /// operation, or none.
    pub(super) fn cheapest_rule(
        &mut self,
        root: &Rc<Tree>,
        result: Option<Register>,
        before: State,
    ) -> Result<Outcome, String> {
        let compiler = self.compiler;
        let open = self.open(root, result, &before);
        self.search().open.push(open);
        let mut cases: Vec<(Path, Option<Way>)> = vec![(before.path.clone(), None)];
        let cheap_first = self.search().cheap_first.clone();
        for &index in &*cheap_first {
            let prepared = &compiler.rules[index];
            if !self.can_write(index, root, result)? {
                continue;
            }
            for found in prepared.matches(root)? {
                let slots = self.known_slots(prepared, &found, result);
                let is_rewrite = matches!(prepared.rule.action, Action::Rewrite(_));
                if !is_rewrite && !self.is_usable(prepared, &slots, &before.free) {
                    continue;
                }
                let mut next = vec![];
                for (path, best) in cases {
                    // The values can only add to the cost of the rule.
                    if best
                        .as_ref()
                        .is_some_and(|best| best.order() <= prepared.least())
                    {
                        next.push((path, best));
                        continue;
                    }
                    let [yes, no] = compiler.split_by_rule(path, index, &found)?;
                    next.extend(no.map(|path| (path, best.clone())));
                    let Some(path) = yes else {
                        continue;
                    };
                    let start = State {
                        path,
                        used: vec![],
                        cost: Cost::default(),
                        ..before.clone()
                    };
                    let outcome = match &prepared.rule.action {
                        Action::Rewrite(_) => self.follow(index, root, result, &found, start)?,
                        Action::Select(_) => self.emit(index, &found, slots.clone(), start)?,
                        Action::Combine(_) => unreachable!("`Compiler::new` refuses them"),
                    };
                    let failed = outcome.failed.into_iter();
                    next.extend(failed.map(|state| (state.path, best.clone())));
                    next.extend(outcome.done.into_iter().map(|state| {
                        let way = Way {
                            cost: prepared.cost.with(state.cost),
                            position: prepared.position,
                            state,
                        };
                        let path = way.state.path.clone();
                        (path, Some(better(best.clone(), way)))
                    }));
                }
                cases = next;
            }
        }
        self.search().open.pop();
        let mut outcome = Outcome::default();
        for (path, way) in cases {
            let Some(mut way) = way else {
                outcome.failed.push(State {
                    path,
                    ..before.clone()
                });
                continue;
            };
            way.state.path = path;
            way.state.cost = way.cost.cost;
            outcome.done.push(way.state);
        }
        Ok(before.then(outcome))
    }

    /// `rewrite` for the search. A way with more rewrites inside each other than the limit
    /// does not count.
    fn follow(
        &mut self,
        index: usize,
        root: &Rc<Tree>,
        result: Option<Register>,
        found: &Match,
        state: State,
    ) -> Result<Outcome, String> {
        let Action::Rewrite(replacement) = &self.compiler.rules[index].rule.action else {
            unreachable!("only rewrites are followed");
        };
        if self.rewrites.len() >= MAX_REWRITES {
            self.search().looked.is_limited = true;
            return Ok(Outcome {
                done: vec![],
                failed: vec![state],
            });
        }
        let next = Followed {
            index,
            constants: found.constants.clone(),
            root: root.clone(),
            result,
            free: state.free.clone(),
            is_copying: self.mode.is_copying,
        };
        self.replace(next, replacement, found, state)
    }

    /// What `select_by_branch` still needs after its values: the branch on `condition`, whose
    /// operands are in registers now, and a copy.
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
        let used = state.used.clone();
        let branch = self.branch(&branch, state)?;
        let copied = Rc::new(Tree::Value(self.new_virtual()));
        let to = self.new_virtual();
        let mut outcome = self.then(branch, |this, state| this.select(&copied, Some(to), state))?;
        // The compiler inserts these later.
        for state in &mut outcome.done {
            state.used.clone_from(&used);
        }
        Ok(outcome)
    }
}

/// The first one if both are equal.
fn better(old: Option<Way>, new: Way) -> Way {
    match old {
        Some(old) if old.order() <= new.order() => old,
        _ => new,
    }
}
