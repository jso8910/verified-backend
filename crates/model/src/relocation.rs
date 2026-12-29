//! Matches the bits that relocations patch with those of operands.
use isa_abi::elf::{ByteOrder, Formula, Range, Relocation};
use isa_spec::{
    instruction_semantics::{
        Expr, add, concat, constant, extract, sign_extend, signed_less_than, zero_extend,
    },
    syntax::{OperandKind, ResolvedForm},
};

use crate::{
    context::{Context, both, either, negate},
    form::{choose, has_one_value},
    instruction::is_multiple,
};

/// Indexes of the relocations that patch exactly the bits of an operand, and
/// put consecutive bits of the relocated value there in the operand's order.
pub(crate) fn matching(context: &Context, form: &ResolvedForm, operand: usize) -> Vec<usize> {
    // The linker would put another value there, which makes another instruction.
    if has_one_value(form, operand) {
        return vec![];
    }
    let operand = &form.operands[operand];
    // Other kinds do not store a number's bits as they are.
    if !matches!(
        operand.operand.kind,
        OperandKind::Immediate { .. } | OperandKind::PcRelative { .. }
    ) {
        return vec![];
    }
    let bytes = form.pattern.len() / 8;
    let relocations = context.abi.elf.relocations.iter().enumerate();
    relocations
        .filter(|(_, relocation)| {
            let Some(patched) = patched_bits(context, relocation, bytes) else {
                return false;
            };
            let patched = patched.into_iter().map(|(value, bit, _)| (value, bit));
            let mut patched: Vec<_> = patched.collect();
            // In the order of the value's bits.
            patched.sort_unstable();
            let Some(&(lowest, _)) = patched.first() else {
                return false;
            };
            let expected = operand.bits.iter().zip(lowest..);
            // The low bits of an address are no part of a number without them.
            if lowest < usize::from(operand.operand.low_zeros) {
                return false;
            }
            // A label is the whole distance, with nothing cut or rounded.
            let whole = relocation.formula == Formula::PcRelative
                && lowest == usize::from(operand.operand.low_zeros)
                && relocation.patches.iter().all(|p| p.rounding == 0);
            let is_label = matches!(operand.operand.kind, OperandKind::PcRelative { .. });
            patched
                .iter()
                .copied()
                .eq(expected.map(|(&bit, value)| (value, bit)))
                && (whole || !is_label)
        })
        .map(|(index, _)| index)
        .collect()
}

/// What a relocation leaves in an operand for an unknown value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Relocated {
    /// Whether the relocation accepts the value. Otherwise the linker reports an
    /// error, and `bits` means nothing.
    pub fits: Expr,
    /// The raw bits of the operand.
    pub bits: Expr,
}

/// [`Relocation::apply`] for an unknown value of 32 bits, if the relocation is one
/// of those that [`matching`] found for the operand.
///
/// Addresses wrap around, so the value can be a signed or an unsigned number. The
/// linker takes the signed one if both are in range, as `Relocations.h` does.
pub(crate) fn relocated(
    context: &Context,
    form: &ResolvedForm,
    operand: usize,
    relocation: &Relocation,
    value: &Expr,
) -> Relocated {
    let (min, max) = match relocation.range {
        Range::Wrapping => (i64::MIN, i64::MAX),
        Range::Signed(bits) => (-(1 << (bits - 1)), i64::MAX >> (64 - bits)),
        Range::Unsigned(bits) => (0, i64::MAX >> (63 - bits)),
        Range::SignedOrUnsigned(bits) => (-(1 << (bits - 1)), i64::MAX >> (63 - bits)),
    };
    let number = |number: i64| constant((number as u64).into(), 64);
    let in_range = |value: &Expr| {
        both(
            negate(signed_less_than(value.clone(), number(min))),
            negate(signed_less_than(number(max), value.clone())),
        )
    };
    let (signed, unsigned) = (
        sign_extend(value.clone(), 64),
        zero_extend(value.clone(), 64),
    );
    let is_signed = in_range(&signed);
    let fits = both(
        either(is_signed.clone(), in_range(&unsigned)),
        is_multiple(value.clone(), relocation.alignment),
    );
    let number_in_range = choose(is_signed, signed, unsigned);

    let patched = patched_bits(context, relocation, form.pattern.len() / 8);
    let patched = patched.expect("`matching` has checked it");
    let from = form.operands[operand].bits.iter().map(|bit| {
        let found = patched.iter().find(|(_, patched, _)| patched == bit);
        let (value_bit, _, rounding) = found.expect("`matching` has checked it");
        (*value_bit as u16, *rounding)
    });
    // From the lowest bit up: the lowest and highest bit of the value in each run
    // with the same rounding.
    let mut runs: Vec<(u16, u16, i64)> = vec![];
    for (bit, rounding) in from {
        match runs.last_mut() {
            Some((_, high, same)) if *high + 1 == bit && *same == rounding => *high = bit,
            _ => runs.push((bit, bit, rounding)),
        }
    }
    let mut parts = runs.into_iter().rev().map(|(low, high, rounding)| {
        let rounded = match rounding {
            0 => number_in_range.clone(),
            _ => add(number_in_range.clone(), number(rounding)),
        };
        extract(rounded, high, low)
    });
    let bits = match parts.len() {
        1 => parts.next().expect("there is one"),
        _ => concat(parts),
    };
    Relocated { fits, bits }
}

/// A value bit, the instruction bit where it goes, both counted from the least
/// significant, and what is added to the value first. `None` if a patch does not lie inside an
/// instruction of `bytes` bytes.
fn patched_bits(
    context: &Context,
    relocation: &Relocation,
    bytes: usize,
) -> Option<Vec<(usize, usize, i64)>> {
    let machine = context.machine;
    let patch_order = match relocation.byte_order {
        ByteOrder::Data => machine.data_endianness,
        ByteOrder::Instruction => machine.instruction_endianness,
    };
    let mut patched = vec![];
    for patch in &relocation.patches {
        let (start, size) = (patch.offset as usize, usize::from(patch.size));
        if start + size > bytes {
            return None;
        }
        for bits in &patch.bits {
            for i in 0..usize::from(bits.width) {
                let bit = usize::from(bits.field_low) + i;
                let address = start + patch_order.byte_position(bit / 8, size);
                let byte = machine.instruction_endianness.byte_position(address, bytes);
                patched.push((
                    usize::from(bits.value_low) + i,
                    8 * byte + bit % 8,
                    patch.rounding,
                ));
            }
        }
    }
    Some(patched)
}
