//! Random calculations in the rule language.
use rand::{RngExt, rngs::StdRng};
use rules::number::{Number, NumberOperator};

pub const OPERATORS: [NumberOperator; 16] = {
    use NumberOperator::*;
    [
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
    ]
};

pub fn binary(operator: NumberOperator, a: Number, b: Number) -> Number {
    Number::Binary(operator, Box::new(a), Box::new(b))
}

pub fn random_number(rng: &mut StdRng, depth: usize, names: &[&str]) -> Number {
    let small = [0, 1, -1, 3, 31, 63, 64, 1 << 40];
    let number = |rng: &mut _| Box::new(random_number(rng, depth - 1, names));
    match rng.random_range(0..8) {
        _ if depth == 0 => match rng.random_range(0..=names.len()) {
            index if index == names.len() => {
                Number::Literal(small[rng.random_range(0..small.len())])
            }
            index => Number::Constant(names[index].into()),
        },
        0 => Number::Negate(number(rng)),
        1 => Number::Not(number(rng)),
        2 => Number::Extend {
            signed: rng.random(),
            bits: rng.random_range(1..=64),
            number: number(rng),
        },
        _ => {
            let operator = OPERATORS[rng.random_range(0..OPERATORS.len())];
            binary(
                operator,
                random_number(rng, depth - 1, names),
                random_number(rng, depth - 1, names),
            )
        }
    }
}
