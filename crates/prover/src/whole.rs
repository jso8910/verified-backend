//! Asks Z3 about whole numbers instead of bits.
//!
//! With bits, a product or a quotient is a huge circuit for Z3. With whole
//! numbers, which Z3 calls `Int`, it knows the laws of arithmetic.
//!
//! The translation is trusted: a mistake here could prove something wrong. It
//! is exact, because SMT-LIB defines these operations on bits by whole numbers, and
//! subtraction by two of them. A value with `w` bits is the number from 0 to
//! `2^w - 1` that these bits stand for, and a result that does not fit wraps
//! around, so it is taken `mod 2^w`. Nothing assumes that a result fits. An
//! operation without an exact translation here is refused.
use std::{
    collections::{HashMap, hash_map::Entry},
    str::FromStr,
    time::{Duration, Instant},
};

use isa_spec::{
    claim::{Answer, Claim, ClaimError, Defined, Definition, Example, Reason, Unknown},
    evaluator::evaluate_with_endianness,
    instruction_semantics::Expr,
    semantic_matching::BitWord,
};
use z3::{
    Config, Params, SatResult, Solver,
    ast::{Bool, Int},
    with_z3_config,
};

/// Why there is no answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The translation does not know this operation. With bits, there can be an
    /// answer.
    Operation(String),
    /// Z3 has this example against the claim, and the evaluator says that the claim holds
    /// for it. So one of them has a mistake, or the translation.
    NothingWrong(String),
    /// The claim makes no sense, or Z3's example has no value.
    Error(ClaimError),
}

/// Answers the same question as [`Claim::check`], with whole numbers.
pub fn check(claim: &Claim, limit: Duration) -> Result<Answer, Refusal> {
    check_translated(claim, claim, limit)
}

/// The solver gets `translated`, and the evaluator checks its example with `claim`. They are
/// only different in a test, which makes a mistake in the translation on purpose.
pub fn check_translated(
    claim: &Claim,
    translated: &Claim,
    limit: Duration,
) -> Result<Answer, Refusal> {
    let deadline = Instant::now().checked_add(limit);
    with_z3_config(&Config::new(), || {
        let mut numbers = Numbers::default();
        for definition in translated.definitions {
            numbers.define(definition)?;
        }
        let assumptions = translated.assumptions.iter();
        let assumptions = assumptions.map(|assumption| numbers.condition(assumption));
        let assumptions: Vec<_> = assumptions.collect::<Result<_, _>>()?;
        let is_wrong = numbers.condition(translated.conclusion)?.not();
        let query = Query {
            claim,
            numbers: &numbers,
            assumptions: &assumptions,
            limit,
            deadline,
        };
        Ok(match query.satisfy(Some(&is_wrong))? {
            // It also shows that the assumptions can be true.
            Satisfied::Yes(example) => Answer::Counterexample(example),
            Satisfied::Unknown(reason) => Answer::Unknown(Unknown::Conclusion(reason)),
            Satisfied::No => match query.satisfy(None)? {
                Satisfied::Yes(_) => Answer::AlwaysTrue,
                Satisfied::No => Answer::Contradiction,
                Satisfied::Unknown(reason) => Answer::Unknown(Unknown::Assumptions(reason)),
            },
        })
    })
}

/// A whole number that stands for a value with this many bits. It is never
/// negative, and less than `2^width`.
#[derive(Clone)]
struct Number {
    value: Int,
    width: u16,
}

/// The numbers of registers and definitions.
#[derive(Default)]
struct Numbers {
    known: HashMap<BitWord, Number>,
    /// The registers of the state, about which nothing is known but their width.
    inputs: Vec<BitWord>,
    definitions: HashMap<BitWord, Expr>,
}

impl Numbers {
    fn define(&mut self, Definition { name, value }: &Definition) -> Result<(), Refusal> {
        if self.definitions.get(name) == Some(value) {
            return Ok(());
        }
        let number = self.translate(value)?;
        // A read before this was a read of the state.
        if self.known.insert(*name, number).is_some() {
            return Err(ambiguous(format!(
                "register {name:?} has two definitions, or is used before its definition"
            )));
        }
        self.definitions.insert(*name, value.clone());
        Ok(())
    }

    /// Whether a value of one bit is 1.
    fn condition(&mut self, expr: &Expr) -> Result<Bool, Refusal> {
        let Number { value, width } = self.translate(expr)?;
        if width != 1 {
            return Err(ambiguous(format!("a condition has {width} bits: {expr:?}")));
        }
        Ok(is_one(&value))
    }

    fn translate(&mut self, expr: &Expr) -> Result<Number, Refusal> {
        match expr {
            Expr::Const { value, width } => {
                check_width(*width)?;
                let value = int(BitWord::new(*value, *width).value);
                let width = *width;
                Ok(Number { value, width })
            }
            Expr::ReadRegister { register, width } => match register.as_ref() {
                Expr::Const {
                    value,
                    width: selector_width,
                } => {
                    check_width(*selector_width)?;
                    self.read(BitWord::new(*value, *selector_width), *width)
                }
                // It could be any register, also one with a name.
                _ => Err(Refusal::Operation(
                    "ReadRegister with a number that is no constant".into(),
                )),
            },
            Expr::Add(a, b) => self.wrapping(expr, a, b, |a, b| a + b),
            Expr::Sub(a, b) => self.wrapping(expr, a, b, |a, b| a - b),
            Expr::Mul(a, b) => self.wrapping(expr, a, b, |a, b| a * b),
            // SMT-LIB leaves a division by 0 of whole numbers open, but not one of
            // bits. The results always fit.
            Expr::UnsignedDivide(a, b) => {
                let (a, b, width) = self.pair(expr, a, b)?;
                let largest = int(BitWord::new(u128::MAX, width).value);
                let value = is_zero(&b).ite(&largest, &a.div(&b));
                Ok(Number { value, width })
            }
            Expr::UnsignedRemainder(a, b) => {
                let (a, b, width) = self.pair(expr, a, b)?;
                let value = is_zero(&b).ite(&a, &a.modulo(&b));
                Ok(Number { value, width })
            }
            // The lowest bits. Others would need a division too.
            Expr::Extract {
                value,
                high,
                low: 0,
            } => {
                let number = self.translate(value)?;
                if *high >= number.width {
                    let bits = number.width;
                    return Err(ambiguous(format!("a value has {bits} bits: {expr:?}")));
                }
                let width = high + 1;
                let value = number.value.modulo(power(width));
                Ok(Number { value, width })
            }
            Expr::Extract { low, .. } => Err(Refusal::Operation(format!("Extract from bit {low}"))),
            // More zeros in front do not change a number.
            Expr::ZeroExtend { value, to_width } => {
                check_width(*to_width)?;
                let Number { value, width } = self.translate(value)?;
                if *to_width < width {
                    return Err(ambiguous(format!("a value has {width} bits: {expr:?}")));
                }
                let width = *to_width;
                Ok(Number { value, width })
            }
            // Only for conditions. With more bits, whole numbers have no such
            // operation.
            Expr::And(a, b) => self.logic(expr, a, b, Bool::and),
            Expr::Or(a, b) => self.logic(expr, a, b, Bool::or),
            Expr::Not(a) => match self.translate(a)? {
                Number { value, width: 1 } => Ok(truth(&is_one(&value).not())),
                _ => Err(unknown(expr)),
            },
            Expr::Equal(a, b) => self.comparison(expr, a, b, |a, b| a.eq(b)),
            Expr::UnsignedLessThan(a, b) => self.comparison(expr, a, b, |a, b| a.lt(b)),
            _ => Err(unknown(expr)),
        }
    }

    fn read(&mut self, register: BitWord, width: u16) -> Result<Number, Refusal> {
        check_width(width)?;
        let number = match self.known.entry(register) {
            Entry::Occupied(known) => known.get().clone(),
            Entry::Vacant(new) => {
                self.inputs.push(register);
                let name = format!("register_{}_{}", register.width, register.value);
                let value = Int::new_const(name);
                new.insert(Number { value, width }).clone()
            }
        };
        if number.width != width {
            return Err(ambiguous(format!(
                "register {register:?} has {} and {width} bits",
                number.width
            )));
        }
        Ok(number)
    }

    /// Both operands, which must have the same width.
    fn pair(&mut self, expr: &Expr, a: &Expr, b: &Expr) -> Result<(Int, Int, u16), Refusal> {
        let [a, b] = [self.translate(a)?, self.translate(b)?];
        if a.width != b.width {
            return Err(ambiguous(format!(
                "operands have {} and {} bits: {expr:?}",
                a.width, b.width
            )));
        }
        Ok((a.value, b.value, a.width))
    }

    fn wrapping(
        &mut self,
        expr: &Expr,
        a: &Expr,
        b: &Expr,
        calculate: impl Fn(Int, Int) -> Int,
    ) -> Result<Number, Refusal> {
        let (a, b, width) = self.pair(expr, a, b)?;
        // `mod` of SMT-LIB is never negative, also for a negative difference.
        let value = calculate(a, b).modulo(power(width));
        Ok(Number { value, width })
    }

    fn comparison(
        &mut self,
        expr: &Expr,
        a: &Expr,
        b: &Expr,
        compare: impl Fn(&Int, &Int) -> Bool,
    ) -> Result<Number, Refusal> {
        let (a, b, _) = self.pair(expr, a, b)?;
        Ok(truth(&compare(&a, &b)))
    }

    /// An operation on two conditions.
    fn logic(
        &mut self,
        expr: &Expr,
        a: &Expr,
        b: &Expr,
        join: fn(&[Bool]) -> Bool,
    ) -> Result<Number, Refusal> {
        match self.pair(expr, a, b)? {
            (a, b, 1) => Ok(truth(&join(&[is_one(&a), is_one(&b)]))),
            _ => Err(unknown(expr)),
        }
    }
}

/// A condition as a value of one bit.
fn truth(condition: &Bool) -> Number {
    Number {
        value: condition.ite(&Int::from_u64(1), &Int::from_u64(0)),
        width: 1,
    }
}

/// An operation that has no translation here.
fn unknown(expr: &Expr) -> Refusal {
    let text = format!("{expr:?}");
    let name = text.split(|c: char| !c.is_alphanumeric()).next();
    Refusal::Operation(name.unwrap_or_default().into())
}

fn is_one(value: &Int) -> Bool {
    value.eq(Int::from_u64(1))
}

fn is_zero(value: &Int) -> Bool {
    value.eq(Int::from_u64(0))
}

fn int(value: u128) -> Int {
    Int::from_str(&value.to_string()).expect("Z3 reads every decimal number")
}

/// `2^width`, which can be too large for a `u128`.
fn power(width: u16) -> Int {
    int(1 << (width - 1)) * Int::from_u64(2)
}

fn check_width(width: u16) -> Result<(), Refusal> {
    match width {
        1..=128 => Ok(()),
        _ => Err(ambiguous(format!("a value has {width} bits"))),
    }
}

fn ambiguous(error: String) -> Refusal {
    Refusal::Error(ClaimError::Ambiguous(error))
}

enum Satisfied {
    /// By this state. The evaluator has confirmed it.
    Yes(Example),
    No,
    Unknown(Reason),
}

struct Query<'q> {
    claim: &'q Claim<'q>,
    numbers: &'q Numbers,
    assumptions: &'q [Bool],
    limit: Duration,
    /// `None` if the limit is too long to be a time.
    deadline: Option<Instant>,
}

impl Query<'_> {
    /// Looks for a state in which the assumptions are true, and `is_wrong` too.
    fn satisfy(&self, is_wrong: Option<&Bool>) -> Result<Satisfied, Refusal> {
        let solver = Solver::new();
        for register in &self.numbers.inputs {
            let Number { value, width } = &self.numbers.known[register];
            solver.assert(value.ge(Int::from_u64(0)));
            solver.assert(value.lt(power(*width)));
        }
        for condition in self.assumptions.iter().chain(is_wrong) {
            solver.assert(condition);
        }
        let left = self.deadline.map_or(Duration::MAX, |deadline| {
            deadline.saturating_duration_since(Instant::now())
        });
        if left.is_zero() {
            return Ok(Satisfied::Unknown(Reason::TimeLimit(self.limit)));
        }
        // Z3 reads its largest number as no limit at all.
        let left = left.as_millis().clamp(1, u128::from(u32::MAX) - 1);
        let mut params = Params::new();
        params.set_u32("timeout", left as u32);
        solver.set_params(&params);
        match solver.check() {
            SatResult::Unsat => Ok(Satisfied::No),
            SatResult::Unknown => {
                let reason = solver.get_reason_unknown().unwrap_or_default();
                Ok(Satisfied::Unknown(match reason.as_str() {
                    "timeout" | "canceled" => Reason::TimeLimit(self.limit),
                    _ => Reason::Solver(reason),
                }))
            }
            SatResult::Sat => {
                let model = solver.get_model().expect("Z3 keeps the model it found");
                let mut example = Example::default();
                for register in &self.numbers.inputs {
                    let Number { value, width } = &self.numbers.known[register];
                    let value = model.eval(value, true);
                    let value = value.and_then(|value| value.to_string().parse().ok());
                    let value = value.ok_or_else(|| {
                        disagreement(format!("Z3 has no value for register {register:?}"))
                    })?;
                    let value = BitWord::new(value, *width);
                    example.registers.insert(*register, value);
                }
                self.replay(&example, is_wrong.is_some())?;
                Ok(Satisfied::Yes(example))
            }
        }
    }

    /// Fails unless the evaluator gives every condition the value that Z3 does.
    fn replay(&self, example: &Example, is_wrong: bool) -> Result<(), Refusal> {
        let order = self.claim.data_endianness;
        let defined = Defined::new(example, self.claim.definitions, order);
        let defined = defined.map_err(|error| disagreement(error.to_string()))?;
        let conclusion = is_wrong.then_some((self.claim.conclusion, false));
        let assumptions = self.claim.assumptions.iter().map(|expr| (expr, true));
        for (expr, expected) in assumptions.chain(conclusion) {
            let value = evaluate_with_endianness(expr, &defined, order);
            let value = value.map_err(|error| disagreement(format!("{error} in {example:?}")))?;
            // The claim also holds where an assumption is false.
            if value != BitWord::bool(expected) {
                let value = value.value;
                return Err(Refusal::NothingWrong(format!(
                    "{expr:?} is {value} in {example:?}"
                )));
            }
        }
        Ok(())
    }
}

fn disagreement(error: String) -> Refusal {
    Refusal::Error(ClaimError::Disagreement(error))
}

#[cfg(test)]
mod tests {
    use isa_spec::{instruction_semantics::*, machine::Endianness};
    use rand::{RngExt, SeedableRng, rngs::StdRng, seq::IndexedRandom};
    use z3::ast::Ast;

    use super::*;

    const LIMIT: Duration = Duration::from_secs(20);
    const ORDER: Endianness = Endianness::Little;

    type Operation = fn(Expr, Expr) -> Expr;

    const OPERATIONS: [Operation; 7] = [
        add,
        sub,
        mul,
        unsigned_divide,
        unsigned_remainder,
        equal,
        unsigned_less_than,
    ];
    /// Only for one bit.
    const LOGIC: [Operation; 3] = [and_expr, or_expr, |a, _| not_expr(a)];
    /// The lowest bit, and zeros in front.
    const WIDTHS: [Operation; 2] = [|a, _| extract(a, 0, 0), |a, _| zero_extend(a, 40)];

    fn claim<'c>(
        definitions: &'c [Definition],
        assumptions: &'c [Expr],
        conclusion: &'c Expr,
    ) -> Claim<'c> {
        Claim {
            definitions,
            assumptions,
            conclusion,
            data_endianness: ORDER,
        }
    }

    fn ask(assumptions: &[Expr], conclusion: &Expr) -> Result<Answer, Refusal> {
        check(&claim(&[], assumptions, conclusion), LIMIT)
    }

    fn register(number: u128, width: u16) -> Expr {
        read_register(constant(number, 8), width)
    }

    fn name(number: u128) -> BitWord {
        BitWord::new(number, 16)
    }

    fn not(condition: Expr) -> Expr {
        equal(condition, constant(0, 1))
    }

    /// The evaluator's value of an expression without registers.
    fn evaluated(expr: &Expr) -> BitWord {
        evaluate_with_endianness(expr, &Example::default(), ORDER).unwrap()
    }

    /// Compares both values of an operation on two numbers.
    fn compare(operation: Operation, a: u128, b: u128, width: u16) {
        same_value(&operation(constant(a, width), constant(b, width)));
    }

    fn same_value(expr: &Expr) {
        let expected = evaluated(expr);
        let number = Numbers::default().translate(expr).unwrap();
        let value = number.value.simplify().to_string();
        assert_eq!(value, expected.value.to_string(), "{expr:?}");
        assert_eq!(number.width, expected.width, "{expr:?}");
    }

    /// The evaluator refuses an example of Z3 if the translation was wrong. Here, Z3 gets
    /// other conditions than the evaluator.
    #[test]
    fn examples_run_again() {
        let below = |limit| unsigned_less_than(register(1, 32), constant(limit, 32));
        let (assumptions, conclusion) = ([below(5)], below(3));
        let claim = claim(&[], &assumptions, &conclusion);
        let mut numbers = Numbers::default();
        let [five, seven] = [5, 7].map(|limit| numbers.condition(&below(limit)).unwrap());
        let query = |assumptions| Query {
            claim: &claim,
            numbers: &numbers,
            assumptions,
            limit: LIMIT,
            deadline: None,
        };
        let is_refused = |result: Result<Satisfied, Refusal>| match result {
            Err(Refusal::Error(ClaimError::Disagreement(_))) => true,
            Err(error) => panic!("{error:?}"),
            Ok(Satisfied::Yes(_)) => false,
            Ok(_) => panic!("there is an example"),
        };
        let below_five = [five];
        assert!(!is_refused(query(&below_five).satisfy(None)));
        // An assumption is false in each of these, and then only the conclusion is wrong.
        assert!(is_refused(query(&[]).satisfy(Some(&seven.not()))));
        assert!(is_refused(query(&[seven.not()]).satisfy(None)));
        let three = numbers.condition(&conclusion).unwrap();
        let query = Query {
            claim: &claim,
            numbers: &numbers,
            assumptions: &below_five,
            limit: LIMIT,
            deadline: None,
        };
        assert!(is_refused(query.satisfy(Some(&three))));
        assert!(!is_refused(query.satisfy(Some(&three.not()))));
    }

    #[test]
    fn all_small_values() {
        for operation in OPERATIONS {
            for width in 1..=5 {
                for a in 0..1 << width {
                    for b in 0..1 << width {
                        compare(operation, a, b, width);
                    }
                }
            }
        }
        for operation in LOGIC {
            for (a, b) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
                compare(operation, a, b, 1);
            }
        }
        for width in 1..=5 {
            for value in 0..1 << width {
                let value = constant(value, width);
                for high in 0..width {
                    same_value(&extract(value.clone(), high, 0));
                }
                for to_width in width..=6 {
                    same_value(&zero_extend(value.clone(), to_width));
                }
            }
        }
    }

    /// Numbers near those where something wraps around or changes its sign.
    fn extreme(width: u16) -> Vec<u128> {
        let powers = [0, 1, width / 2, width - 1].map(|power| 1_u128 << power);
        let near = powers.map(|power| [power - 1, power, power + 1]);
        let near = near.into_iter().flatten();
        let all = near.flat_map(|value| [value, value.wrapping_neg()]);
        all.map(|value| BitWord::new(value, width).value).collect()
    }

    #[test]
    fn large_values() {
        let mut random = StdRng::seed_from_u64(1);
        for operation in OPERATIONS {
            for width in [32, 64, 127, 128] {
                let mut values = extreme(width);
                values.extend((0..10).map(|_| {
                    let value = random.random::<u128>() >> random.random_range(0..128);
                    BitWord::new(value, width).value
                }));
                for a in &values {
                    for b in &values {
                        compare(operation, *a, *b, width);
                    }
                }
            }
        }
        for width in [32, 64, 127, 128] {
            for value in extreme(width) {
                let value = constant(value, width);
                for high in [0, 7, 30, 31, width - 2, width - 1] {
                    same_value(&extract(value.clone(), high, 0));
                }
                for to_width in [width, 128] {
                    same_value(&zero_extend(value.clone(), to_width));
                }
            }
        }
    }

    /// The solver knows the result for registers too, and accepts no other.
    #[test]
    fn values_of_registers() {
        let mut random = StdRng::seed_from_u64(2);
        for operation in OPERATIONS.into_iter().chain(WIDTHS) {
            for width in [1, 3, 32] {
                let values = extreme(width);
                for _ in 0..15 {
                    let [a, b] = [0, 1].map(|_| *values.choose(&mut random).unwrap());
                    let result = evaluated(&operation(constant(a, width), constant(b, width)));
                    let [x, y] = [0, 1].map(|number| register(number, width));
                    let known = [
                        equal(x.clone(), constant(a, width)),
                        equal(constant(b, width), y.clone()),
                    ];
                    let is = |value| {
                        let value = constant(value, result.width);
                        ask(&known, &equal(operation(x.clone(), y.clone()), value)).unwrap()
                    };
                    assert_eq!(is(result.value), Answer::AlwaysTrue);
                    let other = is(result.value ^ 1);
                    let Answer::Counterexample(example) = other else {
                        panic!("{other:?}");
                    };
                    let value = |number| example.registers[&BitWord::new(number, 8)].value;
                    assert_eq!([value(0), value(1)], [a, b]);
                }
            }
        }
    }

    /// These are true for whole numbers, and wrong if results wrap around.
    #[test]
    fn overflow_is_never_forgotten() {
        let [a, b] = [0, 1].map(|number| register(number, 32));
        let [one, two] = [1, 2].map(|value| constant(value, 32));
        let less = unsigned_less_than;
        let is_positive = less(constant(0, 32), b.clone());
        let wrong = [
            // a < a + 1
            less(a.clone(), add(a.clone(), one.clone())),
            // a - 1 < a
            less(sub(a.clone(), one), a.clone()),
            // a <= a + b
            not(less(add(a.clone(), b.clone()), a.clone())),
            // a - b <= a
            not(less(a.clone(), sub(a.clone(), b.clone()))),
            // a <= a * b
            not(less(mul(a.clone(), b.clone()), a.clone())),
            // a * b / b = a
            equal(
                unsigned_divide(mul(a.clone(), b.clone()), b.clone()),
                a.clone(),
            ),
            // (a + b) / 2 >= a / 2
            not(less(
                unsigned_divide(add(a.clone(), b.clone()), two.clone()),
                unsigned_divide(a.clone(), two.clone()),
            )),
            // a * 2 % 2^32 is never the same for two numbers.
            not(equal(
                mul(a.clone(), two.clone()),
                mul(add(a.clone(), constant(1 << 31, 32)), two),
            )),
        ];
        let long = [&a, &b].map(|value| zero_extend(value.clone(), 64));
        let long_sum = add(long[0].clone(), long[1].clone());
        let sum = add(a.clone(), b.clone());
        let wrong = wrong.into_iter().chain([
            // The low 8 bits are the whole number.
            equal(zero_extend(extract(a.clone(), 7, 0), 32), a.clone()),
            // 64 bits need no `mod` for this sum, and 32 do.
            equal(zero_extend(sum.clone(), 64), long_sum.clone()),
        ]);
        for conclusion in wrong {
            let answer = ask(std::slice::from_ref(&is_positive), &conclusion);
            let is_refuted = matches!(answer, Ok(Answer::Counterexample(_)));
            assert!(is_refuted, "{answer:?} for {conclusion:?}");
        }
        let right = [
            equal(sub(add(a.clone(), b.clone()), b.clone()), a.clone()),
            equal(add(sub(a.clone(), b.clone()), b.clone()), a.clone()),
            less(unsigned_remainder(a.clone(), b.clone()), b.clone()),
            not(less(a.clone(), unsigned_divide(a, b))),
            equal(extract(long_sum.clone(), 31, 0), sum),
            not(less(long_sum, long[0].clone())),
        ];
        for conclusion in right {
            let answer = ask(std::slice::from_ref(&is_positive), &conclusion);
            assert_eq!(answer, Ok(Answer::AlwaysTrue), "{conclusion:?}");
        }
    }

    /// The last input for which each claim holds is known exactly. One more makes it
    /// wrong, and nothing else does.
    #[test]
    fn claims_end_where_results_wrap_around() {
        let [a, b] = [0, 1].map(|number| register(number, 32));
        let number = |value| constant(value, 32);
        let below = |value| unsigned_less_than(a.clone(), number(value));
        let less = |a: &Expr, b: &Expr| unsigned_less_than(a.clone(), b.clone());
        let is = |a: &Expr, value| equal(a.clone(), number(value));
        let always = || constant(1, 1);
        let sum = add(a.clone(), b.clone());
        let long = [&a, &b, &sum].map(|value| zero_extend(value.clone(), 64));
        let [long_a, long_b, long_sum] = long;
        for (too_weak, condition, conclusion) in [
            // a < a + 2^31
            (
                below((1 << 31) + 1),
                below(1 << 31),
                less(&a, &add(a.clone(), number(1 << 31))),
            ),
            // a - 100 < a
            (
                not(below(99)),
                not(below(100)),
                less(&sub(a.clone(), number(100)), &a),
            ),
            // a * 3 / 3 = a
            (
                below(0x5555_5557),
                below(0x5555_5556),
                equal(
                    unsigned_divide(mul(a.clone(), number(3)), number(3)),
                    a.clone(),
                ),
            ),
            // a / b <= a and a % b < b, but not for a divisor of 0.
            (
                always(),
                not(is(&b, 0)),
                not(less(&a, &unsigned_divide(a.clone(), b.clone()))),
            ),
            (
                always(),
                not(is(&b, 0)),
                less(&unsigned_remainder(a.clone(), b.clone()), &b),
            ),
            // All ones are the largest number here, and not -1. So the smallest signed
            // number divided by them is 0.
            (
                always(),
                below(u32::MAX.into()),
                is(&unsigned_divide(a.clone(), number(u32::MAX.into())), 0),
            ),
            // The numbers from 2^31 on are not negative.
            (
                below((1 << 31) + 1),
                below(1 << 31),
                less(&a, &number(1 << 31)),
            ),
            // Only the low 8 bits
            (
                below(257),
                below(256),
                equal(zero_extend(extract(a.clone(), 7, 0), 32), a.clone()),
            ),
            // The sum with 32 bits is the one with 64.
            (
                always(),
                not(less(&sum, &a)),
                equal(long_sum, add(long_a, long_b)),
            ),
            // Conditions
            (
                always(),
                not(equal(a.clone(), b.clone())),
                or_expr(less(&a, &b), less(&b, &a)),
            ),
            (
                always(),
                equal(a.clone(), b.clone()),
                and_expr(not_expr(less(&a, &b)), not_expr(less(&b, &a))),
            ),
        ] {
            let answer = ask(&[condition], &conclusion);
            assert_eq!(answer, Ok(Answer::AlwaysTrue), "{conclusion:?}");
            let answer = ask(&[too_weak], &conclusion);
            let is_refuted = matches!(answer, Ok(Answer::Counterexample(_)));
            assert!(is_refuted, "{answer:?} for {conclusion:?}");
        }
    }

    /// An expression with one or two bits, over two registers and a definition with
    /// two bits.
    fn random_expr(random: &mut StdRng, width: u16, depth: u32) -> Expr {
        if width == 2 && depth == 0 {
            return match random.random_range(0..5) {
                4 => constant(random.random_range(0..4), 2),
                2..4 => Definition::read(name(0), 2),
                number => register(number, 2),
            };
        }
        if width == 1 && (depth == 0 || random.random_range(0..6) == 0) {
            return extract(random_expr(random, 2, depth.saturating_sub(1)), 0, 0);
        }
        if width == 2 && random.random_range(0..6) == 0 {
            return zero_extend(random_expr(random, 1, depth - 1), 2);
        }
        let (operations, inner) = match width {
            2 => (&OPERATIONS[..5], 2),
            // Conditions can be joined, or compared again.
            _ if depth > 1 && random.random() => match random.random() {
                true => (&LOGIC[..], 1),
                false => (&OPERATIONS[5..], 1),
            },
            _ => (&OPERATIONS[5..], 2),
        };
        let operation = operations.choose(random).unwrap();
        let [a, b] = [0, 1].map(|_| random_expr(random, inner, depth - 1));
        operation(a, b)
    }

    /// Compares random claims with what the evaluator says about every state.
    #[test]
    fn random_claims() {
        let mut random = StdRng::seed_from_u64(3);
        let mut counts = [0; 3];
        for _ in 0..1000 {
            let value = random_expr(&mut random, 2, 1);
            if format!("{value:?}").contains("width: 16") {
                continue; // It would use its own name.
            }
            let definitions = [Definition {
                name: name(0),
                value,
            }];
            // Some fix a register, or else nearly every conclusion is wrong.
            let assumptions = (0..random.random_range(0..4)).map(|_| match random.random() {
                true => random_expr(&mut random, 1, 2),
                false => equal(
                    register(random.random_range(0..2), 2),
                    constant(random.random_range(0..4), 2),
                ),
            });
            let assumptions: Vec<_> = assumptions.collect();
            let conclusion = random_expr(&mut random, 1, 3);

            let states = (0..16).map(|bits| {
                let registers = [(0, bits & 3), (1, bits >> 2)];
                let registers = registers
                    .map(|(number, value)| (BitWord::new(number, 8), BitWord::new(value, 2)));
                Example {
                    registers: registers.into(),
                    ..Example::default()
                }
            });
            let is_true = |expr: &Expr, state: &Example| {
                let state = Defined::new(state, &definitions, ORDER).unwrap();
                evaluate_with_endianness(expr, &state, ORDER) == Ok(BitWord::bool(true))
            };
            let possible = states.filter(|s| assumptions.iter().all(|expr| is_true(expr, s)));
            let results: Vec<_> = possible.map(|state| is_true(&conclusion, &state)).collect();

            let answer = check(&claim(&definitions, &assumptions, &conclusion), LIMIT);
            let (index, is_right) = match answer {
                Ok(Answer::AlwaysTrue) => (0, !results.is_empty() && !results.contains(&false)),
                // `check` has replayed the example.
                Ok(Answer::Counterexample(_)) => (1, results.contains(&false)),
                Ok(Answer::Contradiction) => (2, results.is_empty()),
                _ => panic!("{answer:?}"),
            };
            assert!(
                is_right,
                "{answer:?}: {definitions:?} {assumptions:?} {conclusion:?}"
            );
            counts[index] += 1;
        }
        assert!(counts.iter().all(|count| *count > 20), "{counts:?}");
    }

    /// Every operation that has no translation, wherever it is.
    #[test]
    fn unknown_operations_are_refused() {
        let [a, b] = [0, 1].map(|number| register(number, 8));
        let bit = || equal(register(2, 8), constant(0, 8));
        let binary: [(&str, Operation); 8] = [
            ("And", and_expr),
            ("Or", or_expr),
            ("Xor", xor_expr),
            ("ShiftLeft", shift_left),
            ("LogicalShiftRight", logical_shift_right),
            ("ArithmeticShiftRight", arithmetic_shift_right),
            ("RotateRight", rotate_right),
            ("SignedLessThan", signed_less_than),
        ];
        let binary = binary.map(|(name, operation)| (name, operation(a.clone(), b.clone())));
        let flags: [(&str, fn(Expr, Expr, Expr, u16) -> Expr); 4] = [
            ("AddCarryOut", add_carry_out),
            ("AddOverflow", add_overflow),
            ("SubCarryOut", sub_carry_out),
            ("SubOverflow", sub_overflow),
        ];
        let flags = flags.map(|(name, flag)| (name, flag(a.clone(), b.clone(), bit(), 8)));
        let others = [
            ("Not", not_expr(a.clone())),
            ("Xor", xor_expr(bit(), bit())),
            ("Extract from bit 1", extract(a.clone(), 7, 1)),
            ("Extract from bit 4", extract(a.clone(), 4, 4)),
            ("Concat", concat([a.clone(), b.clone()])),
            ("SignExtend", sign_extend(a.clone(), 16)),
            ("CountOnes", Expr::CountOnes(a.clone().into())),
            ("Select", select(bit(), a.clone(), b.clone())),
            ("ReadMemory", read_memory(a.clone(), 8)),
            ("ReadRegister", read_register(a.clone(), 8)),
            ("Operand", read_fixed_register(Register(1), 8, 8)),
            // The smallest number by -1, and shifts by the width and more. Constants do
            // not make them known.
            (
                "Select",
                riscv_signed_divide(constant(0x80, 8), constant(0xff, 8), 8),
            ),
            (
                "Select",
                riscv_signed_remainder(constant(0x80, 8), constant(0xff, 8), 8),
            ),
            ("ShiftLeft", shift_left(a.clone(), constant(8, 8))),
            (
                "LogicalShiftRight",
                logical_shift_right(a.clone(), constant(9, 8)),
            ),
            (
                "ArithmeticShiftRight",
                arithmetic_shift_right(a.clone(), constant(0xff, 8)),
            ),
        ];
        for (operation, expr) in binary.into_iter().chain(flags).chain(others) {
            // Its value does not matter for any of these claims.
            let same = equal(expr.clone(), expr.clone());
            let definition = Definition {
                name: name(0),
                value: expr,
            };
            let holds = equal(a.clone(), a.clone());
            for answer in [
                ask(&[], &same),
                ask(std::slice::from_ref(&same), &holds),
                check(&claim(&[definition], &[], &holds), LIMIT),
            ] {
                let Err(Refusal::Operation(actual)) = &answer else {
                    panic!("{operation}: {answer:?}");
                };
                assert!(
                    actual.starts_with(operation) || operation == "Operand",
                    "{actual}"
                );
            }
        }
    }

    #[test]
    fn claims_without_a_meaning_are_errors() {
        let holds = equal(constant(0, 8), constant(0, 8));
        let define = |number, value| Definition {
            name: name(number),
            value,
        };
        let read = |number| Definition::read(name(number), 8);
        let is_zero = |value| equal(value, constant(0, 8));
        let wide = register(0, 16);
        let a_byte = register(0, 8);
        let cases = [
            // Operands or a condition with a wrong width
            (vec![], add(register(0, 8), register(1, 9))),
            (vec![], equal(register(0, 9), register(1, 8))),
            (vec![], equal(register(0, 8), register(1, 9))),
            (vec![], register(0, 8)),
            (vec![define(0, constant(0, 0))], holds.clone()),
            (vec![define(0, register(0, 129))], holds.clone()),
            (vec![], is_zero(extract(register(0, 7), 7, 0))),
            (vec![], is_zero(zero_extend(register(0, 9), 8))),
            (vec![define(0, zero_extend(a_byte, 129))], holds.clone()),
            // One register with two widths
            (vec![define(0, wide.clone())], is_zero(register(0, 8))),
            (vec![define(0, constant(0, 9))], is_zero(read(0))),
            // The operands have the same width, so only the read itself shows it.
            (vec![define(0, wide)], equal(register(0, 8), register(0, 8))),
            // Two definitions, and one that is used too early
            (
                vec![define(0, constant(0, 8)), define(0, constant(1, 8))],
                holds.clone(),
            ),
            (vec![define(0, read(0))], holds.clone()),
            (vec![define(1, read(0)), define(0, constant(0, 8))], holds),
        ];
        for (definitions, conclusion) in cases {
            let answer = check(&claim(&definitions, &[], &conclusion), LIMIT);
            let is_error = matches!(answer, Err(Refusal::Error(ClaimError::Ambiguous(_))));
            assert!(is_error, "{answer:?} for {definitions:?} {conclusion:?}");
        }
        // The same definition twice is fine.
        let definitions = [define(0, register(0, 8)), define(0, register(0, 8))];
        let conclusion = equal(read(0), register(0, 8));
        let answer = check(&claim(&definitions, &[], &conclusion), LIMIT);
        assert_eq!(answer, Ok(Answer::AlwaysTrue));
    }

    /// Neither is a proof.
    #[test]
    fn contradictions_and_time_limits() {
        let a = register(0, 32);
        let is = |value| equal(a.clone(), constant(value, 32));
        assert_eq!(ask(&[is(1), is(2)], &is(1)), Ok(Answer::Contradiction));
        // Only the range of a register says this.
        let zero = constant(0, 32);
        let answer = ask(&[unsigned_less_than(a.clone(), zero)], &is(1));
        assert_eq!(answer, Ok(Answer::Contradiction));

        let holds = is(1);
        let answer = check(&claim(&[], &[], &holds), Duration::ZERO);
        let reason = Reason::TimeLimit(Duration::ZERO);
        assert_eq!(answer, Ok(Answer::Unknown(Unknown::Conclusion(reason))));
        assert!(check(&claim(&[], &[], &holds), Duration::MAX).is_ok());

        // Only two large prime factors make these assumptions true.
        let [a, b] = [0, 1].map(|number| register(number, 64));
        let product = constant(2_147_483_647 * 2_147_483_629, 64);
        let mut assumptions = vec![equal(mul(a.clone(), b.clone()), product)];
        for factor in [a.clone(), b] {
            assumptions.push(unsigned_less_than(constant(1, 64), factor.clone()));
            assumptions.push(unsigned_less_than(factor, constant(1 << 32, 64)));
        }
        let limit = Duration::from_secs(1);
        let answer = check(&claim(&[], &assumptions, &equal(a.clone(), a)), limit);
        let reason = Reason::TimeLimit(limit);
        assert_eq!(answer, Ok(Answer::Unknown(Unknown::Assumptions(reason))));
    }
}
