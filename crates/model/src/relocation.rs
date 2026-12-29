//! Matches the bits that relocations patch with those of operands.
use isa_abi::elf::{ByteOrder, Formula, Relocation};
use isa_spec::syntax::{OperandKind, ResolvedForm};

use crate::{context::Context, form::has_one_value};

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
            let Some(mut patched) = patched_bits(context, relocation, bytes) else {
                return false;
            };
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

/// Pairs of a value bit and the instruction bit where it goes, both counted
/// from the least significant. `None` if a patch does not lie inside an
/// instruction of `bytes` bytes.
fn patched_bits(
    context: &Context,
    relocation: &Relocation,
    bytes: usize,
) -> Option<Vec<(usize, usize)>> {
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
                patched.push((usize::from(bits.value_low) + i, 8 * byte + bit % 8));
            }
        }
    }
    Some(patched)
}
