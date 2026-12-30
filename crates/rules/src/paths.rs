//! Splits the values of unknown constants into cases.
use std::{cell::RefCell, collections::HashMap, rc::Rc, time::Duration};

use isa_spec::{
    claim::{Answer, Claim, Example, Unknown},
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

/// The values of the constants for which the compiler takes the same way.
#[derive(Clone, Debug)]
pub struct Path {
    conditions: Vec<Expr>,
    /// Some of these values. There is always at least one, so a path is never
    /// empty.
    examples: Vec<Rc<Constants>>,
}

impl Path {
    pub fn example(&self) -> &Constants {
        &self.examples[0]
    }
}

/// What is known, and what is asked.
type Question = (Vec<Expr>, Expr);

/// Asks Z3 about cases. Keeps the answers, because removing one rule from a set
/// changes few questions.
pub struct Solver {
    /// For errors.
    isa: String,
    /// Bounds one question. No answer in time is an error, never an answer.
    limit: Duration,
    /// A case without any example has the example `None`.
    answers: RefCell<HashMap<Question, Option<Constants>>>,
    /// The first question that had no answer, as an error.
    failure: RefCell<Option<String>>,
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
    }
}

impl Solver {
    pub fn new(model: &TargetModel) -> Self {
        Self {
            isa: model.machine.name.clone(),
            limit: model.question_limit,
            answers: RefCell::default(),
            failure: RefCell::default(),
        }
    }

    /// The first error of a question. Whoever turns errors into something else, such
    /// as the state of an entry, needs this to tell "no" from "no answer".
    pub fn failure(&self) -> Option<String> {
        self.failure.borrow().clone()
    }

    #[cfg(test)]
    pub fn set_limit(&mut self, limit: Duration) {
        self.limit = limit;
    }

    /// The part of a path where a condition holds, and the rest. `condition` is
    /// an expression over [`unknowns`], and `holds` the same for known values.
    /// `question` is for errors.
    pub fn split(
        &self,
        path: Path,
        condition: &Expr,
        holds: impl Fn(&Constants) -> bool,
        question: &str,
    ) -> Result<[Option<Path>; 2], String> {
        match *condition {
            Expr::Const { value: 1, .. } => return Ok([Some(path), None]),
            Expr::Const { .. } => return Ok([None, Some(path)]),
            _ => {}
        }
        let examples = path.examples.iter().cloned();
        let (yes, no): (Vec<_>, Vec<_>) = examples.partition(|example| holds(example));
        let part = |mut examples: Vec<Rc<Constants>>, condition: Expr, is_yes: bool| {
            if examples.is_empty() {
                let Some(mut example) = self.example(&path.conditions, &condition, question)?
                else {
                    return Ok(None);
                };
                // It has only the constants that matter.
                for name in path.example().keys() {
                    example.entry(name.clone()).or_insert(0);
                }
                if holds(&example) != is_yes {
                    return Err(format!(
                        "the solver and the rules disagree about {example:?}"
                    ));
                }
                examples.push(example.into());
            }
            let mut conditions = path.conditions.clone();
            conditions.push(condition);
            Ok(Some(Path {
                conditions,
                examples,
            }))
        };
        match (
            part(yes, condition.clone(), true)?,
            part(no, negate(condition.clone()), false)?,
        ) {
            // Without the condition, which says nothing new.
            (Some(_), None) => Ok([Some(path), None]),
            (None, Some(_)) => Ok([None, Some(path)]),
            parts => Ok(parts.into()),
        }
    }

    /// Values for which these conditions hold.
    fn example(
        &self,
        known: &[Expr],
        condition: &Expr,
        question: &str,
    ) -> Result<Option<Constants>, String> {
        let answer = self.ask(known, condition, question);
        if let Err(error) = &answer {
            let mut failure = self.failure.borrow_mut();
            failure.get_or_insert_with(|| error.clone());
        }
        answer
    }

    fn ask(
        &self,
        known: &[Expr],
        condition: &Expr,
        question: &str,
    ) -> Result<Option<Constants>, String> {
        let key = (known.to_vec(), condition.clone());
        if let Some(answer) = self.answers.borrow().get(&key) {
            return Ok(answer.clone());
        }
        let claim = Claim {
            definitions: &[],
            assumptions: known,
            conclusion: &negate(condition.clone()),
            data_endianness: Endianness::Little,
        };
        let answer = match claim.check(self.limit).map_err(|error| error.to_string())? {
            Answer::AlwaysTrue => None,
            Answer::Counterexample(example) => Some(values(&example)),
            Answer::Contradiction => return Err("a case without any constants".into()),
            Answer::Unknown(Unknown::Conclusion(reason) | Unknown::Assumptions(reason)) => {
                let all = known.iter().cloned().fold(condition.clone(), both);
                return Err(no_answer(&self.isa, &reason, question, &all));
            }
        };
        self.answers.borrow_mut().insert(key, answer.clone());
        Ok(answer)
    }
}

fn values(example: &Example) -> Constants {
    let known = example.registers.iter();
    let known = known.map(|(BitWord { value: index, .. }, word)| {
        (name(*index as usize), i64::from(word.value as i32))
    });
    known.collect()
}
