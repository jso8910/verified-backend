#![allow(dead_code)] // Each program uses a part of this.
//! Random calculations with a rule's constants, and rules that contain them.
use model::TargetModel;
use rand::{RngExt, SeedableRng, rngs::StdRng};
use rules::{
    RuleSet,
    number::{Number, NumberOperator},
};

/// The constants of every calculation.
pub const NAMES: [&str; 2] = ["high", "low"];

/// How many rules [`random_rules`] makes.
const RULES: usize = 200;

/// The ISA that they are for. One is enough, because `evaluate` in `Rules.cpp` is the
/// same for all.
pub const ISA: &str = "toymin";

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

pub fn random_number(rng: &mut StdRng, depth: usize) -> Number {
    let small = [0, 1, -1, 3, 31, 63, 64, 1 << 40];
    let number = |rng: &mut _| Box::new(random_number(rng, depth - 1));
    match rng.random_range(0..8) {
        _ if depth == 0 => match rng.random_range(0..3) {
            2 => Number::Literal(small[rng.random_range(0..small.len())]),
            index => Number::Constant(NAMES[index].into()),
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
            Number::Binary(operator, number(rng), number(rng))
        }
    }
}

/// As in a rule file, with all parentheses.
fn text(number: &Number) -> String {
    use NumberOperator::*;
    match number {
        Number::Literal(value) => value.to_string(),
        Number::Constant(name) => name.clone(),
        Number::Negate(number) => format!("(-{})", text(number)),
        Number::Not(number) => format!("(~{})", text(number)),
        Number::Extend {
            signed,
            bits,
            number,
        } => {
            let name = if *signed { "sext" } else { "zext" };
            format!("{name}({}, {bits})", text(number))
        }
        Number::Binary(operator, a, b) => {
            let operator = match operator {
                Add => "+",
                Subtract => "-",
                Multiply => "*",
                And => "&",
                Or => "|",
                Xor => "^",
                ShiftLeft => "<<",
                ShiftRight => ">>",
                Equal => "==",
                NotEqual => "!=",
                Less => "<",
                LessEqual => "<=",
                Greater => ">",
                GreaterEqual => ">=",
                Both => "&&",
                Either => "||",
            };
            format!("({} {operator} {})", text(a), text(b))
        }
    }
}

/// Rules for [`ISA`] with a random calculation as the condition, and all 64 bits of
/// another one in the operands. They calculate nonsense, so their pattern is one that
/// LLVM never makes.
pub fn random_rules(model: &TargetModel) -> String {
    let mut rng = StdRng::seed_from_u64(1);
    let mut all = String::new();
    let mut count = 0;
    while count < RULES {
        let mut calculation = || {
            let depth = rng.random_range(1..4);
            text(&random_number(&mut rng, depth))
        };
        let [condition, number] = [calculation(), calculation()];
        let part = |low: u8, input: &str, output: &str| {
            format!("  ORI rd={output} ra={input} imm=zext({number} >> {low}, 16)\n")
        };
        let rule = format!(
            "\nselect random_calculation_{count}\n  \
             (abds (abds $a #high) #low)\n  if {condition}\n{}{}{}{}",
            part(0, "$a", "$t"),
            part(16, "$t", "$u"),
            part(32, "$u", "$v"),
            part(48, "$v", "$dst"),
        );
        // A calculation without constants can have no value, which is refused.
        if RuleSet::parse(model, &rule).is_ok() {
            all += &rule;
            count += 1;
        }
    }
    all
}
