//! Splits the values of unknown constants into cases.
use std::{
    cell::RefCell,
    collections::{BTreeSet, HashMap, HashSet},
    hash::{Hash, Hasher},
    rc::Rc,
    sync::Arc,
    time::Duration,
};

use isa_spec::{
    claim::{Answer, Claim, Example, Reason, Unknown},
    instruction_semantics::{Expr, constant, read_register},
    machine::Endianness,
    semantic_matching::BitWord,
};
use model::{
    conditions::{both, negate},
    no_answer,
};
use rand::{RngExt, SeedableRng, rngs::StdRng};

use crate::{
    cases::{KnownCases, Question},
    number::{Constants, Unknowns},
    test::random_word,
};

/// Identifier width of the registers that stand for constants.
const WIDTH: u16 = 16;

/// An expression that a [`Solver`] keeps once. These can be huge, so everything else shares
/// it. Two of the same solver are equal exactly if they are in the same place.
#[derive(Clone, Debug)]
pub struct Kept(Arc<Expr>);

impl PartialEq for Kept {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Kept {}

impl Hash for Kept {
    fn hash<H: Hasher>(&self, state: &mut H) {
        Arc::as_ptr(&self.0).hash(state);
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
    /// Conditions that hold for all of these values: [`Path::conditions`], and those that
    /// follow from them. So the opposite of each one is possible for none of the values, and
    /// [`Solver::split`] does not ask about it again.
    ///
    /// Each was found for a path with some of the conditions of this one, and never with
    /// another one. This stays true because only [`Solver::split`] changes a path: it adds
    /// conditions and removes none, and each part gets only what was found for itself. More
    /// conditions leave fewer values, so what holds for all values still does.
    ///
    /// A brief path asks with only some of its conditions. What follows from some of them
    /// follows from all.
    facts: Rc<HashSet<Kept>>,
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

/// Asks Z3 about cases. Keeps the answers in [`KnownCases`], because another set of rules
/// changes few questions.
pub struct Solver<'a> {
    cases: Arc<KnownCases<'a>>,
    /// Bounds one question. No answer in time is an error, never an answer.
    limit: Duration,
    /// Every expression that a question or a path has. None is ever removed, so an address
    /// always stands for the same one.
    kept: RefCell<HashSet<Arc<Expr>>>,
    /// See [`Solver::constants`].
    constants: RefCell<HashMap<Kept, Rc<BTreeSet<String>>>>,
    /// See [`KnownCases::number_of`].
    numbers: RefCell<HashMap<Kept, u32>>,
    /// See [`Solver::failure`].
    failure: RefCell<Option<Failure>>,
    /// For a test: asks also where [`Path::facts`] has the answer, and compares both. Then it
    /// proves all facts of the path, see [`Solver::audit`].
    checks_facts: bool,
    /// See [`Solver::audit`].
    #[cfg(test)]
    proved: RefCell<HashSet<(Vec<Kept>, Kept)>>,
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
        facts: Rc::default(),
    }
}

impl<'a> Solver<'a> {
    pub fn new(cases: Arc<KnownCases<'a>>) -> Self {
        Self {
            limit: cases.model.question_limit,
            cases,
            kept: RefCell::default(),
            constants: RefCell::default(),
            numbers: RefCell::default(),
            failure: RefCell::default(),
            checks_facts: false,
            #[cfg(test)]
            proved: RefCell::default(),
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

    #[cfg(test)]
    pub fn check_facts(&mut self) {
        self.checks_facts = true;
    }

    fn keep(&self, expr: Expr) -> Kept {
        let mut kept = self.kept.borrow_mut();
        if let Some(old) = kept.get(&expr) {
            return Kept(old.clone());
        }
        let new = Arc::new(expr);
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
        let Condition {
            holds: when_yes,
            fails: when_no,
        } = condition;
        let part = |mut examples: Vec<Rc<Constants>>, is_yes: bool| {
            let (condition, opposite) = match is_yes {
                true => (when_yes, when_no),
                false => (when_no, when_yes),
            };
            if examples.is_empty() {
                // Searches go through the same rules again for each part of a path, so most
                // questions are about something that is decided already.
                let is_impossible = path.facts.contains(opposite);
                if is_impossible && !self.checks_facts {
                    return Ok(None);
                }
                let known = match path.is_brief {
                    true => self.related(&path.conditions, condition),
                    false => path.conditions.clone(),
                };
                let asked = self.question(&known, condition);
                let answer = match self.cases.answer(&asked) {
                    Some(answer) => answer,
                    None => {
                        let answer = self.ask(&known, condition, question);
                        answer.map_err(|failure| self.fail(failure))?
                    }
                };
                let Some(found) = answer else {
                    self.cases.keep(asked, None);
                    return Ok(None);
                };
                if is_impossible {
                    return Err(self.fail(Failure {
                        error: format!("{question}: {found:?} is no value of this path"),
                        is_late: false,
                    }));
                }
                let mut example = found.clone();
                // It has only the constants that matter. Conditions that were left out hold for
                // the other constants together, as they did before.
                let names = known.iter().chain([condition]);
                let names: HashSet<_> = names
                    .flat_map(|one| (*self.constants(one)).clone())
                    .collect();
                for (name, value) in path.example() {
                    let is_other = path.is_brief && !names.contains(name);
                    let value = if is_other { *value } else { 0 };
                    example.entry(name.clone()).or_insert(value);
                }
                if holds(&example) != is_yes {
                    return Err(self.fail(Failure {
                        error: format!("the solver and the rules disagree about {example:?}"),
                        is_late: false,
                    }));
                }
                // Only now, so that no other compiler gets an example that is wrong.
                self.cases.keep(asked, Some(found));
                examples.push(example.into());
            }
            let mut conditions = path.conditions.clone();
            conditions.push(condition.clone());
            let mut facts = path.facts.clone();
            if !facts.contains(condition) {
                Rc::make_mut(&mut facts).insert(condition.clone());
            }
            Ok(Some(Path {
                conditions,
                examples,
                is_brief: path.is_brief,
                facts,
            }))
        };
        let parts = (part(yes, true)?, part(no, false)?);
        #[cfg(test)]
        if self.checks_facts {
            self.audit(&path, question)?;
        }
        match parts {
            // Without the condition, which says nothing new. But now it is a fact.
            (Some(Path { facts, .. }), None) => Ok([Some(Path { facts, ..path }), None]),
            (None, Some(Path { facts, .. })) => Ok([None, Some(Path { facts, ..path })]),
            parts => Ok(parts.into()),
        }
    }

    /// Proves each fact of a path again from the conditions of the path, also if no question is
    /// about it. This uses no answer from [`KnownCases`], and does not count as a question.
    #[cfg(test)]
    fn audit(&self, path: &Path, question: &str) -> Result<(), String> {
        let known: Vec<Expr> = path
            .conditions
            .iter()
            .map(|kept| (*kept.0).clone())
            .collect();
        for fact in path.facts.iter() {
            let key = (path.conditions.clone(), fact.clone());
            if path.conditions.contains(fact) || !self.proved.borrow_mut().insert(key) {
                continue;
            }
            let claim = Claim {
                definitions: &[],
                assumptions: &known,
                conclusion: &fact.0,
                data_endianness: Endianness::Little,
            };
            let answer = claim.check(Duration::from_secs(60));
            if !matches!(answer, Ok(Answer::AlwaysTrue)) {
                return Err(self.fail(Failure {
                    error: format!("{question}: a fact does not follow from its path: {answer:?}"),
                    is_late: false,
                }));
            }
        }
        Ok(())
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

    /// The same one for every compiler that shares the answers.
    fn question(&self, known: &[Kept], condition: &Kept) -> Question {
        let mut numbers = self.numbers.borrow_mut();
        let mut number = |kept: &Kept| {
            let number = || self.cases.number_of(&kept.0);
            *numbers.entry(kept.clone()).or_insert_with(number)
        };
        let condition = number(condition);
        Question::new(known.iter().map(number), condition)
    }

    /// Asks Z3 for values for which these conditions hold.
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
        let known: Vec<Expr> = known.iter().map(|kept| (*kept.0).clone()).collect();
        let condition = &*condition.0;
        let claim = Claim {
            definitions: &[],
            assumptions: &known,
            conclusion: &negate(condition.clone()),
            data_endianness: Endianness::Little,
        };
        self.cases.count_question();
        match claim
            .check(self.limit)
            .map_err(|error| broken(error.to_string()))?
        {
            Answer::AlwaysTrue => Ok(None),
            Answer::Counterexample(example) => Ok(Some(values(&example))),
            Answer::Contradiction => Err(broken("a case without any constants".into())),
            Answer::Unknown(Unknown::Conclusion(reason) | Unknown::Assumptions(reason)) => {
                let all = known.into_iter().fold(condition.clone(), both);
                let isa = &self.cases.model.machine.name;
                Err(Failure {
                    error: no_answer(isa, &reason, question, &all),
                    is_late: matches!(reason, Reason::TimeLimit(_)),
                })
            }
        }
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
    use std::{sync::Mutex, thread};

    use isa_spec::instruction_semantics::{equal, extract, unsigned_less_than};
    use model::TargetModel;

    use super::*;

    /// What `c0` and another constant are, if `c0` has this value and all of these.
    fn ask(solver: &Solver, known: &[u128], value: u128) -> Result<[Option<i64>; 2], String> {
        let unknown = &unknowns(1)[&name(0)];
        let not = |value: &u128| negate(equal(unknown.clone(), constant(*value, 32)));
        let mut path = everything(2);
        // They hold for all of its examples. None of these has the value, so the solver is asked.
        path.conditions = known.iter().map(|value| solver.keep(not(value))).collect();
        let condition = solver.condition(equal(unknown.clone(), constant(value, 32)));
        let holds = |example: &Constants| example[&name(0)] == value as i64;
        let [path, _] = solver.split(path, &condition, holds, "a test")?;
        let path = path.as_ref().map(Path::example);
        Ok([0, 1].map(|index| path.map(|path| path[&name(index)])))
    }

    /// Otherwise, a busy computer would decide what the rules cover.
    #[test]
    fn a_late_answer_is_asked_for_again() {
        let (machine, abi) = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let cases = KnownCases::new(&model);
        let solver = |limit| {
            let mut solver = Solver::new(Arc::clone(&cases));
            solver.limit = limit;
            solver
        };
        let (late, long) = (Duration::ZERO, Duration::from_secs(60));
        let found = Ok([Some(0x1234567), Some(0)]);
        let counts = || (cases.asked(), cases.answered());

        let first = solver(late);
        assert!(ask(&first, &[], 0x1234567).is_err());
        assert!(ask(&first, &[], 0x1234567).is_err());
        assert!(first.failure().is_some_and(|failure| failure.is_late));
        assert_eq!(counts(), (2, 0));
        // For another compiler, and for the same one.
        let second = solver(long);
        assert_eq!(ask(&second, &[], 0x1234567), found);
        assert_eq!(counts(), (3, 1));
        assert_eq!(ask(&first, &[], 0x1234567), found);
        // The answer does not undo that the first one had none.
        assert!(first.failure().is_some_and(|failure| failure.is_late));
        assert_eq!(second.failure(), None);
        assert_eq!(counts(), (3, 1));
    }

    /// Otherwise, a mistake in one list would be in all later ones.
    #[test]
    fn a_wrong_example_is_not_kept() {
        let (machine, abi) = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let cases = KnownCases::new(&model);
        let solver = Solver::new(Arc::clone(&cases));
        let condition = equal(unknowns(1)[&name(0)].clone(), constant(0x1234567, 32));
        let condition = solver.condition(condition);
        // As if the evaluator and Z3 disagree about the example.
        let split = solver.split(everything(1), &condition, |_| false, "a test");
        assert!(split.is_err());
        assert_eq!((cases.asked(), cases.answered()), (1, 0));
        let other = Solver::new(Arc::clone(&cases));
        assert_eq!(ask(&other, &[], 0x1234567), Ok([Some(0x1234567), Some(0)]));
        assert_eq!((cases.asked(), cases.answered()), (2, 1));
    }

    /// Everything that a question has is in its key, and nothing else is.
    #[test]
    fn only_the_same_question_has_the_same_answer() {
        let (machine, abi) = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let cases = KnownCases::new(&model);
        let solver = || Solver::new(Arc::clone(&cases));
        let [one, other] = [0x1234567, 0x1234568];
        let yes = |value: u128| Ok([Some(value as i64), Some(0)]);
        let no = Ok([None, None]);
        // Each solver keeps the expressions at other addresses.
        for asked in [5, 5] {
            assert_eq!(ask(&solver(), &[], one), yes(one));
            assert_eq!(ask(&solver(), &[], other), yes(other));
            assert_eq!(ask(&solver(), &[one], one), no);
            assert_eq!(ask(&solver(), &[one], other), yes(other));
            assert_eq!(ask(&solver(), &[one, other], other), no);
            assert_eq!((cases.asked(), cases.answered()), (asked, 5));
        }
        // The same expressions for another number of constants.
        let solver = solver();
        let unknown = unknowns(1)[&name(0)].clone();
        let condition = solver.condition(equal(unknown, constant(one, 32)));
        for count in [1, 3] {
            let holds = |example: &Constants| example[&name(0)] == one as i64;
            let parts = solver.split(everything(count), &condition, holds, "a test");
            let [Some(path), Some(_)] = parts.unwrap() else {
                panic!("both are possible");
            };
            assert_eq!(path.example().len(), count);
        }
        assert_eq!(cases.asked(), 5);
    }

    #[test]
    fn only_time_makes_a_question_late() {
        let (machine, abi) = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let cases = KnownCases::new(&model);
        let mut solver = Solver::new(Arc::clone(&cases));
        solver.limit = Duration::ZERO;
        let unknown = &unknowns(1)[&name(0)];
        let is = |value| equal(unknown.clone(), constant(value, 32));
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
        let solver = Solver::new(Arc::clone(&cases));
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
        // No other compiler gets one of these answers.
        assert_eq!((cases.asked(), cases.answered()), (3, 0));
    }

    /// Without the first known condition, another answer is right.
    #[test]
    fn every_known_condition_is_in_the_key() {
        let (machine, abi) = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let cases = KnownCases::new(&model);
        let solver = Solver::new(Arc::clone(&cases));
        let [a, b, c, d] = [0x1234567, 0x1234568, 0x1234569, 0x1234570];
        assert_eq!(ask(&solver, &[a, b, c], a), Ok([None, None]));
        assert_eq!(ask(&solver, &[d, b, c], a), Ok([Some(a as i64), Some(0)]));
    }

    /// Whether a condition can hold and whether it can fail have different answers.
    #[test]
    fn the_opposite_is_another_question() {
        let (machine, abi) = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let cases = KnownCases::new(&model);
        let solver = Solver::new(Arc::clone(&cases));
        let value = 0x1234567;
        let unknown = unknowns(1)[&name(0)].clone();
        let condition = solver.condition(equal(unknown, constant(value, 32)));
        let holds = |example: &Constants| example[&name(0)] == value as i64;
        let parts = solver.split(everything(1), &condition, holds, "a test");
        let [Some(mut path), Some(_)] = parts.unwrap() else {
            panic!("both are possible");
        };
        // All of its examples have this value, and nothing is known.
        path.conditions.clear();
        path.facts = Rc::default();
        let parts = solver.split(path, &condition, holds, "a test").unwrap();
        assert!(parts.iter().all(Option::is_some));
        assert_eq!(cases.asked(), 2);
    }

    /// What was decided for a path is not asked again for a part of it, but for every other
    /// path. Each condition here is about values that no example has.
    #[test]
    fn a_path_knows_only_what_holds_for_all_of_its_values() {
        let (machine, abi) = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        for checks_facts in [false, true] {
            let cases = KnownCases::new(&model);
            let mut solver = Solver::new(Arc::clone(&cases));
            solver.checks_facts = checks_facts;
            let unknown = unknowns(1)[&name(0)].clone();
            let split = |path: Path, holds: Expr, rule: &dyn Fn(u32) -> bool| {
                let holds = solver.condition(holds);
                let rule = |example: &Constants| rule(example[&name(0)] as u32);
                solver.split(path, &holds, rule, "a test").unwrap()
            };
            let is = |path: Path, value: u32| {
                let holds = equal(unknown.clone(), constant(value.into(), 32));
                split(path, holds, &|c| c == value)
            };
            let below = |path: Path, most: u32| {
                let holds = unsigned_less_than(unknown.clone(), constant(most.into(), 32));
                split(path, holds, &|c| c < most)
            };
            // How many questions something needs. With the check, all are asked, but the
            // store has the answers to those that are the same.
            let asked = |expected: usize, before: usize| {
                let asked = cases.asked() - before;
                assert!(asked == expected || checks_facts && asked >= expected);
                cases.asked()
            };

            let (one, other) = (0x1234567, 0x7654321);
            let [Some(small), Some(large)] = below(everything(1), 0x2000000) else {
                panic!("both are possible");
            };
            let count = asked(0, 0);
            // No small value is the other one. This is no new condition, but a fact.
            let [None, Some(small)] = is(small, other) else {
                panic!("no small value is {other:#x}");
            };
            assert_eq!(small.conditions.len(), 1);
            let count = asked(1, count);
            // It holds for both parts of the path, whose conditions are others.
            let [Some(is_one), Some(not_one)] = is(small, one) else {
                panic!("both are possible");
            };
            let count = asked(1, count);
            for part in [&is_one, &not_one] {
                assert!(matches!(is(part.clone(), other), [None, Some(_)]));
            }
            let count = asked(0, count);
            // Each part knows its own side, and not the one of the other part.
            assert!(matches!(is(not_one, one), [None, Some(_)]));
            assert!(matches!(is(is_one, one), [Some(_), None]));
            let count = asked(0, count);
            // For large values, nothing of this is known.
            assert!(matches!(is(large.clone(), other), [Some(_), Some(_)]));
            assert!(matches!(is(large, one), [None, Some(_)]));
            let count = asked(2, count);
            assert!(matches!(is(everything(1), other), [Some(_), Some(_)]));
            asked(1, count);
            assert_eq!(solver.failure(), None);
        }
    }

    /// The tests that compare facts with the solver would notice a wrong one, if a question is
    /// about it and if none is.
    #[test]
    fn a_wrong_fact_is_noticed_if_it_is_checked() {
        let (machine, abi) = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        for checks_facts in [false, true] {
            let mut solver = Solver::new(KnownCases::new(&model));
            solver.checks_facts = checks_facts;
            let unknown = unknowns(1)[&name(0)].clone();
            let condition = equal(unknown.clone(), constant(0x1234567, 32));
            let condition = solver.condition(condition);
            let mut path = everything(1);
            // As if it came from another path.
            path.facts = Rc::new(HashSet::from([condition.fails.clone()]));
            let holds = |example: &Constants| example[&name(0)] == 0x1234567;
            let failure = || solver.failure().map(|failure| failure.error);
            let parts = solver.split(path.clone(), &condition, holds, "a test");
            assert_eq!(parts.err(), failure());
            assert_eq!(failure().is_some(), checks_facts);
            assert!(failure().is_none_or(|error| error.ends_with("is no value of this path")));

            solver.failure.take();
            let below = unsigned_less_than(unknown, constant(0x2000000, 32));
            let small = |example: &Constants| (example[&name(0)] as u32) < 0x2000000;
            let parts = solver.split(path, &solver.condition(below), small, "a test");
            assert_eq!(parts.err(), failure());
            assert_eq!(failure().is_some(), checks_facts);
            assert!(failure().is_none_or(|error| error.contains("does not follow from its path")));
        }
    }

    /// Only an answer makes a fact. A question that ran out of time is asked again.
    #[test]
    fn no_answer_is_no_fact() {
        let (machine, abi) = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let cases = KnownCases::new(&model);
        let mut solver = Solver::new(Arc::clone(&cases));
        let unknown = unknowns(1)[&name(0)].clone();
        let below = unsigned_less_than(unknown.clone(), constant(0x2000000, 32));
        let below = solver.condition(below);
        let small = |example: &Constants| (example[&name(0)] as u32) < 0x2000000;
        let parts = solver.split(everything(1), &below, small, "a test");
        let [Some(path), Some(_)] = parts.unwrap() else {
            panic!("both are possible");
        };
        let facts = path.facts.clone();
        let condition = solver.condition(equal(unknown, constant(0x7654321, 32)));
        let holds = |example: &Constants| example[&name(0)] == 0x7654321;
        solver.limit = Duration::ZERO;
        for asked in [1, 2] {
            let late = solver.split(path.clone(), &condition, holds, "a test");
            assert!(late.is_err());
            assert!(solver.failure().is_some_and(|failure| failure.is_late));
            assert_eq!(cases.asked(), asked);
            assert_eq!(path.facts, facts);
        }
        solver.limit = Duration::from_secs(60);
        let parts = solver.split(path, &condition, holds, "a test").unwrap();
        assert!(matches!(parts, [None, Some(_)]));
        assert_eq!(cases.asked(), 3);
    }

    /// Everything follows from a path without any values. This must be an error, and no fact.
    #[test]
    fn an_empty_path_has_no_facts() {
        let (machine, abi) = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let cases = KnownCases::new(&model);
        let solver = Solver::new(Arc::clone(&cases));
        let unknown = unknowns(1)[&name(0)].clone();
        let is = |value: u32| equal(unknown.clone(), constant(value.into(), 32));
        // No constant meets this, but the rules say that some do.
        let never = solver.condition(both(is(1), is(2)));
        let parts = solver.split(everything(1), &never, |c| c[&name(0)] == 1, "a test");
        let [Some(empty), Some(_)] = parts.unwrap() else {
            panic!("the examples decide");
        };
        let facts = empty.facts.clone();
        let condition = solver.condition(is(0x1234567));
        let holds = |example: &Constants| example[&name(0)] == 0x1234567;
        let error = solver.split(empty.clone(), &condition, holds, "a test");
        assert_eq!(error.unwrap_err(), "a case without any constants");
        assert!(solver.failure().is_some_and(|failure| !failure.is_late));
        assert_eq!(empty.facts, facts);
        // Nothing of this is in the store or known for another path.
        assert_eq!(cases.answered(), 0);
        let parts = solver.split(everything(1), &condition, holds, "a test");
        assert!(matches!(parts.unwrap(), [Some(_), Some(_)]));
    }

    /// A fact is about one whole expression: not about another constant, and not about a part
    /// of the same one.
    #[test]
    fn a_fact_is_about_the_same_expression() {
        let (machine, abi) = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        for is_brief in [false, true] {
            let cases = KnownCases::new(&model);
            let solver = Solver::new(Arc::clone(&cases));
            let [first, second] = [0, 1].map(|index| unknowns(2)[&name(index)].clone());
            let other = 0x7654321;
            let split = |path: Path, holds: Expr, rule: &dyn Fn([u32; 2]) -> bool| {
                let holds = solver.condition(holds);
                let rule = |c: &Constants| rule([0, 1].map(|index| c[&name(index)] as u32));
                solver.split(path, &holds, rule, "a test").unwrap()
            };
            let path = match is_brief {
                true => everything(2).brief(),
                false => everything(2),
            };
            let below = unsigned_less_than(first.clone(), constant(0x2000000, 32));
            let [Some(path), _] = split(path, below, &|[c, _]| c < 0x2000000) else {
                panic!("some are small");
            };
            let is = |constant_: &Expr| equal(constant_.clone(), constant(other.into(), 32));
            let [None, Some(path)] = split(path, is(&first), &|[c, _]| c == other) else {
                panic!("no small value is {other:#x}");
            };
            // The second constant can have this value, and the lowest bits of the first one can
            // be the same.
            let second_is = split(path.clone(), is(&second), &|[_, d]| d == other);
            let [Some(second_is), Some(_)] = second_is else {
                panic!("nothing is known about the second constant");
            };
            let low = |expr: Expr| extract(expr, 15, 0);
            let low_is = equal(low(first.clone()), constant((other & 0xffff).into(), 16));
            let low_is = split(path, low_is, &|[c, _]| c & 0xffff == other & 0xffff);
            assert!(matches!(low_is, [Some(_), Some(_)]));
            // What is known about the first one still holds after a condition on the second.
            let count = cases.asked();
            let parts = split(second_is, is(&first), &|[c, _]| c == other);
            assert!(matches!(parts, [None, Some(_)]));
            assert_eq!(cases.asked(), count);
        }
    }

    /// Otherwise, one expression would get the answers about another one.
    #[test]
    fn threads_get_different_numbers() {
        let (machine, abi) = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let cases = KnownCases::new(&model);
        let all = Mutex::new(HashSet::new());
        thread::scope(|scope| {
            for thread in 0..4u128 {
                let (cases, all) = (&cases, &all);
                scope.spawn(move || {
                    let number = |i| cases.number_of(&Arc::new(constant(thread << 16 | i, 32)));
                    let own: Vec<_> = (0..5000).map(number).collect();
                    all.lock().unwrap().extend(own);
                });
            }
        });
        assert_eq!(all.into_inner().unwrap().len(), 20_000);
    }
}
