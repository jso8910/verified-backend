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
    evaluator::evaluate,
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
#[derive(Clone)]
pub struct Condition {
    holds: Kept,
    fails: Kept,
    calculation: Rc<Calculation>,
}

/// How Rust calculates a condition for known values. The solver has an expression for the same
/// one, and both must always agree, see [`Solver::compare`].
struct Calculation {
    holds: Box<dyn Fn(&TargetModel, &Constants) -> bool>,
    /// How many constants it can read.
    constants: usize,
    /// What it decides, for errors.
    question: String,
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
    /// For each expression, the conditions that it stands for, and whether it says that they
    /// hold. Different rules can have the same one.
    calculations: RefCell<HashMap<Kept, Vec<(Rc<Calculation>, bool)>>>,
    /// For each example, how many of the [`Solver::calculations`] of an expression
    /// [`Solver::compare`] has seen. By its values, because an address can be used again.
    compared: RefCell<HashMap<Rc<Constants>, HashMap<Kept, usize>>>,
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
            calculations: RefCell::default(),
            compared: RefCell::default(),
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

    /// For [`Solver::split`]. `expr` is over [`unknowns`] of this many constants, and `holds`
    /// says the same for known values. `question` is for errors. Each call keeps `holds`, so
    /// who needs a condition often makes it once.
    pub fn condition(
        &self,
        expr: Expr,
        constants: usize,
        question: &str,
        holds: impl Fn(&TargetModel, &Constants) -> bool + 'static,
    ) -> Condition {
        let calculation = Rc::new(Calculation {
            holds: Box::new(holds),
            constants,
            question: question.into(),
        });
        let [holds, fails] = [expr.clone(), negate(expr)].map(|expr| self.keep(expr));
        let mut all = self.calculations.borrow_mut();
        for (kept, is_yes) in [(&holds, true), (&fails, false)] {
            let same = all.entry(kept.clone()).or_default();
            same.push((Rc::clone(&calculation), is_yes));
        }
        drop(all);
        Condition {
            holds,
            fails,
            calculation,
        }
    }

    /// The part of a path where a condition holds, and the rest. `question` is for errors.
    pub fn split(
        &self,
        path: Path,
        condition: &Condition,
        question: &str,
    ) -> Result<[Option<Path>; 2], String> {
        let model = self.cases.model;
        let holds = |example: &Constants| (condition.calculation.holds)(model, example);
        if let Expr::Const { value, .. } = *condition.holds.0 {
            let is_yes = value == 1;
            // It is the same for all constants, so this is a fact of every path. It is kept only
            // for `compare`, which needs it again if a later split leaves another example.
            let mut path = path;
            let fact = match is_yes {
                true => &condition.holds,
                false => &condition.fails,
            };
            if !path.facts.contains(fact) {
                Rc::make_mut(&mut path.facts).insert(fact.clone());
            }
            self.compare(&path)?;
            return Ok(match is_yes {
                true => [Some(path), None],
                false => [None, Some(path)],
            });
        }
        let examples = path.examples.iter().cloned();
        let (yes, no): (Vec<_>, Vec<_>) = examples.partition(|example| holds(example));
        let Condition {
            holds: when_yes,
            fails: when_no,
            ..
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
                // Only now, so that no other compiler gets an example about which Rust and the
                // solver disagree here. The other facts are compared below. That does not
                // depend on what is kept: each compiler does it again for its own conditions.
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
        let parts = match parts {
            // Without the condition, which says nothing new. But now it is a fact.
            (Some(Path { facts, .. }), None) => [Some(Path { facts, ..path }), None],
            (None, Some(Path { facts, .. })) => [None, Some(Path { facts, ..path })],
            parts => parts.into(),
        };
        for part in parts.iter().flatten() {
            self.compare(part)?;
        }
        Ok(parts)
    }

    /// Calculates every fact of a path for its example, with Rust and with the expression that
    /// the solver gets. If they differ, a path could have values for Rust and none for the
    /// solver, and then everything would follow from it.
    ///
    /// All facts, and not only the newest one: the example can be another one than before, and
    /// for one that the solver found, Rust has only calculated the newest condition. Each fact
    /// is calculated once for the same values.
    fn compare(&self, path: &Path) -> Result<(), String> {
        let example = &path.examples[0];
        let calculations = self.calculations.borrow();
        let mut compared = self.compared.borrow_mut();
        let compared = compared.entry(Rc::clone(example)).or_default();
        let mut state = None;
        let mut failures = vec![];
        for fact in path.facts.iter() {
            let all = &calculations[fact];
            let done = compared.get(fact).copied().unwrap_or(0);
            if done == all.len() {
                continue;
            }
            let state = state.get_or_insert_with(|| state_of(example));
            let value = evaluate(&fact.0, state).map(|value| value.value == 1);
            let value = value.map_err(|error| error.to_string());
            let before = failures.len();
            // The example has no values for others.
            let own = all[done..].iter();
            let own = own.filter(|(one, _)| one.constants == example.len());
            for (calculation, is_yes) in own {
                // The fact is the condition or its opposite.
                let value = value.clone().map(|value| value == *is_yes);
                failures.extend(self.difference(calculation, example, value));
            }
            if failures.len() == before && value != Ok(true) {
                failures.push(Failure {
                    error: format!("{example:?} does not meet a condition of its case"),
                    is_late: false,
                });
            }
            if failures.len() == before {
                compared.insert(fact.clone(), all.len());
            }
        }
        // The facts have no order, and the error should always be the same.
        let first = failures.into_iter().min_by(|a, b| a.error.cmp(&b.error));
        first.map_or(Ok(()), |failure| Err(self.fail(failure)))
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

    /// If Rust says something else than the expression for the solver, whose value is given.
    fn difference(
        &self,
        calculation: &Calculation,
        example: &Constants,
        value: Result<bool, String>,
    ) -> Option<Failure> {
        let holds = (calculation.holds)(self.cases.model, example);
        if value == Ok(holds) {
            return None;
        }
        let value = match value {
            Ok(value) => value.to_string(),
            Err(error) => format!("no value, {error}"),
        };
        let question = &calculation.question;
        Some(Failure {
            error: format!(
                "{question}: for {example:?}, the rules say {holds}, and the expression for the \
                 solver says {value}"
            ),
            is_late: false,
        })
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

/// The opposite of [`values`].
fn state_of(constants: &Constants) -> Example {
    let registers = (0..constants.len()).map(|index| {
        let value = constants[&name(index)] as u32;
        let register = BitWord::new(index as u128, WIDTH);
        (register, BitWord::new(value.into(), 32))
    });
    Example {
        registers: registers.collect(),
        ..Example::default()
    }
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

    use super::*;
    use isa_spec::instruction_semantics::{equal, extract, unsigned_less_than};

    /// That `c0` of so many constants has this value.
    fn is(solver: &Solver, constants: usize, value: u32) -> Condition {
        let expr = equal(unknowns(1)[&name(0)].clone(), constant(value.into(), 32));
        solver.condition(expr, constants, "a test", move |_, example| {
            example[&name(0)] as u32 == value
        })
    }

    /// That `c0` of so many constants is less, without a sign.
    fn is_below(solver: &Solver, constants: usize, most: u32) -> Condition {
        let most_ = constant(most.into(), 32);
        let expr = unsigned_less_than(unknowns(1)[&name(0)].clone(), most_);
        solver.condition(expr, constants, "a test", move |_, example| {
            (example[&name(0)] as u32) < most
        })
    }

    /// What `c0` and another constant are, if `c0` has this value and all of these.
    fn ask(solver: &Solver, known: &[u128], value: u128) -> Result<[Option<i64>; 2], String> {
        let unknown = &unknowns(1)[&name(0)];
        let not = |value: &u128| negate(equal(unknown.clone(), constant(*value, 32)));
        let mut path = everything(2);
        // They hold for all of its examples. None of these has the value, so the solver is asked.
        path.conditions = known.iter().map(|value| solver.keep(not(value))).collect();
        let condition = is(solver, 2, value as u32);
        let [path, _] = solver.split(path, &condition, "a test")?;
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
        // As if the rules and Z3 disagree about the example.
        let condition = solver.condition(condition, 1, "a test", |_, _| false);
        let split = solver.split(everything(1), &condition, "a test");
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
        for count in [1, 3] {
            let condition = is(&solver, count, one as u32);
            let parts = solver.split(everything(count), &condition, "a test");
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
        // Nobody has an example for this value, so the solver has to find one.
        let split = |solver: &Solver, path: Path, value: u32| {
            let parts = solver.split(path, &is(solver, 1, value), "a test");
            parts.map(|_| ())
        };
        let error = split(&solver, everything(1), 0x1234567).unwrap_err();
        let failure = solver.failure().unwrap();
        assert_eq!((failure.is_late, &failure.error), (true, &error));

        // No path should ever be like this, so it is a mistake of the tool.
        solver.limit = Duration::from_secs(60);
        let mut path = everything(1);
        path.conditions = [1, 2].map(|value| is(&solver, 1, value).holds).to_vec();
        let error = split(&solver, path, 0x1234567).unwrap_err();
        let failure = solver.failure().unwrap();
        assert_eq!((failure.is_late, &failure.error), (false, &error));

        // And so it is if the solver and the rules answer differently.
        let solver = Solver::new(Arc::clone(&cases));
        let never = (*is(&solver, 1, 0x1234567).holds.0).clone();
        let never = solver.condition(never, 1, "a test", |_, _| false);
        let error = solver.split(everything(1), &never, "a test");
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
        let condition = is(&solver, 1, 0x1234567);
        let parts = solver.split(everything(1), &condition, "a test");
        let [Some(mut path), Some(_)] = parts.unwrap() else {
            panic!("both are possible");
        };
        // All of its examples have this value, and nothing is known.
        path.conditions.clear();
        path.facts = Rc::default();
        let parts = solver.split(path, &condition, "a test").unwrap();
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
            let split =
                |path: Path, holds: Condition| solver.split(path, &holds, "a test").unwrap();
            let is = |path: Path, value: u32| split(path, is(&solver, 1, value));
            let below = |path: Path, most: u32| split(path, is_below(&solver, 1, most));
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
            let condition = is(&solver, 1, 0x1234567);
            let mut path = everything(1);
            // As if it came from another path.
            path.facts = Rc::new(HashSet::from([condition.fails.clone()]));
            let failure = || solver.failure().map(|failure| failure.error);
            let parts = solver.split(path.clone(), &condition, "a test");
            assert_eq!(parts.err(), failure());
            assert_eq!(failure().is_some(), checks_facts);
            assert!(failure().is_none_or(|error| error.ends_with("is no value of this path")));

            solver.failure.take();
            let parts = solver.split(path, &is_below(&solver, 1, 0x2000000), "a test");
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
        let below = is_below(&solver, 1, 0x2000000);
        let parts = solver.split(everything(1), &below, "a test");
        let [Some(path), Some(_)] = parts.unwrap() else {
            panic!("both are possible");
        };
        let facts = path.facts.clone();
        let condition = is(&solver, 1, 0x7654321);
        solver.limit = Duration::ZERO;
        for asked in [1, 2] {
            let late = solver.split(path.clone(), &condition, "a test");
            assert!(late.is_err());
            assert!(solver.failure().is_some_and(|failure| failure.is_late));
            assert_eq!(cases.asked(), asked);
            assert_eq!(path.facts, facts);
        }
        solver.limit = Duration::from_secs(60);
        let parts = solver.split(path, &condition, "a test").unwrap();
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
        // No constant meets both. `split` makes no path like this.
        let mut empty = everything(1);
        empty.conditions = [1, 2].map(|value| is(&solver, 1, value).holds).to_vec();
        let facts = empty.facts.clone();
        let condition = is(&solver, 1, 0x1234567);
        let error = solver.split(empty.clone(), &condition, "a test");
        assert_eq!(error.unwrap_err(), "a case without any constants");
        assert!(solver.failure().is_some_and(|failure| !failure.is_late));
        assert_eq!(empty.facts, facts);
        // Nothing of this is in the store or known for another path.
        assert_eq!(cases.answered(), 0);
        let parts = solver.split(everything(1), &condition, "a test");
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
            const OTHER: u32 = 0x7654321;
            let split = |path: Path, holds: Expr, rule: fn([u32; 2]) -> bool| {
                let holds = solver.condition(holds, 2, "a test", move |_, c| {
                    rule([0, 1].map(|index| c[&name(index)] as u32))
                });
                solver.split(path, &holds, "a test").unwrap()
            };
            let path = match is_brief {
                true => everything(2).brief(),
                false => everything(2),
            };
            let below = unsigned_less_than(first.clone(), constant(0x2000000, 32));
            let [Some(path), _] = split(path, below, |[c, _]| c < 0x2000000) else {
                panic!("some are small");
            };
            let is = |constant_: &Expr| equal(constant_.clone(), constant(OTHER.into(), 32));
            let [None, Some(path)] = split(path, is(&first), |[c, _]| c == OTHER) else {
                panic!("no small value is {OTHER:#x}");
            };
            // The second constant can have this value, and the lowest bits of the first one can
            // be the same.
            let second_is = split(path.clone(), is(&second), |[_, d]| d == OTHER);
            let [Some(second_is), Some(_)] = second_is else {
                panic!("nothing is known about the second constant");
            };
            let low = |expr: Expr| extract(expr, 15, 0);
            let low_is = equal(low(first.clone()), constant((OTHER & 0xffff).into(), 16));
            let low_is = split(path, low_is, |[c, _]| c & 0xffff == OTHER & 0xffff);
            assert!(matches!(low_is, [Some(_), Some(_)]));
            // What is known about the first one still holds after a condition on the second.
            let count = cases.asked();
            let parts = split(second_is, is(&first), |[c, _]| c == OTHER);
            assert!(matches!(parts, [None, Some(_)]));
            assert_eq!(cases.asked(), count);
        }
    }

    /// That `c0` is below 0x2000000, but Rust is wrong about one value.
    fn wrong_about(solver: &Solver, wrong: u32) -> Condition {
        let expr = (*is_below(solver, 1, 0x2000000).holds.0).clone();
        solver.condition(expr, 1, "the wrong one", move |_, example| {
            let value = example[&name(0)] as u32;
            (value < 0x2000000) != (value == wrong)
        })
    }

    /// Checks that a comparison has failed for good, and that the error names the condition and
    /// the example.
    fn assert_differs(solver: &Solver, parts: Result<[Option<Path>; 2], String>, value: u32) {
        let error = parts.unwrap_err();
        assert!(error.starts_with("the wrong one: for "), "{error}");
        assert!(error.contains(&format!("{{\"c0\": {value}}}")), "{error}");
        let error = Some(Failure {
            error,
            is_late: false,
        });
        assert_eq!(solver.failure(), error);
    }

    /// Both sides have examples, so the solver is not asked and cannot notice this.
    #[test]
    fn a_difference_between_the_rules_and_the_solver_is_noticed() {
        let (machine, abi) = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let cases = KnownCases::new(&model);
        // The first example is 1.
        let solver = Solver::new(Arc::clone(&cases));
        let parts = solver.split(everything(1), &wrong_about(&solver, 1), "a test");
        assert_differs(&solver, parts, 1);

        // An expression that is the same for all constants.
        for is_yes in [false, true] {
            let solver = Solver::new(Arc::clone(&cases));
            let always = constant(is_yes.into(), 1);
            let right = solver.condition(always.clone(), 1, "a test", move |_, _| is_yes);
            assert!(solver.split(everything(1), &right, "a test").is_ok());
            let wrong = solver.condition(always, 1, "the wrong one", move |_, _| !is_yes);
            assert_differs(&solver, solver.split(everything(1), &wrong, "a test"), 1);
        }

        // An expression that cannot be evaluated is not "the same".
        let solver = Solver::new(Arc::clone(&cases));
        let other = equal(unknowns(2)[&name(1)].clone(), constant(5, 32));
        let broken = solver.condition(other, 1, "the wrong one", |_, example| {
            example[&name(0)] == 1
        });
        assert_differs(&solver, solver.split(everything(1), &broken, "a test"), 1);
        assert_eq!((cases.asked(), cases.answered()), (0, 0));
    }

    /// A later split can leave another example, and what was compared for the first one says
    /// nothing about it.
    #[test]
    fn conditions_are_compared_again_for_another_example() {
        let (machine, abi) = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        // One that the path has already, and one that only the solver finds.
        for value in [2, 0x1234567] {
            for is_brief in [false, true] {
                let solver = Solver::new(KnownCases::new(&model));
                let path = match is_brief {
                    true => everything(1).brief(),
                    false => everything(1),
                };
                let is_known = path
                    .examples()
                    .any(|example| example[&name(0)] == i64::from(value));
                assert_eq!(is_known, value == 2);
                // Wrong for the value, but the example is 1.
                let wrong = wrong_about(&solver, value);
                let [_, Some(large)] = solver.split(path.clone(), &wrong, "a test").unwrap() else {
                    panic!("both are possible");
                };
                // For Rust, the value is a large one. The solver says that no large one is it.
                assert!(solver.failure().is_none());
                if is_known {
                    let parts = solver.split(large, &is(&solver, 1, value), "a test");
                    assert_differs(&solver, parts, value);
                    continue;
                }
                let [Some(small), _] = solver.split(path, &wrong, "a test").unwrap() else {
                    panic!("both are possible");
                };
                let parts = solver.split(small, &is(&solver, 1, value), "a test");
                assert_differs(&solver, parts, value);
            }
        }
    }

    /// The same for an expression that is always 1, if only a later example shows the difference.
    #[test]
    fn a_constant_expression_is_compared_again_for_another_example() {
        let (machine, abi) = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        for is_yes in [true, false] {
            let solver = Solver::new(KnownCases::new(&model));
            let always = constant(is_yes.into(), 1);
            let wrong = solver.condition(always, 1, "the wrong one", move |_, example| {
                (example[&name(0)] != 2) == is_yes
            });
            let parts = solver.split(everything(1), &wrong, "a test").unwrap();
            let path = match (is_yes, parts) {
                (true, [Some(path), None]) | (false, [None, Some(path)]) => path,
                parts => panic!("it is always the same: {parts:?}"),
            };
            let parts = solver.split(path, &is(&solver, 1, 2), "a test");
            assert_differs(&solver, parts, 2);
        }
    }

    /// A brief path leaves out the conditions on other constants when it asks the solver. The
    /// example that the solver finds must still meet them.
    #[test]
    fn an_example_of_a_brief_path_meets_the_conditions_that_were_left_out() {
        let (machine, abi) = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let solver = Solver::new(KnownCases::new(&model));
        let expr = equal(unknowns(2)[&name(1)].clone(), constant(0x1234567, 32));
        let second = solver.condition(expr, 2, "a test", |_, example| {
            example[&name(1)] == 0x1234567
        });
        // No example has these values, so the solver finds both.
        let mut path = everything(2).brief();
        for condition in [second, is(&solver, 2, 0x7654321)] {
            let [Some(part), Some(_)] = solver.split(path, &condition, "a test").unwrap() else {
                panic!("both are possible");
            };
            path = part;
        }
        let values = [0, 1].map(|index| path.example()[&name(index)]);
        assert_eq!(values, [0x7654321, 0x1234567]);
    }

    /// Two rules can have the same expression, and each has its own calculation.
    #[test]
    fn every_calculation_of_an_expression_is_compared() {
        let (machine, abi) = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let solver = Solver::new(KnownCases::new(&model));
        let right = is_below(&solver, 1, 0x2000000);
        let [Some(small), _] = solver.split(everything(1), &right, "a test").unwrap() else {
            panic!("some are small");
        };
        // One for more constants says nothing about these.
        let expr = (*right.holds.0).clone();
        solver.condition(expr, 2, "a test", |_, example| example[&name(1)] == 7);
        let parts = solver.split(small.clone(), &right, "a test").unwrap();
        assert!(matches!(parts, [Some(_), None]));
        let parts = solver.split(small, &wrong_about(&solver, 1), "a test");
        assert!(parts.is_err() && solver.failure().is_some());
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
