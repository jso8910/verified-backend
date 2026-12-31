//! Calculations with a rule's constants.
use std::collections::{BTreeMap, BTreeSet};

use isa_spec::instruction_semantics::{
    Expr, add, and_expr, arithmetic_shift_right, bool_const, constant, equal, extract, mul,
    not_expr, or_expr, shift_left, sign_extend, signed_less_than, sub, unsigned_less_than,
    xor_expr, zero_extend,
};
use model::conditions::{both, either, negate};

/// A calculation in 64 bits, where a constant of the program is sign-extended
/// from 32.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Number {
    Literal(i64),
    /// A constant that the pattern binds.
    Constant(String),
    Negate(Box<Number>),
    Not(Box<Number>),
    Binary(NumberOperator, Box<Number>, Box<Number>),
    /// The low bits, extended with the highest of them or with zeros.
    Extend {
        signed: bool,
        bits: u8,
        number: Box<Number>,
    },
}

/// As in C, with 1 for true. `>>` keeps the sign.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NumberOperator {
    Add,
    Subtract,
    Multiply,
    And,
    Or,
    Xor,
    ShiftLeft,
    ShiftRight,
    Equal,
    NotEqual,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
    Both,
    Either,
}

/// Operators by precedence, from the loosest. Unlike in C, `&`, `|` and `^` bind
/// more tightly than comparisons.
pub(crate) const PRECEDENCE: [&[(&str, NumberOperator)]; 8] = {
    use NumberOperator::*;
    [
        &[("||", Either)],
        &[("&&", Both)],
        &[
            ("==", Equal),
            ("!=", NotEqual),
            ("<=", LessEqual),
            (">=", GreaterEqual),
            ("<", Less),
            (">", Greater),
        ],
        &[("|", Or), ("^", Xor)],
        &[("&", And)],
        &[("<<", ShiftLeft), (">>", ShiftRight)],
        &[("+", Add), ("-", Subtract)],
        &[("*", Multiply)],
    ]
};

/// Values of a rule's constants, by name.
pub type Constants = BTreeMap<String, i64>;

/// An unknown value for each constant of a rule, by name. Each has 32 bits, as
/// in the program.
pub type Unknowns = BTreeMap<String, Expr>;

/// The result of a calculation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Calculated {
    /// Whether no shift goes by a distance outside `0..64`. Where this is 0,
    /// [`Number::evaluate`] fails, and `value` means nothing.
    pub is_valid: Expr,
    /// 64 bits.
    pub value: Expr,
}

/// A number as a 64-bit constant.
pub(crate) fn literal(number: i64) -> Expr {
    constant((number as u64).into(), 64)
}

impl Number {
    /// Fails on a shift by a distance outside `0..64`.
    pub fn evaluate(&self, constants: &Constants) -> Result<i64, String> {
        Ok(match self {
            Self::Literal(value) => *value,
            // The parser only accepts names that the pattern binds.
            Self::Constant(name) => constants[name],
            Self::Negate(number) => number.evaluate(constants)?.wrapping_neg(),
            Self::Not(number) => !number.evaluate(constants)?,
            Self::Binary(operator, a, b) => {
                operator.apply(a.evaluate(constants)?, b.evaluate(constants)?)?
            }
            Self::Extend {
                signed,
                bits,
                number,
            } => {
                let unused = 64 - u32::from(*bits);
                let top = number.evaluate(constants)? << unused;
                match signed {
                    true => top >> unused,
                    false => (top as u64 >> unused) as i64,
                }
            }
        })
    }

    /// Whether it depends on a constant of the program.
    pub fn has_constants(&self) -> bool {
        !self.constants().is_empty()
    }

    /// How many operations it has.
    pub(crate) fn operations(&self) -> usize {
        match self {
            Self::Literal(_) | Self::Constant(_) => 0,
            Self::Negate(number) | Self::Not(number) | Self::Extend { number, .. } => {
                1 + number.operations()
            }
            Self::Binary(_, a, b) => 1 + a.operations() + b.operations(),
        }
    }

    /// The names of its constants.
    pub(crate) fn constants(&self) -> BTreeSet<&str> {
        match self {
            Self::Literal(_) => BTreeSet::new(),
            Self::Constant(name) => BTreeSet::from([&**name]),
            Self::Negate(number) | Self::Not(number) | Self::Extend { number, .. } => {
                number.constants()
            }
            Self::Binary(_, a, b) => a.constants().into_iter().chain(b.constants()).collect(),
        }
    }

    /// Calls `found` with each number that is written here, and with the value of
    /// each part that depends on no constant, such as `1 << 12`.
    pub(crate) fn visit_known(&self, found: &mut impl FnMut(i64)) {
        if !self.has_constants()
            && let Ok(value) = self.evaluate(&Constants::new())
        {
            found(value);
        }
        match self {
            Self::Literal(_) | Self::Constant(_) => {}
            Self::Negate(number) | Self::Not(number) | Self::Extend { number, .. } => {
                number.visit_known(found);
            }
            Self::Binary(_, a, b) => {
                a.visit_known(found);
                b.visit_known(found);
            }
        }
    }

    /// Puts a number in the place of each constant. Each must be the value of a
    /// signed 32-bit number, like the constants of a program.
    pub(crate) fn substitute(&self, numbers: &BTreeMap<String, Number>) -> Self {
        let inside = |number: &Self| Box::new(number.substitute(numbers));
        match self {
            Self::Literal(_) => self.clone(),
            Self::Constant(name) => numbers[name].clone(),
            Self::Negate(number) => Self::Negate(inside(number)),
            Self::Not(number) => Self::Not(inside(number)),
            Self::Extend {
                signed,
                bits,
                number,
            } => Self::Extend {
                signed: *signed,
                bits: *bits,
                number: inside(number),
            },
            Self::Binary(operator, a, b) => Self::Binary(*operator, inside(a), inside(b)),
        }
    }

    /// [`Self::evaluate`] for unknown constants.
    pub fn calculated(&self, constants: &Unknowns) -> Result<Calculated, String> {
        let mut is_valid = bool_const(true);
        let value = self.calculate(constants, &mut is_valid)?;
        Ok(Calculated { is_valid, value })
    }

    /// Its low 32 bits as an operand, for unknown constants, and whether it has a value.
    pub fn operand(&self, constants: &Unknowns) -> Result<Calculated, String> {
        let Calculated { is_valid, value } = self.calculated(constants)?;
        let value = extract(value, 31, 0);
        Ok(Calculated { is_valid, value })
    }

    /// Whether a condition holds, for unknown constants: it has a value, and that is
    /// not 0. `applies` in Rules.cpp uses a rule only then.
    pub fn holds(&self, constants: &Unknowns) -> Result<Expr, String> {
        let Calculated { is_valid, value } = self.calculated(constants)?;
        Ok(both(is_valid, negate(equal(value, literal(0)))))
    }

    /// Adds what the shifts need to `is_valid`.
    fn calculate(&self, constants: &Unknowns, is_valid: &mut Expr) -> Result<Expr, String> {
        Ok(match self {
            Self::Literal(value) => literal(*value),
            Self::Constant(name) => {
                let value = constants.get(name);
                let value = value.ok_or_else(|| format!("no value for the constant `{name}`"))?;
                if value.expr_width() != Some(32) {
                    return Err(format!("the constant `{name}` does not have 32 bits"));
                }
                sign_extend(value.clone(), 64)
            }
            Self::Negate(number) => sub(literal(0), number.calculate(constants, is_valid)?),
            Self::Not(number) => not_expr(number.calculate(constants, is_valid)?),
            Self::Extend {
                signed,
                bits,
                number,
            } => {
                let low = extract(
                    number.calculate(constants, is_valid)?,
                    u16::from(*bits) - 1,
                    0,
                );
                match signed {
                    true => sign_extend(low, 64),
                    false => zero_extend(low, 64),
                }
            }
            Self::Binary(operator, a, b) => {
                let a = a.calculate(constants, is_valid)?;
                let b = b.calculate(constants, is_valid)?;
                if matches!(
                    operator,
                    NumberOperator::ShiftLeft | NumberOperator::ShiftRight
                ) {
                    let is_distance = match b {
                        Expr::Const { value, .. } => bool_const(value < 64),
                        _ => unsigned_less_than(b.clone(), literal(64)),
                    };
                    *is_valid = both(is_valid.clone(), is_distance);
                }
                operator.expression(a, b)
            }
        })
    }
}

impl NumberOperator {
    /// The operator with this text in rule files.
    pub fn named(text: &str) -> Option<Self> {
        let mut all = PRECEDENCE.iter().copied().flatten();
        all.find(|(known, _)| *known == text).map(|(_, o)| *o)
    }

    fn apply(self, a: i64, b: i64) -> Result<i64, String> {
        let distance = || {
            let distance = u32::try_from(b).ok().filter(|b| *b < 64);
            distance.ok_or_else(|| format!("a shift by {b}"))
        };
        Ok(match self {
            Self::Add => a.wrapping_add(b),
            Self::Subtract => a.wrapping_sub(b),
            Self::Multiply => a.wrapping_mul(b),
            Self::And => a & b,
            Self::Or => a | b,
            Self::Xor => a ^ b,
            Self::ShiftLeft => a << distance()?,
            Self::ShiftRight => a >> distance()?,
            Self::Equal => (a == b).into(),
            Self::NotEqual => (a != b).into(),
            Self::Less => (a < b).into(),
            Self::LessEqual => (a <= b).into(),
            Self::Greater => (a > b).into(),
            Self::GreaterEqual => (a >= b).into(),
            Self::Both => (a != 0 && b != 0).into(),
            Self::Either => (a != 0 || b != 0).into(),
        })
    }

    /// [`Self::apply`] for 64-bit expressions.
    fn expression(self, a: Expr, b: Expr) -> Expr {
        let truth = |condition| zero_extend(condition, 64);
        let is_true = |value| negate(equal(value, literal(0)));
        match self {
            Self::Add => add(a, b),
            Self::Subtract => sub(a, b),
            Self::Multiply => mul(a, b),
            Self::And => and_expr(a, b),
            Self::Or => or_expr(a, b),
            Self::Xor => xor_expr(a, b),
            Self::ShiftLeft => shift_left(a, b),
            Self::ShiftRight => arithmetic_shift_right(a, b),
            Self::Equal => truth(equal(a, b)),
            Self::NotEqual => truth(negate(equal(a, b))),
            Self::Less => truth(signed_less_than(a, b)),
            Self::LessEqual => truth(negate(signed_less_than(b, a))),
            Self::Greater => truth(signed_less_than(b, a)),
            Self::GreaterEqual => truth(negate(signed_less_than(a, b))),
            Self::Both => truth(both(is_true(a), is_true(b))),
            Self::Either => truth(either(is_true(a), is_true(b))),
        }
    }
}
