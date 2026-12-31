//! What the number in an instruction can be.
use isa_spec::syntax::{OperandKind, ResolvedOperand};
use rules::number::{Number, NumberOperator};

/// A number that an instruction gets from a constant of the pattern.
pub struct Template {
    pub number: Number,
    /// What must be true for the constant, because the number does not have all
    /// of it.
    pub condition: Option<Number>,
    inverse: Inverse,
}

/// How to find a constant that gives a number.
#[derive(Clone, Copy)]
enum Inverse {
    /// The constant is `factor * number + summand`.
    Linear { factor: i64, summand: i64 },
    /// Any bits above the lowest five are possible.
    Modulo32,
    /// The number above this many lower bits.
    High { bits: u32, low: u32 },
}

impl Template {
    /// A constant for which the instruction gets this number. `noise` chooses one
    /// if there are several.
    pub fn constant_for(&self, number: i64, noise: u32) -> u32 {
        match self.inverse {
            Inverse::Linear { factor, summand } => {
                number.wrapping_mul(factor).wrapping_add(summand) as u32
            }
            Inverse::Modulo32 => (number as u32 & 31) | noise << 5,
            Inverse::High { bits, low } => (number as u32) << bits | low,
        }
    }
}

/// Every way to calculate an operand from a constant. None of them is for one
/// ISA: which of them fit an operand and give the right result is tried out.
pub fn templates(constant: &str, operand: &ResolvedOperand) -> Vec<Template> {
    let c = || Box::new(Number::Constant(constant.into()));
    let literal = |value| Box::new(Number::Literal(value));
    let binary = |operator, a, b| Number::Binary(operator, a, b);
    let linear = |number, factor, summand| Template {
        number,
        condition: None,
        inverse: Inverse::Linear { factor, summand },
    };
    let plus_1 = || linear(binary(NumberOperator::Add, c(), literal(1)), 1, -1);
    let minus_1 = || linear(binary(NumberOperator::Subtract, c(), literal(1)), 1, 1);
    // An unsigned comparison is wrong where 32 bits wrap around.
    let not_at = |edge, template| Template {
        condition: Some(binary(NumberOperator::NotEqual, c(), literal(edge))),
        ..template
    };
    let mut all = vec![
        linear(*c(), 1, 0),
        linear(Number::Negate(c()), -1, 0),
        linear(Number::Not(c()), -1, -1),
        // Comparisons with "or equal". The signed ones need no condition.
        plus_1(),
        not_at(-1, plus_1()),
        minus_1(),
        not_at(0, minus_1()),
        // Shifts in the other direction.
        linear(binary(NumberOperator::Subtract, literal(32), c()), -1, 32),
    ];
    // An operand that is the upper part of a number holds no distance but 0.
    let is_named = matches!(operand.operand.kind, OperandKind::Names(_));
    if is_named || (1..32).any(|distance| operand.encode(distance).is_ok()) {
        all.extend([
            Template {
                number: binary(NumberOperator::And, c(), literal(31)),
                condition: None,
                inverse: Inverse::Modulo32,
            },
            Template {
                number: binary(
                    NumberOperator::And,
                    Box::new(Number::Negate(c())),
                    literal(31),
                ),
                condition: None,
                inverse: Inverse::Linear {
                    factor: -1,
                    summand: 0,
                },
            },
        ]);
    }
    // An instruction can put its number into the upper bits of a register, with
    // zeros or ones below.
    let width = operand.bits.len();
    if let OperandKind::Immediate { signed } = operand.operand.kind
        && (8..32).contains(&width)
        // Otherwise the operand's own value has these bits already.
        && operand.operand.low_zeros == 0
    {
        let bits = 32 - width as u32;
        let mask = (1i64 << bits) - 1;
        for low in [0, mask] {
            let part = Box::new(binary(NumberOperator::And, c(), literal(mask)));
            all.push(Template {
                number: Number::Extend {
                    signed,
                    bits: width as u8,
                    number: Box::new(binary(
                        NumberOperator::ShiftRight,
                        c(),
                        literal(bits.into()),
                    )),
                },
                condition: Some(binary(NumberOperator::Equal, part, literal(low))),
                inverse: Inverse::High {
                    bits,
                    low: low as u32,
                },
            });
        }
    }
    all
}

/// More ways to calculate an operand, for one of two instructions: a part of a
/// constant, so that the other instruction can have the rest, or a number from two
/// constants. Also says which of the constants each one uses.
pub fn parts(constants: &[&str], operand: &ResolvedOperand) -> Vec<(Vec<usize>, Number)> {
    let constant = |index: usize| Box::new(Number::Constant(constants[index].into()));
    let literal = |value| Box::new(Number::Literal(value));
    let binary = |operator, a, b| Box::new(Number::Binary(operator, a, b));
    let is_named = matches!(operand.operand.kind, OperandKind::Names(_));
    let is_distance = is_named || (1..32).any(|distance| operand.encode(distance).is_ok());
    let width = operand.bits.len() as u32;
    let zeros = u32::from(operand.operand.low_zeros);
    let mut all = vec![];
    for index in 0..constants.len() {
        let c = || constant(index);
        let mut add = |number: Box<Number>| all.push((vec![index], *number));
        if is_distance {
            add(binary(
                NumberOperator::And,
                Box::new(Number::Not(c())),
                literal(31),
            ));
        }
        let OperandKind::Immediate { signed } = operand.operand.kind else {
            continue;
        };
        if !(6..32).contains(&width) {
            continue;
        }
        let extend = |bits: u32, number| {
            Box::new(Number::Extend {
                signed,
                bits: bits as u8,
                number,
            })
        };
        // The lower bits. If the operand has zeros below, the others.
        add(match zeros {
            0 => extend(width, c()),
            _ => binary(NumberOperator::And, c(), literal(-1 << zeros)),
        });
        // The upper bits, for an instruction that shifts its number. Also one more if
        // the other instruction extends the lower ones with their sign.
        if zeros == 0 {
            let bits = 32 - width;
            let rounded = binary(NumberOperator::Add, c(), literal(1 << (bits - 1)));
            for number in [c(), rounded] {
                let shifted = binary(NumberOperator::ShiftRight, number, literal(bits.into()));
                add(extend(width, shifted));
            }
        }
        // The rest, if the other instruction has the largest or smallest number.
        let raw = match signed {
            true => [(1 << (width - 1)) - 1, 1 << (width - 1)],
            false => [(1 << width) - 1, 0],
        };
        for limit in raw.map(|raw| operand.decode(raw)) {
            let limit = limit.unwrap_or(0);
            if limit != 0 {
                add(binary(NumberOperator::Subtract, c(), literal(limit)));
            }
        }
    }
    if is_distance && let [_, _] = constants {
        let [c, d] = [0, 1].map(|index| move || constant(index));
        let sum = || binary(NumberOperator::Add, c(), d());
        let rest = binary(NumberOperator::Subtract, literal(32), sum());
        let numbers = [
            sum(),
            binary(NumberOperator::And, rest, literal(31)),
            binary(NumberOperator::Subtract, c(), d()),
            binary(NumberOperator::Subtract, d(), c()),
        ];
        all.extend(numbers.map(|number| (vec![0, 1], *number)));
    }
    all
}

/// The condition that all of these are true.
pub fn all_of(conditions: impl Iterator<Item = Number>) -> Option<Number> {
    conditions.reduce(|a, b| Number::Binary(NumberOperator::Both, Box::new(a), Box::new(b)))
}

/// The numbers that names of an operand stand for, with the values of the operand.
/// The names of ARM's distances are such numbers.
pub fn named_numbers<'o>(
    operand: &'o ResolvedOperand,
    prefix: &'o str,
) -> impl Iterator<Item = (i64, i64)> + 'o {
    let names = match &operand.operand.kind {
        OperandKind::Names(names) => &names[..],
        _ => &[],
    };
    names.iter().filter_map(move |(value, name)| {
        let number = name.strip_prefix(prefix)?.parse().ok()?;
        Some(((*value).into(), number))
    })
}

/// Fixed numbers that an operand can hold: all of them if it has few bits, and
/// otherwise those that have one group of ones, and all from -31 to 31, which can be
/// distances or sizes. A negative distance can mean the other direction.
pub fn literals(operand: &ResolvedOperand) -> Vec<i64> {
    let bits = operand.bits.len();
    if bits <= 5 || matches!(operand.operand.kind, OperandKind::Names(_)) {
        let raw = 0..1u64 << bits;
        return raw.filter_map(|raw| operand.decode(raw).ok()).collect();
    }
    let powers = (0..32).map(|bit| 1i64 << bit);
    let mut all: Vec<_> = powers
        .flat_map(|power| [power, power - 1, !power, -power])
        .chain(-31..=31)
        .chain([32, 0xffff_ffff])
        .filter(|value| operand.encode(*value).is_ok())
        .collect();
    all.sort_unstable();
    all.dedup();
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use rules::number::Constants;

    /// Leaving one out makes no found rule wrong, only missing.
    #[test]
    fn makes_these_numbers() {
        let machine = toy_isas::toymin::machine();
        let syntax = machine.syntax.resolve(&machine.isa).unwrap();
        let form = syntax.forms.iter().find(|form| form.form.name == "LUI");
        let templates = templates("c", &form.unwrap().operands[1]);
        let constants = Constants::from([("c".into(), 0x5_0027)]);
        let numbers = templates
            .iter()
            .map(|t| t.number.evaluate(&constants).unwrap());
        let c = 0x5_0027;
        let expected = [
            c,
            -c,
            -c - 1,
            c + 1,
            c + 1,
            c - 1,
            c - 1,
            32 - c,
            7,
            25,
            5,
            5,
        ];
        assert_eq!(numbers.collect::<Vec<_>>(), expected);

        // Unsigned comparisons are right with these, and signed ones without.
        let holds = |constant| {
            let constants = Constants::from([("c".into(), constant)]);
            let sums = templates[3..7].iter().map(|t| t.condition.as_ref());
            let hold = sums.map(|c| c.is_none_or(|c| c.evaluate(&constants) == Ok(1)));
            hold.collect::<Vec<_>>()
        };
        assert_eq!(holds(-1), [true, false, true, true]);
        assert_eq!(holds(0), [true, true, true, false]);
        assert_eq!(holds(1), [true; 4]);
    }

    /// Otherwise the samples of a template would never meet its operand.
    #[test]
    fn inverses() {
        let machine = toy_isas::toymin::machine();
        let syntax = machine.syntax.resolve(&machine.isa).unwrap();
        let form = syntax.forms.iter().find(|form| form.form.name == "LUI");
        let operand = &form.unwrap().operands[1];
        let templates = templates("c", operand);
        assert_eq!(templates.len(), 12);
        for template in templates {
            for number in [0, 1, 7, 31] {
                let constant = template.constant_for(number, 0x123_4567);
                let constants = Constants::from([("c".into(), (constant as i32).into())]);
                let evaluate = |number: &Number| number.evaluate(&constants).unwrap();
                assert_eq!(evaluate(&template.number), number, "{:?}", template.number);
                // The only exception: `c + 1` is 0 for the constant that is left out.
                let is_left_out = |condition: &Number| {
                    let is_edge = matches!(condition, Number::Binary(NumberOperator::NotEqual, ..));
                    is_edge && constant == u32::MAX
                };
                let holds = |c: &Number| evaluate(c) == i64::from(!is_left_out(c));
                assert!(template.condition.iter().all(holds));
            }
        }
    }

    /// A field with many bits gets every small number, none of them twice, and only those
    /// that it can hold.
    #[test]
    fn small_fixed_numbers() {
        for (machine, name, index) in [
            (toy_isas::toymin::machine(), "ADDI", 2),
            (toy_isas::toymin::machine(), "ANDI", 2),
        ] {
            let syntax = machine.syntax.resolve(&machine.isa).unwrap();
            let form = syntax.forms.iter().find(|form| form.form.name == name);
            let operand = &form.unwrap().operands[index];
            assert!(operand.bits.len() > 5);
            let all = literals(operand);
            assert!(all.is_sorted_by(|a, b| a < b), "{name}: {all:?}");
            let small = all.iter().filter(|value| value.abs() < 32);
            let holds = (-31..32).filter(|value| operand.encode(*value).is_ok());
            assert!(small.copied().eq(holds), "{name}: {all:?}");
        }
    }

    /// An instruction can have two numbers with a condition each.
    #[test]
    fn joins_conditions() {
        let is_not = |value: i64| {
            let [c, value] = [Number::Constant("c".into()), Number::Literal(value)].map(Box::new);
            Number::Binary(NumberOperator::NotEqual, c, value)
        };
        let joined = all_of([is_not(1), is_not(2)].into_iter()).unwrap();
        let holds = |c| joined.evaluate(&Constants::from([("c".into(), c)]));
        assert_eq!([1, 2, 3].map(holds), [Ok(0), Ok(0), Ok(1)]);
        assert_eq!(all_of([].into_iter()), None);
    }
}
