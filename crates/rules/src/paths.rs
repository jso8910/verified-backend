//! Splits the values of unknown constants into cases.
use std::{
    cell::RefCell,
    collections::{BTreeSet, HashMap, HashSet},
    hash::{Hash, Hasher},
    rc::Rc,
    time::Duration,
};

use isa_spec::{
    claim::{Answer, Claim, Example, Reason, Unknown},
    instruction_semantics::{Expr, constant, read_register},
    machine::Endianness,
    semantic_matching::BitWord,
};
use model::{
    TargetModel,
    conditions::{both, negate},
    no_answer,
};
use rand::{RngExt, SeedableRng, rngs::StdRng};

use crate::{
    number::{Constants, Unknowns},
    test::random_word,
};

/// Identifier width of the registers that stand for constants.
const WIDTH: u16 = 16;

/// An expression that a [`Solver`] keeps once. These can be huge, so everything else shares
/// it. Two of the same solver are equal exactly if they are in the same place.
#[derive(Clone, Debug)]
pub struct Kept(Rc<Expr>);

impl PartialEq for Kept {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Kept {}

impl Hash for Kept {
    fn hash<H: Hasher>(&self, state: &mut H) {
        Rc::as_ptr(&self.0).hash(state);
    }
}

/// A condition on constants from [`Solver::condition`], and its opposite.
#[derive(Clone, Debug)]
pub struct Condition {
    holds: Kept,
    fails: Kept,
}

/// The values of the constants for which the compiler takes the same way. Only the solver
/// that made its conditions can split it.
#[derive(Clone, Debug)]
pub struct Path {
    conditions: Vec<Kept>,
    /// Some of these values. There is always at least one, so a path is never
    /// empty.
    examples: Vec<Rc<Constants>>,
    is_brief: bool,
}

impl Path {
    /// The same, but questions leave out every condition that has nothing to do with what is
    /// asked, because its constants are others. So the same question comes back in more
    /// cases. The answers are the same, but the examples can be others.
    pub fn brief(self) -> Self {
        Self {
            is_brief: true,
            ..self
        }
    }

    /// They decide which values it has.
    pub fn conditions(&self) -> &[Kept] {
        &self.conditions
    }

    pub fn example(&self) -> &Constants {
        &self.examples[0]
    }

    /// Some of these values, at least one.
    pub fn examples(&self) -> impl Iterator<Item = &Constants> {
        self.examples.iter().map(|example| &**example)
    }
}

/// What is known, and what is asked.
type Question = (Vec<Kept>, Kept);

/// Asks Z3 about cases. Keeps the answers, because removing one rule from a set
/// changes few questions.
pub struct Solver {
    /// For errors.
    isa: String,
    /// Bounds one question. No answer in time is an error, never an answer.
    limit: Duration,
    /// Every expression that a question or a path has. None is ever removed, so an address
    /// always stands for the same one.
    kept: RefCell<HashSet<Rc<Expr>>>,
    /// See [`Solver::constants`].
    constants: RefCell<HashMap<Kept, Rc<BTreeSet<String>>>>,
    /// A case without any example has the example `None`.
    answers: RefCell<HashMap<Question, Option<Constants>>>,
    /// See [`Solver::failure`].
    failure: RefCell<Option<Failure>>,
}

/// Why a question has no answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub error: String,
    /// The time ran out, so the same question can have an answer later. Otherwise, the
    /// solver or this tool has a problem.
    pub is_late: bool,
}

impl Failure {
    /// If the specification of an instruction does not say what a rule needs to know. No
    /// solver is asked for this, so it is never late.
    pub fn about_target(error: String) -> Self {
        Self {
            error,
            is_late: false,
        }
    }
}

/// The name of the constant with this number.
pub fn name(constant: usize) -> String {
    format!("c{constant}")
}

/// Expressions for this many constants.
pub fn unknowns(count: usize) -> Unknowns {
    let read = |index| read_register(constant(index as u128, WIDTH), 32);
    (0..count).map(|index| (name(index), read(index))).collect()
}

/// All values of this many constants.
pub fn everything(count: usize) -> Path {
    let edges = (0..32).flat_map(|bit| {
        let power = 1u32 << bit;
        [power, power - 1, power.wrapping_neg(), !power, power | 1]
    });
    let edges: Vec<_> = edges.collect();
    let mut rng = StdRng::seed_from_u64(1);
    let mut value = |index| match rng.random_range(0..2) {
        // One constant has each edge.
        _ if count == 1 && index < edges.len() => edges[index],
        0 => edges[rng.random_range(0..edges.len())],
        _ => random_word(&mut rng),
    };
    let examples = (0..if count == 0 { 1 } else { 250 }).map(|index| {
        let values = (0..count).map(|constant| (name(constant), i64::from(value(index) as i32)));
        Rc::new(values.collect())
    });
    Path {
        conditions: vec![],
        examples: examples.collect(),
        is_brief: false,
    }
}

impl Solver {
    pub fn new(model: &TargetModel) -> Self {
        Self {
            isa: model.machine.name.clone(),
            limit: model.question_limit,
            kept: RefCell::default(),
            constants: RefCell::default(),
            answers: RefCell::default(),
            failure: RefCell::default(),
        }
    }

    /// The first error of a question, but a problem of the tool before one that was only
    /// late. Whoever turns errors into something else, such as the state of an entry,
    /// needs this to tell "no" from "no answer".
    pub fn failure(&self) -> Option<Failure> {
        self.failure.borrow().clone()
    }

    /// Remembers that a question has no answer, and returns the error.
    pub fn fail(&self, next: Failure) -> String {
        let mut failure = self.failure.borrow_mut();
        let error = next.error.clone();
        if failure
            .as_ref()
            .is_none_or(|old| old.is_late && !next.is_late)
        {
            *failure = Some(next);
        }
        error
    }

    #[cfg(test)]
    pub fn set_limit(&mut self, limit: Duration) {
        self.limit = limit;
    }

    fn keep(&self, expr: Expr) -> Kept {
        let mut kept = self.kept.borrow_mut();
        if let Some(old) = kept.get(&expr) {
            return Kept(old.clone());
        }
        let new = Rc::new(expr);
        kept.insert(new.clone());
        Kept(new)
    }

    /// For [`Solver::split`]. `holds` is an expression over [`unknowns`].
    pub fn condition(&self, holds: Expr) -> Condition {
        Condition {
            fails: self.keep(negate(holds.clone())),
            holds: self.keep(holds),
        }
    }

    /// The part of a path where a condition holds, and the rest. `holds` says the same as
    /// `condition` for known values.
    /// `question` is for errors.
    pub fn split(
        &self,
        path: Path,
        condition: &Condition,
        holds: impl Fn(&Constants) -> bool,
        question: &str,
    ) -> Result<[Option<Path>; 2], String> {
        match *condition.holds.0 {
            Expr::Const { value: 1, .. } => return Ok([Some(path), None]),
            Expr::Const { .. } => return Ok([None, Some(path)]),
            _ => {}
        }
        let examples = path.examples.iter().cloned();
        let (yes, no): (Vec<_>, Vec<_>) = examples.partition(|example| holds(example));
        let part = |mut examples: Vec<Rc<Constants>>, condition: &Kept, is_yes: bool| {
            if examples.is_empty() {
                let known = match path.is_brief {
                    true => self.related(&path.conditions, condition),
                    false => path.conditions.clone(),
                };
                let Some(mut example) = self.example(&known, condition, question)? else {
                    return Ok(None);
                };
                // It has only the constants that matter. Conditions that were left out hold for
                // the other constants together, as they did before.
                let asked = known.iter().chain([condition]);
                let asked: HashSet<_> = asked
                    .flat_map(|one| (*self.constants(one)).clone())
                    .collect();
                for (name, value) in path.example() {
                    let is_other = path.is_brief && !asked.contains(name);
                    let value = if is_other { *value } else { 0 };
                    example.entry(name.clone()).or_insert(value);
                }
                if holds(&example) != is_yes {
                    return Err(self.fail(Failure {
                        error: format!("the solver and the rules disagree about {example:?}"),
                        is_late: false,
                    }));
                }
                examples.push(example.into());
            }
            let mut conditions = path.conditions.clone();
            conditions.push(condition.clone());
            Ok(Some(Path {
                conditions,
                examples,
                is_brief: path.is_brief,
            }))
        };
        match (
            part(yes, &condition.holds, true)?,
            part(no, &condition.fails, false)?,
        ) {
            // Without the condition, which says nothing new.
            (Some(_), None) => Ok([Some(path), None]),
            (None, Some(_)) => Ok([None, Some(path)]),
            parts => Ok(parts.into()),
        }
    }

    /// The names of the constants in an expression.
    fn constants(&self, expr: &Kept) -> Rc<BTreeSet<String>> {
        if let Some(known) = self.constants.borrow().get(expr) {
            return known.clone();
        }
        let mut found = BTreeSet::new();
        add_constants(&expr.0, &mut found);
        let mut constants = self.constants.borrow_mut();
        constants
            .entry(expr.clone())
            .or_insert(found.into())
            .clone()
    }

    /// Those of the conditions that share a constant with this one, also through others. The
    /// rest cannot change whether this one can hold, because some values meet all of them.
    fn related(&self, conditions: &[Kept], condition: &Kept) -> Vec<Kept> {
        let mut constants = (*self.constants(condition)).clone();
        let mut is_related = vec![false; conditions.len()];
        loop {
            let next = conditions.iter().enumerate().find(|(index, other)| {
                !is_related[*index] && !self.constants(other).is_disjoint(&constants)
            });
            let Some((index, other)) = next else { break };
            is_related[index] = true;
            constants.extend(self.constants(other).iter().cloned());
        }
        let related = conditions.iter().zip(is_related);
        let related = related.filter(|(_, is_related)| *is_related);
        related.map(|(condition, _)| condition.clone()).collect()
    }

    /// Values for which these conditions hold.
    fn example(
        &self,
        known: &[Kept],
        condition: &Kept,
        question: &str,
    ) -> Result<Option<Constants>, String> {
        let answer = self.ask(known, condition, question);
        answer.map_err(|failure| self.fail(failure))
    }

    fn ask(
        &self,
        known: &[Kept],
        condition: &Kept,
        question: &str,
    ) -> Result<Option<Constants>, Failure> {
        let broken = |error| Failure {
            error,
            is_late: false,
        };
        let key = (known.to_vec(), condition.clone());
        if let Some(answer) = self.answers.borrow().get(&key) {
            return Ok(answer.clone());
        }
        let known: Vec<Expr> = known.iter().map(|kept| (*kept.0).clone()).collect();
        let condition = &*condition.0;
        let claim = Claim {
            definitions: &[],
            assumptions: &known,
            conclusion: &negate(condition.clone()),
            data_endianness: Endianness::Little,
        };
        let answer = match claim
            .check(self.limit)
            .map_err(|error| broken(error.to_string()))?
        {
            Answer::AlwaysTrue => None,
            Answer::Counterexample(example) => Some(values(&example)),
            Answer::Contradiction => return Err(broken("a case without any constants".into())),
            Answer::Unknown(Unknown::Conclusion(reason) | Unknown::Assumptions(reason)) => {
                let all = known.into_iter().fold(condition.clone(), both);
                return Err(Failure {
                    error: no_answer(&self.isa, &reason, question, &all),
                    is_late: matches!(reason, Reason::TimeLimit(_)),
                });
            }
        };
        self.answers.borrow_mut().insert(key, answer.clone());
        Ok(answer)
    }
}

/// Only the values of [`unknowns`] are registers.
fn add_constants(expr: &Expr, found: &mut BTreeSet<String>) {
    if let Expr::ReadRegister { register, .. } = expr {
        let Expr::Const { value, .. } = **register else {
            unreachable!("each constant has a register of its own");
        };
        found.insert(name(value as usize));
    }
    expr.visit_children(|part| add_constants(part, found));
}

fn values(example: &Example) -> Constants {
    let known = example.registers.iter();
    let known = known.map(|(BitWord { value: index, .. }, word)| {
        (name(*index as usize), i64::from(word.value as i32))
    });
    known.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Otherwise, a busy computer would decide what the rules cover.
    #[test]
    fn a_late_answer_is_asked_for_again() {
        let (machine, abi) = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let mut solver = Solver::new(&model);
        let unknown = &unknowns(1)[&name(0)];
        let is =
            |value| isa_spec::instruction_semantics::equal(unknown.clone(), constant(value, 32));
        let ask = |solver: &Solver, value: u128| {
            let condition = solver.condition(is(value));
            let holds = |example: &Constants| example[&name(0)] == value as i64;
            let parts = solver.split(everything(1), &condition, holds, "a test")?;
            Ok::<_, String>(parts.map(|part| part.map(|path| path.example()[&name(0)])))
        };
        solver.limit = Duration::ZERO;
        assert!(ask(&solver, 0x1234567).is_err());
        assert!(solver.answers.borrow().is_empty());
        solver.limit = Duration::from_secs(60);
        assert_eq!(ask(&solver, 0x1234567).unwrap()[0], Some(0x1234567));
        assert_eq!(solver.answers.borrow().len(), 1);
        // The same question has its answer already, and another one does not.
        solver.limit = Duration::ZERO;
        assert_eq!(ask(&solver, 0x1234567).unwrap()[0], Some(0x1234567));
        assert!(ask(&solver, 0x1234568).is_err());
    }

    #[test]
    fn only_time_makes_a_question_late() {
        let (machine, abi) = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let mut solver = Solver::new(&model);
        solver.limit = Duration::ZERO;
        let unknown = &unknowns(1)[&name(0)];
        let is =
            |value| isa_spec::instruction_semantics::equal(unknown.clone(), constant(value, 32));
        // Nobody has an example for this value, so the solver has to find one.
        let split = |solver: &Solver, path: Path, value: u128| {
            let holds = |example: &Constants| example[&name(0)] == value as i64;
            solver
                .split(path, &solver.condition(is(value)), holds, "a test")
                .map(|_| ())
        };
        let error = split(&solver, everything(1), 0x1234567).unwrap_err();
        let failure = solver.failure().unwrap();
        assert_eq!((failure.is_late, &failure.error), (true, &error));

        // No path should ever be like this, so it is a mistake of the tool.
        solver.limit = Duration::from_secs(60);
        let mut path = everything(1);
        path.conditions = [1, 2].map(|value| solver.keep(is(value))).to_vec();
        let error = split(&solver, path, 0x1234567).unwrap_err();
        let failure = solver.failure().unwrap();
        assert_eq!((failure.is_late, &failure.error), (false, &error));

        // And so it is if the solver and the rules answer differently.
        let solver = Solver::new(&model);
        let never = |_: &Constants| false;
        let error = solver.split(
            everything(1),
            &solver.condition(is(0x1234567)),
            never,
            "a test",
        );
        let failure = solver.failure().unwrap();
        assert_eq!(
            (failure.is_late, failure.error),
            (false, error.err().unwrap())
        );
    }
}
