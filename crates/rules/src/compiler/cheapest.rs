//! The cheapest way to write a whole expression, for all constants at once.
//!
//! The [`Selector`] takes the first rule that applies. Here, it tries every rule that
//! applies, with the cheapest way for each value that the rule needs, and takes the
//! cheapest of these ways. Only the choice differs: rules match, are inserted and are
//! replaced by the same functions. docs/decisions.md, "Choosing by the cost of whole
//! expressions", has the order and what counts.
use std::rc::Rc;

use isa_spec::isa_specification::ArchitecturalRegister;

use super::{
    Action, Compiler, Constants, Cost, Followed, Free, MAX_REWRITES, Match, Operation, Outcome,
    Register, Selector, State, Tree, equal, is_same_register, is_same_tree,
};
use crate::{cost::WayCost, paths::Path};

/// What a [`Selector`] needs only to compare whole expressions.
#[derive(Default)]
pub(super) struct Search {
    /// The operations for which the rules are being compared, the outermost one first.
    open: Vec<Open>,
    /// Values that something else uses too. Each is this very node, not an equal one.
    shared: Vec<Rc<Tree>>,
}

/// An operation, and everything that decides which ways there are.
#[derive(Clone)]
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
        selector.search = Some(Search {
            shared: shared.cloned().collect(),
            ..Search::default()
        });
        let state = State {
            path,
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
        // Costs are never negative, so a way that comes back to an operation that is still
        // open is never cheaper than the rest of that way alone.
        let next = self.open(root, result, &state);
        let mut back = vec![];
        let mut left = Some(state);
        for same in self
            .search()
            .open
            .iter()
            .filter_map(|o| o.same_if(&next))
            .collect::<Vec<_>>()
        {
            let Some(state) = left.take() else { break };
            let [yes, no] = self.split_all(state.path.clone(), &same)?;
            back.extend(yes.map(|path| State {
                path,
                ..state.clone()
            }));
            left = no.map(|path| State { path, ..state });
        }
        let Some(state) = left else {
            return Ok(Outcome {
                done: vec![],
                failed: back,
            });
        };
        let path = state.path.clone();
        let mut outcome = self.apply_rules(root, result, state)?;
        if !self.mode.is_copying && !outcome.failed.is_empty() {
            self.fall_back(root, result, &mut outcome)?;
        }
        // The cases need not stay apart if nothing differs.
        if self.mode.makes_registers
            && !self.mode.counts_values
            && outcome.failed.is_empty()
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
        for (index, prepared) in compiler.rules.iter().enumerate() {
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
                    let [yes, no] = compiler.split_by_rule(path, index, &found)?;
                    next.extend(no.map(|path| (path, best.clone())));
                    let Some(path) = yes else {
                        continue;
                    };
                    let start = State {
                        path,
                        cost: Cost::default(),
                        ..before.clone()
                    };
                    let outcome = match &prepared.rule.action {
                        Action::Rewrite(_) => self.follow(index, root, result, &found, start)?,
                        Action::Select(_) => self.emit(index, &found, slots.clone(), start)?,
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
            match way {
                Some(way) => outcome.done.push(State {
                    path,
                    cost: before.cost + way.cost.cost,
                    ..way.state
                }),
                None => outcome.failed.push(State {
                    path,
                    ..before.clone()
                }),
            }
        }
        Ok(outcome)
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
        Some(old) if (old.cost, old.position) <= (new.cost, new.position) => old,
        _ => new,
    }
}
