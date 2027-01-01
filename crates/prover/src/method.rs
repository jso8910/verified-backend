//! How the solver sees the numbers of a rule, and how long it may take.
//!
//! It gets bits first. If their time is over, [whole numbers](crate::whole) get
//! the same time again, for the questions that bits left open. For a `select` rule,
//! that happens only if somebody chooses whole numbers.
use std::{
    cell::{Cell, RefCell},
    fmt,
    time::{Duration, Instant},
};

use isa_spec::claim::{Answer, Claim};

use model::sequence::{NoVerdict, Optional};
use rules::steps::Method;

use crate::{
    Open,
    whole::{self, Refusal},
};

/// How long the solver took with each method. `None` if it was not used.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Times {
    pub bits: Option<Duration>,
    pub whole_numbers: Option<Duration>,
}

impl Times {
    /// What gave the answer, or was tried last if there is none. Whole numbers only get
    /// what bits left open. `None` if the solver was not needed.
    pub fn method(&self) -> Option<Method> {
        match (self.bits, self.whole_numbers) {
            (_, Some(_)) => Some(Method::WholeNumbers),
            (Some(_), None) => Some(Method::Bits),
            (None, None) => None,
        }
    }
}

/// What worked, and how long each took. Nothing if the solver was not needed.
impl fmt::Display for Times {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let bits = self.bits.unwrap_or_default().as_secs_f64();
        let whole = self.whole_numbers.unwrap_or_default().as_secs_f64();
        match (self.bits, self.whole_numbers) {
            (None, None) => Ok(()),
            (Some(_), None) => write!(f, " with bits in {bits:.2} s"),
            (None, Some(_)) => write!(f, " with whole numbers in {whole:.2} s"),
            (Some(_), Some(_)) => {
                write!(
                    f,
                    " with whole numbers in {whole:.2} s, after {bits:.2} s with bits"
                )
            }
        }
    }
}

/// Answers a question that bits left open, within a time limit.
type Second = fn(&Claim, Duration) -> Result<Answer, Refusal>;

/// The time for one question about a rule, and what answers it.
pub struct Budget {
    /// For each method.
    pub limit: Duration,
    /// `None` if nobody chose one.
    method: Option<Method>,
    times: RefCell<Times>,
    /// An operation that whole numbers do not know.
    refused: RefCell<Option<String>>,
    /// An operation that kept whole numbers from getting a use.
    left_out: RefCell<Option<String>>,
    second: Second,
    /// No question gets time after this, whatever the limit is.
    end: Option<Instant>,
    /// Time of each method that is kept for later questions.
    kept: Cell<Duration>,
    /// When bits have no time any more. `None` if that is too late to be a time.
    end_of_bits: Cell<Option<Instant>>,
    /// Since then, all time counts for whole numbers: they had a question, and bits have no
    /// time any more. Preparing their next question takes time too, and there can be hundreds,
    /// one for each case.
    whole_since: Cell<Option<Instant>>,
}

impl Budget {
    pub fn new(method: Option<Method>, limit: Duration) -> Self {
        Self {
            limit,
            method,
            times: RefCell::default(),
            refused: RefCell::default(),
            left_out: RefCell::default(),
            second: whole::check,
            end: None,
            kept: Cell::default(),
            end_of_bits: Cell::default(),
            whole_since: Cell::default(),
        }
    }

    /// The same, but both methods together have only time until `end`.
    pub fn until(self, end: Option<Instant>) -> Self {
        Self { end, ..self }
    }

    /// Another solver gets every question, in place of both methods.
    #[cfg(test)]
    pub fn only(second: Second, limit: Duration) -> Self {
        Self::with_second(Some(Method::WholeNumbers), second, limit)
    }

    /// Another solver gets what bits leave open.
    #[cfg(test)]
    pub fn with_second(method: Option<Method>, second: Second, limit: Duration) -> Self {
        Self {
            second,
            ..Self::new(method, limit)
        }
    }

    pub fn times(&self) -> Times {
        *self.times.borrow()
    }

    /// Whether whole numbers did not know an operation.
    pub fn has_refused(&self) -> bool {
        self.refused.borrow().is_some()
    }

    /// What whole numbers did not get of the facts that an agent uses.
    pub fn left_out(&self) -> Option<String> {
        let operation = self.left_out.borrow();
        let operation = operation.as_ref()?;
        Some(format!(
            "Whole numbers left out the use of a fact, because they do not know `{operation}`"
        ))
    }

    /// The reason why there is no answer, with an operation that kept whole numbers
    /// from helping.
    pub fn explain(&self, open: Open) -> Open {
        self.explain_for(self.method, open)
    }

    /// The same for a question whose method an agent has chosen. The agent then hears what
    /// that cannot do too.
    pub fn explain_choice(&self, method: Option<Method>, open: Open) -> Open {
        let mut open = self.explain_for(method, open);
        if method == Some(Method::WholeNumbers) {
            if self.has_refused() {
                open.for_agents.clone_from(&open.reason);
            } else if let Some(left_out) = self.left_out() {
                open.for_agents = format!("{}. {left_out}", open.for_agents);
            }
        }
        open
    }

    /// Later answers do not name operations from the questions before.
    pub fn forget_operations(&self) {
        self.refused.take();
        self.left_out.take();
    }

    fn explain_for(&self, method: Option<Method>, open: Open) -> Open {
        let reason = match &*self.refused.borrow() {
            None => match self.left_out() {
                Some(left_out) => format!("{}. {left_out}", open.reason),
                None => open.reason,
            },
            Some(operation) if method == Some(Method::WholeNumbers) => {
                format!("whole numbers do not know `{operation}`")
            }
            Some(operation) => {
                format!("{}. Whole numbers do not know `{operation}`", open.reason)
            }
        };
        Open { reason, ..open }
    }

    /// Keeps half of the limit of each method for the questions after `work`.
    pub fn half<R>(&self, work: impl FnOnce() -> R) -> R {
        self.kept.set(self.limit / 2);
        let result = work();
        self.kept.set(Duration::ZERO);
        result
    }

    /// The time for the next question to a method that was used for this long.
    fn left(&self, used: Duration) -> Duration {
        let left = self.limit.saturating_sub(self.kept.get() + used);
        let end = self.end;
        end.map_or(left, |end| {
            left.min(end.saturating_duration_since(Instant::now()))
        })
    }

    /// Runs `work`, which gets the time that is left for bits, and may call
    /// [`Self::whole_numbers`]. That does not count for bits.
    pub fn bits<R>(&self, work: impl FnOnce(Duration) -> R) -> R {
        let used = self.times.borrow().bits.unwrap_or_default();
        let whole_before = self.times.borrow().whole_numbers.unwrap_or_default();
        let start = Instant::now();
        // Without time, bits leave every question open.
        let left = match self.method {
            Some(Method::WholeNumbers) => Duration::ZERO,
            _ => self.left(used),
        };
        self.end_of_bits.set(start.checked_add(left));
        self.whole_since.set(None);
        let result = work(left);
        if self.method == Some(Method::WholeNumbers) {
            return result;
        }
        let mut times = self.times.borrow_mut();
        let whole = times.whole_numbers.unwrap_or_default() - whole_before;
        times.bits = Some(used + start.elapsed().saturating_sub(whole));
        result
    }

    /// The answer to a question that bits left open. `None` if this method is not
    /// allowed, or does not know an operation of the question. An optional assumption with
    /// such an operation is left out.
    pub fn whole_numbers(
        &self,
        claim: &Claim,
        optional: &[Optional],
    ) -> Result<Option<Answer>, NoVerdict> {
        match self.method {
            Some(Method::Bits) => Ok(None),
            _ => self.chosen_whole_numbers(claim, optional),
        }
    }

    /// The same if an agent has chosen whole numbers for this question, which counts more
    /// than the method of the rule.
    pub fn chosen_whole_numbers(
        &self,
        claim: &Claim,
        optional: &[Optional],
    ) -> Result<Option<Answer>, NoVerdict> {
        let mut definitions = claim.definitions.to_vec();
        let mut assumptions = claim.assumptions.to_vec();
        for optional in optional {
            match whole::unknown_operation(optional) {
                Some(operation) => {
                    self.left_out.borrow_mut().get_or_insert(operation);
                }
                None => {
                    definitions.extend(optional.definitions.iter().cloned());
                    assumptions.push(optional.assumption.clone());
                }
            }
        }
        let claim = &Claim {
            definitions: &definitions,
            assumptions: &assumptions,
            ..*claim
        };
        let start = Instant::now();
        let since = self.whole_since.get();
        let prepared = since.map_or(Duration::ZERO, |since| {
            start.saturating_duration_since(since)
        });
        let used = self.times.borrow().whole_numbers.unwrap_or_default() + prepared;
        let answer = match (self.second)(claim, self.left(used)) {
            Ok(answer) => answer,
            Err(Refusal::Operation(operation)) => {
                self.refused.borrow_mut().get_or_insert(operation);
                return Ok(None);
            }
            Err(Refusal::NothingWrong(text)) => return Err(NoVerdict::NothingWrong(text)),
            Err(Refusal::Error(error)) => return Err(NoVerdict::Error(error.to_string())),
        };
        let elapsed = start.elapsed();
        self.times.borrow_mut().whole_numbers = Some(used + elapsed);
        // If bits still have time, they have it later. Whoever calls this does the same.
        let end_of_bits = self.end_of_bits.get().and_then(|end| match start < end {
            true => end.checked_add(elapsed),
            false => Some(end),
        });
        self.end_of_bits.set(end_of_bits);
        self.whole_since
            .set(end_of_bits.map(|end| end.max(Instant::now())));
        Ok(Some(answer))
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use isa_spec::{
        claim::{Definition, Reason, Unknown},
        instruction_semantics::{
            Expr, and_expr, constant, equal, mul, not_expr, read_register, unsigned_less_than,
        },
        machine::Endianness,
        semantic_matching::BitWord,
    };

    use super::*;

    const LIMIT: Duration = Duration::from_millis(500);

    /// Asks as `Semantics::prove_with` does: bits first, and what they leave open is
    /// for whole numbers. Also returns the time that was left for bits.
    fn ask(budget: &Budget, assumptions: &[Expr], conclusion: &Expr) -> (Duration, Answer) {
        let claim = Claim {
            definitions: &[],
            assumptions,
            conclusion,
            data_endianness: Endianness::Little,
        };
        budget.bits(|left| {
            let answer = match claim.check(left).unwrap() {
                Answer::Unknown(reason) => {
                    let answer = budget.whole_numbers(&claim, &[]).unwrap();
                    answer.unwrap_or(Answer::Unknown(reason))
                }
                answer => answer,
            };
            (left, answer)
        })
    }

    /// The factors of a large prime, which neither method finds in this time.
    #[test]
    fn each_method_has_its_own_time() {
        let [a, b] = [1, 2].map(|number| read_register(constant(number, 8), 64));
        let small = [&a, &b].map(|x| unsigned_less_than(x.clone(), constant(1 << 31, 64)));
        let prime = constant((1 << 61) - 1, 64);
        let no_factors = not_expr(equal(mul(a.clone(), b.clone()), prime));
        let budget = Budget::new(None, LIMIT);
        let start = Instant::now();
        // The time that each method gets. The second question gets nearly nothing,
        // because the first used up all.
        for is_first in [true, false] {
            let (for_bits, answer) = ask(&budget, &small, &no_factors);
            let Answer::Unknown(Unknown::Conclusion(Reason::TimeLimit(for_whole))) = answer else {
                panic!("{answer:?}");
            };
            for left in [for_bits, for_whole] {
                match is_first {
                    true => assert_eq!(left, LIMIT),
                    // Z3 can stop a moment too early.
                    false => assert!(left < LIMIT / 10, "{left:?}"),
                }
            }
            // Nothing counts twice. How long Z3 needs to stop depends on what else
            // the computer does, so there is no other upper limit.
            let times = budget.times();
            let [bits, whole] = [times.bits, times.whole_numbers].map(Option::unwrap);
            assert!(bits > LIMIT / 2 && whole > LIMIT / 2, "{times:?}");
            assert!(bits + whole <= start.elapsed(), "{times:?}");
        }
        assert_eq!(budget.explain("late".into()), "late".into());
        let anded = equal(and_expr(a, b.clone()), b);
        ask(&budget, &small, &anded);
        let open = budget.explain("late".into());
        assert_eq!(open.reason, "late. Whole numbers do not know `And`");
        assert_eq!(open.for_agents, "late");
    }

    /// The time that is left for whole numbers, which never have an answer here.
    fn left_for_whole_numbers(budget: &Budget) -> Duration {
        let claim = Claim {
            definitions: &[],
            assumptions: &[],
            conclusion: &constant(1, 1),
            data_endianness: Endianness::Little,
        };
        match budget.whole_numbers(&claim, &[]) {
            Ok(Some(Answer::Unknown(Unknown::Conclusion(Reason::TimeLimit(left))))) => left,
            answer => panic!("{answer:?}"),
        }
    }

    fn without_answers(method: Option<Method>, limit: Duration) -> Budget {
        Budget {
            second: |_, left| {
                let reason = Reason::TimeLimit(left);
                Ok(Answer::Unknown(Unknown::Conclusion(reason)))
            },
            ..Budget::new(method, limit)
        }
    }

    /// Whole numbers get an optional assumption together with the definitions that it needs.
    #[test]
    fn an_optional_assumption_counts() {
        let value = read_register(constant(1, 8), 32);
        let name = BitWord::new(2, 8);
        let five = || constant(5, 32);
        let is_small = |expr| unsigned_less_than(expr, five());
        let claim = Claim {
            definitions: &[],
            assumptions: &[],
            conclusion: &is_small(value.clone()),
            data_endianness: Endianness::Little,
        };
        let optional = Optional {
            definitions: vec![Definition { name, value }],
            assumption: is_small(Definition::read(name, 32)),
        };
        let ask = |optional: &[Optional]| {
            let budget = Budget::new(None, Duration::from_secs(60));
            budget.whole_numbers(&claim, optional).unwrap().unwrap()
        };
        assert!(matches!(ask(&[]), Answer::Counterexample(_)));
        assert_eq!(ask(&[optional]), Answer::AlwaysTrue);
    }

    /// The time of whole numbers for an earlier question does not count as theirs again. Then
    /// bits would get more than their limit.
    #[test]
    fn bits_count_only_the_time_of_their_own_question() {
        let nap = Duration::from_millis(100);
        let budget = Budget {
            second: |_, left| {
                thread::sleep(Duration::from_millis(300));
                let reason = Reason::TimeLimit(left);
                Ok(Answer::Unknown(Unknown::Conclusion(reason)))
            },
            ..Budget::new(None, Duration::from_secs(600))
        };
        budget.bits(|_| left_for_whole_numbers(&budget));
        let before = budget.times().bits.unwrap();
        budget.bits(|_| thread::sleep(nap));
        let took = budget.times().bits.unwrap() - before;
        assert!(took >= nap, "{took:?}");
    }

    /// So the questions after `half` have at least the other half.
    #[test]
    fn half_of_the_time_is_kept() {
        let minute = Duration::from_secs(60);
        let budget = without_answers(None, minute);
        let left = || budget.bits(|bits| [bits, left_for_whole_numbers(&budget)]);
        for left in budget.half(left) {
            assert!(left <= minute / 2 && left > minute / 3, "{left:?}");
        }
        for left in left() {
            assert!(left > minute / 2, "{left:?}");
        }
    }

    /// With hundreds of cases, this can take longer than the questions themselves.
    #[test]
    fn preparing_questions_for_whole_numbers_takes_their_time() {
        let short = Duration::from_millis(200);
        for method in [None, Some(Method::WholeNumbers)] {
            let budget = without_answers(method, short);
            let start = Instant::now();
            budget.bits(|bits| {
                thread::sleep(bits);
                // Nothing has asked whole numbers yet, so they have all their time.
                assert_eq!(left_for_whole_numbers(&budget), short);
                let since = Instant::now();
                while !left_for_whole_numbers(&budget).is_zero() {
                    assert!(since.elapsed() < 10 * short, "the time never ends");
                    thread::sleep(short / 20);
                }
                assert!(since.elapsed() >= short);
            });
            // Nothing counts twice.
            let times = budget.times();
            let [bits, whole] = [times.bits, times.whole_numbers].map(Option::unwrap_or_default);
            assert!(
                whole >= short && bits + whole <= start.elapsed(),
                "{times:?}"
            );
        }
        // As long as bits have time, it is theirs.
        let budget = without_answers(None, Duration::from_secs(60));
        budget.bits(|_| {
            let first = left_for_whole_numbers(&budget);
            thread::sleep(short);
            let second = left_for_whole_numbers(&budget);
            assert!(first - second < short / 2, "{first:?}, {second:?}");
        });
    }

    /// An agent can choose whole numbers for one question, and leave the next to bits.
    #[test]
    fn whole_numbers_before_bits_do_not_take_their_time() {
        const PAUSE: Duration = Duration::from_millis(50);
        let budget = Budget {
            second: |_, _| {
                thread::sleep(PAUSE);
                Ok(Answer::AlwaysTrue)
            },
            ..Budget::new(Some(Method::Bits), Duration::from_secs(60))
        };
        let claim = Claim {
            definitions: &[],
            assumptions: &[],
            conclusion: &constant(1, 1),
            data_endianness: Endianness::Little,
        };
        let end = || budget.end_of_bits.get().unwrap();
        budget.bits(|_| {
            let before = end();
            // The method of the rule says bits.
            assert!(budget.whole_numbers(&claim, &[]).unwrap().is_none());
            assert_eq!(end(), before);
            let answer = budget.chosen_whole_numbers(&claim, &[]).unwrap();
            assert!(matches!(answer, Some(Answer::AlwaysTrue)), "{answer:?}");
            assert!(end() >= before + PAUSE);
        });
        assert!(budget.times().whole_numbers >= Some(PAUSE));
    }

    #[test]
    fn times_are_shown() {
        let [bits, whole_numbers] = [1500, 20].map(|ms| Some(Duration::from_millis(ms)));
        let whole = Some(Method::WholeNumbers);
        for (bits, whole_numbers, method, text) in [
            (None, None, None, ""),
            (bits, None, Some(Method::Bits), " with bits in 1.50 s"),
            (None, whole_numbers, whole, " with whole numbers in 0.02 s"),
            (
                bits,
                whole_numbers,
                whole,
                " with whole numbers in 0.02 s, after 1.50 s with bits",
            ),
        ] {
            let times = Times {
                bits,
                whole_numbers,
            };
            assert_eq!((times.method(), &*times.to_string()), (method, text));
        }
    }
}
