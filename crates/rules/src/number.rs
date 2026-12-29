//! Calculations with a rule's constants.
use std::collections::BTreeMap;

/// A calculation in 64 bits, where a constant of the program is sign-extended
/// from 32.
#[derive(Clone, Debug, PartialEq, Eq)]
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
    pub(crate) fn has_constants(&self) -> bool {
        match self {
            Self::Literal(_) => false,
            Self::Constant(_) => true,
            Self::Negate(number) | Self::Not(number) | Self::Extend { number, .. } => {
                number.has_constants()
            }
            Self::Binary(_, a, b) => a.has_constants() || b.has_constants(),
        }
    }
}

impl NumberOperator {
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
}
