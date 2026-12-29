//! Which numbers an operand can hold, for constants that nobody knows yet.
//!
//! [`operand_value`] answers this for known constants. Here the answer is an
//! expression, so that one question to the solver covers all of them. Both must
//! always agree, and `crates/cli/tests/fits.rs` compares them for every operand
//! of every ISA.
use isa_spec::{
    instruction_semantics::{
        Expr, add, bool_const, concat, constant, equal, extract, mul, or_expr, rotate_right,
        select, sign_extend, signed_less_than, sub, zero_extend,
    },
    syntax::{NEGATIVE_ZERO, OperandKind, ResolvedOperand},
};
use model::{
    TargetModel,
    conditions::{all, any, both, either, negate},
    is_possible,
};

use crate::{
    Operand, Rule,
    number::{Calculated, Constants, Unknowns, literal},
    select::operand_value,
};

/// What an instruction has for an operand that is a number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fitted {
    /// Whether the operand can hold the number. This does not say that the ISA
    /// allows it together with the other operands.
    ///
    /// Where this is 0, `bits` is some other number, and says nothing about the
    /// rule. So whoever uses `bits` must assume or show this.
    pub fits: Expr,
    /// The bits of the operand's fields, as [`ResolvedOperand::encode`] gives them.
    pub bits: Expr,
}

/// [`operand_value`] for unknown constants. Like there, a calculation that fails
/// does not fit. An operand that is not a number is an error.
pub fn fitted(
    model: &TargetModel,
    form: usize,
    operand: usize,
    value: &Operand,
    constants: &Unknowns,
) -> Result<Fitted, String> {
    let resolved = &model.syntax.forms[form].operands[operand];
    let (Operand::Number(number) | Operand::Named(number)) = value else {
        let name = &resolved.operand.name;
        return Err(format!("operand `{name}` is not a number"));
    };
    let width = resolved.bits.len() as u16;
    if !number.has_constants() {
        let known = operand_value(model, form, operand, value, &Constants::new());
        let bits = known.ok().flatten().map(|value| resolved.encode(value));
        let bits = bits.transpose()?;
        return Ok(Fitted {
            fits: bool_const(bits.is_some()),
            bits: constant(bits.unwrap_or(0).into(), width),
        });
    }
    let Calculated { is_valid, value: v } = number.calculated(constants)?;
    if let (Operand::Named(_), OperandKind::Names(names)) = (value, &resolved.operand.kind) {
        let prefix = &model.syntax.syntax.immediate_prefix;
        let numbers = names.iter().filter_map(|(bits, text)| {
            let number: i64 = text.strip_prefix(&**prefix)?.parse().ok()?;
            // Not for a name such as `#+1`, which no number is written as.
            (format!("{prefix}{number}") == *text).then_some((*bits, number))
        });
        let options = numbers.map(|(bits, number)| Fitted {
            fits: equal(v.clone(), literal(number)),
            bits: constant(bits.into(), width),
        });
        return Ok(first(is_valid, options.collect(), width));
    }
    // The number, and its low 32 bits without and with a sign. The first one
    // that the operand can hold counts.
    let low = extract(v.clone(), 31, 0);
    let same = [v, zero_extend(low.clone(), 64), sign_extend(low, 64)];
    let options = same.map(|value| encoded(resolved, value));
    Ok(first(is_valid, options.into(), width))
}

impl Rule {
    /// [`Self::applies`] for unknown constants. Like in the compiler, a rule does
    /// not apply if one of its calculations fails.
    pub fn applicability(&self, model: &TargetModel, constants: &Unknowns) -> Result<Expr, String> {
        let mut conditions = vec![];
        if let Some(condition) = &self.condition {
            let Calculated { is_valid, value } = condition.calculated(constants)?;
            conditions.extend([is_valid, negate(equal(value, literal(0)))]);
        }
        for step in self.steps() {
            let mut known = vec![];
            for (index, operand) in step.operands.iter().enumerate() {
                let is_number = matches!(operand, Operand::Number(_) | Operand::Named(_));
                known.push(if is_number {
                    let fitted = fitted(model, step.form, index, operand, constants)?;
                    conditions.push(fitted.fits);
                    Some(fitted.bits)
                } else {
                    None
                });
            }
            conditions.push(is_possible(&model.syntax.forms[step.form], &known));
        }
        Ok(all(conditions))
    }
}

/// The first one that fits, if the condition holds.
fn first(condition: Expr, options: Vec<Fitted>, width: u16) -> Fitted {
    Fitted {
        fits: both(condition, any(options.iter().map(|one| one.fits.clone()))),
        bits: options
            .into_iter()
            .rev()
            .fold(constant(0, width), |rest, one| {
                select(one.fits, one.bits, rest)
            }),
    }
}

/// [`ResolvedOperand::encode`] for a 64-bit value.
fn encoded(operand: &ResolvedOperand, value: Expr) -> Fitted {
    let width = operand.bits.len() as u16;
    let zeros = u16::from(operand.operand.low_zeros);
    let rest = width - operand.first_width as u16;
    // The fields without their low zeros.
    let fields = |value: &Expr| extract(value.clone(), zeros + width - 1, zeros);
    let with_zeros = |bits: &Expr| match zeros {
        0 => bits.clone(),
        _ => concat([bits.clone(), constant(0, zeros)]),
    };
    let holds = |bits: Expr, meaning: Expr| Fitted {
        fits: equal(meaning, value.clone()),
        bits,
    };
    let unsigned = || {
        let bits = fields(&value);
        let meaning = zero_extend(with_zeros(&bits), 64);
        holds(bits, meaning)
    };
    let signed = |offset: i32| {
        let bits = fields(&sub(value.clone(), literal(offset.into())));
        let meaning = add(sign_extend(with_zeros(&bits), 64), literal(offset.into()));
        holds(bits, meaning)
    };
    match &operand.operand.kind {
        OperandKind::Register
        | OperandKind::RegisterList
        | OperandKind::Immediate { signed: false } => unsigned(),
        OperandKind::Immediate { signed: true } => signed(0),
        OperandKind::PcRelative { offset } => signed(*offset),
        OperandKind::OnesElsewhere => {
            let elsewhere = u128::from(u32::MAX) & !(((1 << width) - 1) << zeros);
            let bits = fields(&value);
            let meaning = zero_extend(with_zeros(&bits), 64);
            holds(bits, or_expr(meaning, constant(elsewhere, 64)))
        }
        OperandKind::SignMagnitude => {
            let is_negative = signed_less_than(value.clone(), literal(0));
            let magnitude = select(
                is_negative.clone(),
                sub(literal(0), value.clone()),
                value.clone(),
            );
            let field = extract(magnitude.clone(), zeros + rest - 1, zeros);
            let is_minus_zero = equal(value.clone(), literal(NEGATIVE_ZERO));
            // Zero has two encodings. A plain 0 is the positive one.
            let fits = equal(zero_extend(with_zeros(&field), 64), magnitude);
            Fitted {
                fits: either(is_minus_zero, fits),
                // The field is 0 for `NEGATIVE_ZERO`, whose low bits are.
                bits: concat([negate(is_negative), field]),
            }
        }
        OperandKind::Rotated { step, signed } => {
            let low = extract(value.clone(), 31, 0);
            let meaning = match signed {
                true => sign_extend(low.clone(), 64),
                false => zero_extend(low.clone(), 64),
            };
            let Fitted { fits, bits } = smallest_rotation(operand, *step, &low);
            Fitted {
                fits: both(fits, equal(meaning, value)),
                bits,
            }
        }
        OperandKind::ExplicitRotation { step } => {
            let Fitted { fits, bits } = unsigned();
            let rotation = zero_extend(extract(bits.clone(), width - 1, rest), 32);
            let rotated = rotate_right(
                zero_extend(extract(bits.clone(), rest - 1, 0), 32),
                mul(rotation, constant((*step).into(), 32)),
            );
            // Its own rotation gives the number, so there is a smallest one.
            let smallest = smallest_rotation(operand, *step, &rotated).bits;
            Fitted {
                fits: both(fits, negate(equal(smallest, bits.clone()))),
                bits,
            }
        }
        OperandKind::Names(names) => {
            let Fitted { fits, bits } = unsigned();
            let names = names.iter();
            let is_named =
                names.map(|(name, _)| equal(bits.clone(), constant((*name).into(), width)));
            Fitted {
                fits: both(fits, any(is_named)),
                bits,
            }
        }
    }
}

/// The fields with the smallest rotation that gives a 32-bit number.
fn smallest_rotation(operand: &ResolvedOperand, step: u8, number: &Expr) -> Fitted {
    let first_width = operand.first_width as u16;
    let rest = operand.bits.len() as u16 - first_width;
    let rotations = (0..1u32 << first_width).map(|rotation| {
        // To the left, which undoes the rotation.
        let distance = (32 - rotation * u32::from(step)) % 32;
        let unrotated = rotate_right(number.clone(), constant(distance.into(), 32));
        Fitted {
            fits: equal(extract(unrotated.clone(), 31, rest), constant(0, 32 - rest)),
            bits: concat([
                constant(rotation.into(), first_width),
                extract(unrotated, rest - 1, 0),
            ]),
        }
    });
    first(bool_const(true), rotations.collect(), first_width + rest)
}
