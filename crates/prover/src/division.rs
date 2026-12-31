//! A fact about division that the solver does not find by itself:
//! `a = (a / b) * b + a % b`, if `b` is not 0.
//!
//! It is proved for 32 bits, and never only trusted. The tests of this file do
//! that for the same expressions that the prover uses.
use isa_spec::instruction_semantics::{
    Expr, add, constant, equal, mul, riscv_signed_divide, riscv_signed_remainder, unsigned_divide,
    unsigned_less_than, unsigned_remainder,
};
use rules::operation::{Binary, Operation};

use crate::question::implies;

/// The statement is true whenever the condition is.
pub struct Fact {
    condition: Expr,
    statement: Expr,
}

impl Fact {
    /// Is true in every state.
    pub fn always(self) -> Expr {
        implies(&self.condition, self.statement)
    }
}

/// The fact about an operation with these operands, if it is a division or a
/// remainder.
pub fn fact(operation: Operation, operands: &[Expr]) -> Option<Fact> {
    let Operation::Binary(operation) = operation else {
        return None;
    };
    let [a, b] = [0, 1].map(|index| operands[index].clone());
    match operation {
        Binary::DivUnsigned | Binary::RemUnsigned => Some(unsigned(a, b)),
        Binary::DivSigned | Binary::RemSigned => Some(signed(a, b)),
        _ => None,
    }
}

/// The fact with this name in [`rules::steps::BUILT_IN`], for two values with 32 bits.
pub fn named(name: &str, values: &[Expr]) -> Option<Fact> {
    let [a, b] = values else {
        return None;
    };
    match name {
        "divide-unsigned" => Some(unsigned(a.clone(), b.clone())),
        "divide-signed" => Some(signed(a.clone(), b.clone())),
        _ => None,
    }
}

fn unsigned(a: Expr, b: Expr) -> Fact {
    let quotient = unsigned_divide(a.clone(), b.clone());
    let remainder = unsigned_remainder(a.clone(), b.clone());
    about(a, b, quotient, remainder)
}

fn signed(a: Expr, b: Expr) -> Fact {
    let quotient = riscv_signed_divide(a.clone(), b.clone(), 32);
    let remainder = riscv_signed_remainder(a.clone(), b.clone(), 32);
    about(a, b, quotient, remainder)
}

/// The only place with the formula.
fn about(a: Expr, b: Expr, quotient: Expr, remainder: Expr) -> Fact {
    Fact {
        condition: unsigned_less_than(constant(0, 32), b.clone()),
        statement: equal(a, add(mul(quotient, b), remainder)),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use isa_spec::{
        claim::{Answer, Claim},
        instruction_semantics::{extract, read_register, select, sub},
        machine::Endianness,
    };
    use rules::operation::OPERATIONS;

    use super::*;
    use crate::whole;

    /// Each proof takes well below a second.
    const LIMIT: Duration = Duration::from_secs(20);

    fn unknown(number: u128) -> Expr {
        read_register(constant(number, 5), 32)
    }

    fn claim<'c>(assumptions: &'c [Expr], conclusion: &'c Expr) -> Claim<'c> {
        Claim {
            definitions: &[],
            assumptions,
            conclusion,
            data_endianness: Endianness::Little,
        }
    }

    /// The unsigned fact, for all 32-bit numbers, with whole numbers.
    fn with_whole_numbers(
        Fact {
            condition,
            statement,
        }: Fact,
    ) -> Answer {
        whole::check(&claim(&[condition], &statement), LIMIT).unwrap()
    }

    /// The signed fact, for all 32-bit numbers, with bits. The unsigned quotient
    /// and remainder in it are unknown, except for the unsigned fact about them.
    /// There is one answer for each combination of signs.
    fn from_the_unsigned_one(fact: Fact) -> [Answer; 4] {
        let [a, b, quotient, remainder] = [0, 1, 2, 3].map(unknown);
        let mut divided = vec![];
        let mut replace = |expr| without_division(expr, &quotient, &remainder, &mut divided);
        let conclusion = replace(fact.always());
        let (x, y) = divided.first().cloned().expect("it is about a division");
        assert!(divided.iter().all(|both| *both == (x.clone(), y.clone())));
        let mut replace = |expr| without_division(expr, &quotient, &remainder, &mut divided);
        let known = replace(unsigned(x, y).always());
        [(0, 0), (0, 1), (1, 0), (1, 1)].map(|signs| {
            let has_sign =
                |value: &Expr, sign| equal(extract(value.clone(), 31, 31), constant(sign, 1));
            let assumptions = [known.clone(), has_sign(&a, signs.0), has_sign(&b, signs.1)];
            claim(&assumptions, &conclusion).check(LIMIT).unwrap()
        })
    }

    /// Puts names in place of unsigned quotients and remainders, and lists what is
    /// divided.
    fn without_division(
        expr: Expr,
        quotient: &Expr,
        remainder: &Expr,
        divided: &mut Vec<(Expr, Expr)>,
    ) -> Expr {
        let name = match &expr {
            Expr::UnsignedDivide(..) => quotient,
            Expr::UnsignedRemainder(..) => remainder,
            _ => {
                return expr
                    .map_children(|child| without_division(child, quotient, remainder, divided));
            }
        };
        if let Expr::UnsignedDivide(a, b) | Expr::UnsignedRemainder(a, b) = expr {
            divided.push((*a, *b));
        }
        name.clone()
    }

    #[test]
    fn the_facts_are_proved() {
        let [a, b] = [0, 1].map(unknown);
        let answer = with_whole_numbers(unsigned(a.clone(), b.clone()));
        assert_eq!(answer, Answer::AlwaysTrue);
        let answers = from_the_unsigned_one(signed(a, b));
        assert_eq!(answers, [const { Answer::AlwaysTrue }; 4]);
    }

    /// The same proofs find an example for each wrong fact.
    #[test]
    fn wrong_facts_are_not_proved() {
        let [a, b] = [0, 1].map(unknown);
        let both = |calculate: fn(Expr, Expr) -> Expr| calculate(a.clone(), b.clone());
        let swapped = |calculate: fn(Expr, Expr) -> Expr| calculate(b.clone(), a.clone());
        let one = || constant(1, 32);
        let (quotient, remainder) = (both(unsigned_divide), both(unsigned_remainder));
        for (quotient, remainder) in [
            (quotient.clone(), quotient.clone()),
            (remainder.clone(), remainder.clone()),
            (add(quotient.clone(), one()), remainder.clone()),
            (quotient.clone(), sub(remainder.clone(), one())),
            (swapped(unsigned_divide), remainder),
            (quotient, swapped(unsigned_remainder)),
        ] {
            let wrong = about(a.clone(), b.clone(), quotient, remainder);
            let answer = with_whole_numbers(wrong);
            assert!(matches!(answer, Answer::Counterexample(_)), "{answer:?}");
        }

        let divide = |a: &Expr, b: &Expr| riscv_signed_divide(a.clone(), b.clone(), 32);
        let remain = |a: &Expr, b: &Expr| riscv_signed_remainder(a.clone(), b.clone(), 32);
        let minus = |value| sub(constant(0, 32), value);
        for (quotient, remainder, wrong) in [
            // The remainder has the sign of the divisor. Only the signs of both tell
            // the difference.
            (
                divide(&a, &b),
                select(
                    equal(extract(a.clone(), 31, 31), extract(b.clone(), 31, 31)),
                    remain(&a, &b),
                    minus(remain(&a, &b)),
                ),
                [false, true, true, false],
            ),
            // Unsigned quotient and remainder of the magnitudes.
            (minus(divide(&a, &b)), remain(&a, &b), [true; 4]),
            (divide(&a, &b), minus(remain(&a, &b)), [true; 4]),
        ] {
            let answers = from_the_unsigned_one(about(a.clone(), b.clone(), quotient, remainder));
            let refuted = answers.map(|answer| matches!(answer, Answer::Counterexample(_)));
            assert_eq!(refuted, wrong);
        }
    }

    /// Nothing is said about a division by 0.
    #[test]
    fn the_divisor_is_not_zero() {
        let [a, b] = [0, 1].map(unknown);
        for fact in [unsigned(a.clone(), b.clone()), signed(a, b.clone())] {
            let zero = equal(b.clone(), constant(0, 32));
            let applies = equal(fact.condition, constant(1, 1));
            let is_other = equal(zero, constant(0, 1));
            let same = equal(applies, is_other);
            assert_eq!(
                whole::check(&claim(&[], &same), LIMIT),
                Ok(Answer::AlwaysTrue)
            );
        }
    }

    #[test]
    fn facts_fit_their_operations() {
        let operands = [0, 1, 2].map(unknown);
        let [a, b, _] = operands.clone();
        for (name, operation, _) in OPERATIONS {
            let expected = match name {
                "divu" | "remu" => Some(unsigned(a.clone(), b.clone())),
                "divs" | "rems" => Some(signed(a.clone(), b.clone())),
                _ => None,
            };
            let actual = fact(operation, &operands).map(Fact::always);
            assert_eq!(actual, expected.map(Fact::always), "{name}");
        }
    }
}
