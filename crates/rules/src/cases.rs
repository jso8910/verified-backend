//! What the solver has said about unknown constants, for all compilers of one run.
use std::{
    collections::HashMap,
    fmt,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
};

use isa_spec::instruction_semantics::Expr;
use model::TargetModel;

use crate::number::Constants;

/// The solver's answers about one target, which [`crate::compiler::Compiler::with_cases`]
/// shares. Only answers are here, and no errors: a question whose time ran out is asked again.
///
/// An answer depends on nothing but the question. It has no name of a rule, and no number of
/// constants: an example has values only for the constants of the question, and whoever asks
/// adds the others.
pub struct KnownCases<'a> {
    /// So nobody can use the answers for another ISA or with another limit.
    pub model: &'a TargetModel<'a>,
    known: Mutex<Known>,
    asked: AtomicUsize,
}

#[derive(Default)]
struct Known {
    /// Every expression of a question, with its number. The map compares them as a whole. None
    /// is ever removed, so a number always stands for the same expression.
    numbers: HashMap<Arc<Expr>, u32>,
    /// An example for each question, or `None` if there is none.
    answers: HashMap<Question, Option<Constants>>,
}

/// The numbers of the conditions that are known, in their order, and then of the one that is
/// asked.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Question(Box<[u32]>);

impl Question {
    pub(crate) fn new(known: impl Iterator<Item = u32>, condition: u32) -> Self {
        Self(known.chain([condition]).collect())
    }
}

impl<'a> KnownCases<'a> {
    /// Without any answer.
    pub fn new(model: &'a TargetModel<'a>) -> Arc<Self> {
        Arc::new(Self {
            model,
            known: Mutex::default(),
            asked: AtomicUsize::new(0),
        })
    }

    /// How many questions the solver got, also those without an answer.
    pub fn asked(&self) -> usize {
        self.asked.load(Ordering::Relaxed)
    }

    /// How many questions have an answer here.
    pub fn answered(&self) -> usize {
        self.known().answers.len()
    }

    pub(crate) fn count_question(&self) {
        self.asked.fetch_add(1, Ordering::Relaxed);
    }

    /// The number of this expression for a [`Question`].
    pub(crate) fn number_of(&self, expr: &Arc<Expr>) -> u32 {
        let mut known = self.known();
        let next = u32::try_from(known.numbers.len()).expect("memory ends before the numbers");
        *known.numbers.entry(Arc::clone(expr)).or_insert(next)
    }

    pub(crate) fn answer(&self, question: &Question) -> Option<Option<Constants>> {
        self.known().answers.get(question).cloned()
    }

    /// If two threads had the same question, the first example stays. Both are right.
    pub(crate) fn keep(&self, question: Question, answer: Option<Constants>) {
        self.known().answers.entry(question).or_insert(answer);
    }

    /// Never locked while the solver works. Each change is complete or does not happen, so a
    /// panic of another thread breaks nothing.
    fn known(&self) -> MutexGuard<'_, Known> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl fmt::Debug for KnownCases<'_> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let Self { model, .. } = self;
        let (isa, answered) = (&model.machine.name, self.answered());
        write!(f, "KnownCases({isa}, {answered} answers)")
    }
}
