//! The table of relocations that the assembler and LLD read.
//! `templates/MCTargetDesc/Relocations.h` describes it.
use isa_abi::elf::{AddendStorage, Bits, ByteOrder, Formula, Range, Relocation};
use isa_spec::machine::Endianness;
use model::TargetModel;

use crate::{Files, arrays::Arrays, names, template::template};

/// Every value that a 32-bit number can stand for, signed or unsigned.
const VALUES: std::ops::RangeInclusive<i64> = i32::MIN as i64..=u32::MAX as i64;

pub fn emit(model: &TargetModel, files: &mut Files) -> Result<(), String> {
    let elf = &model.abi.elf;
    template!("MCTargetDesc/Relocations.h").fill(
        files,
        &[
            ("ID", &model.names.id),
            (
                "HAS_ADDENDS",
                &(elf.addends == AddendStorage::Record).to_string(),
            ),
            ("E_FLAGS", &format!("{:#x}", elf.flags)),
        ],
    );
    let mut arrays = Arrays::default();
    let mut rows = vec![];
    for relocation in &elf.relocations {
        check(relocation, elf.addends).map_err(|e| format!("{}: {e}", relocation.name))?;
        rows.push(row(&mut arrays, model, relocation));
    }
    let table = arrays.add("RelocationInfo", rows);
    let table = format!(
        "{}\nconstexpr ArrayRef<RelocationInfo> Table = {table};\n",
        arrays.definitions
    );
    files.insert("MCTargetDesc/Relocations.inc".into(), table);
    Ok(())
}

/// What the C++ and ELF cannot express. The ABI is already validated.
fn check(relocation: &Relocation, addends: AddendStorage) -> Result<(), String> {
    let name = &relocation.name;
    let valid = |c: char| c.is_ascii_alphanumeric() || c == '_';
    if name.starts_with(|c: char| c.is_ascii_digit()) || !name.chars().all(valid) {
        return Err("the name is not a C identifier".into());
    }
    if relocation.number > 0xff {
        return Err("the number does not fit in the 8 bits of 32-bit ELF".into());
    }
    let mut bits = relocation.patches.iter().flat_map(|patch| &patch.bits);
    if bits.any(|bits| bits.value_low + bits.width > 32) {
        return Err("it stores bits that a 32-bit value does not have".into());
    }
    let has_rounding = relocation.patches.iter().any(|p| p.rounding != 0);
    if addends == AddendStorage::InPlace
        && (has_rounding || relocation.formula == Formula::SameAsHighPart)
    {
        return Err("the linker could not read its addend back from the relocated bits".into());
    }
    Ok(())
}

fn row(arrays: &mut Arrays, model: &TargetModel, relocation: &Relocation) -> String {
    let formula = match relocation.formula {
        Formula::Absolute => "Absolute",
        Formula::PcRelative => "PCRelative",
        Formula::SameAsHighPart => "SameAsHighPart",
    };
    let (min, max) = limits(relocation.range);
    let patches = relocation.patches.iter().map(|patch| {
        let bits = patch.bits.iter();
        let bits = bits.map(|b| format!("{{{}, {}, {}}}", b.value_low, b.field_low, b.width));
        let bits = arrays.add("RelocationBits", bits);
        let (offset, size, rounding) = (patch.offset, patch.size, patch.rounding);
        format!("{{{offset}, {size}, {rounding}, {bits}}}")
    });
    let patches: Vec<_> = patches.collect();
    let patches = arrays.add("RelocationPatch", patches);
    format!(
        "{{{}, {}, RelocationInfo::{formula}, endianness::{}, {}, {min}, {max}, {}, {patches}}}",
        names::string(&relocation.name),
        relocation.number,
        names::byte_order(order(model, relocation)),
        data_size(model, relocation),
        relocation.alignment,
    )
}

fn order(model: &TargetModel, relocation: &Relocation) -> Endianness {
    match relocation.byte_order {
        ByteOrder::Data => model.machine.data_endianness,
        ByteOrder::Instruction => model.machine.instruction_endianness,
    }
}

/// The smallest and largest value, within [`VALUES`].
fn limits(range: Range) -> (i64, i64) {
    let power = |bits: u8| 1i128 << bits;
    let (min, max) = match range {
        Range::Wrapping => return (*VALUES.start(), *VALUES.end()),
        Range::Signed(bits) => (-power(bits - 1), power(bits - 1) - 1),
        Range::Unsigned(bits) => (0, power(bits) - 1),
        Range::SignedOrUnsigned(bits) => (-power(bits - 1), power(bits) - 1),
    };
    let clamp = |value: i128| {
        let value = value.clamp((*VALUES.start()).into(), (*VALUES.end()).into());
        i64::try_from(value).expect("VALUES are 64-bit numbers")
    };
    (clamp(min), clamp(max))
}

/// Size of the word of plain data that the relocation fills, or 0.
fn data_size(model: &TargetModel, relocation: &Relocation) -> u8 {
    let [patch] = &relocation.patches[..] else {
        return 0;
    };
    let whole = patch.bits == [Bits::new(0, 0, 8 * patch.size)];
    let fills_data = whole
        && patch.offset == 0
        && patch.rounding == 0
        && order(model, relocation) == model.machine.data_endianness;
    if fills_data { patch.size } else { 0 }
}

#[cfg(test)]
mod tests {
    use isa_abi::elf::Patch;

    use super::*;

    #[test]
    fn limits_are_32_bit_values() {
        let (low, high) = (-0x8000_0000, 0xffff_ffff);
        for (range, expected) in [
            (Range::Wrapping, (low, high)),
            (Range::Signed(13), (-4096, 4095)),
            (Range::Unsigned(21), (0, 0x1f_ffff)),
            (Range::SignedOrUnsigned(16), (-0x8000, 0xffff)),
            (Range::Signed(63), (low, high)),
            (Range::Unsigned(63), (0, high)),
        ] {
            assert_eq!(limits(range), expected, "{range:?}");
        }
    }

    /// Tests of the built targets do not cover this: no known ISA has it.
    #[test]
    fn data_and_instructions_can_have_different_byte_orders() {
        let (mut machine, abi) = toy_isas::all().swap_remove(0);
        machine.data_endianness = Endianness::Big;
        machine.instruction_endianness = Endianness::Little;
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let mut files = Files::new();
        emit(&model, &mut files).unwrap();
        let table = &files["MCTargetDesc/Relocations.inc"];
        for relocation in &abi.elf.relocations {
            let (order, size) = match relocation.byte_order {
                ByteOrder::Data => ("big", relocation.size()),
                ByteOrder::Instruction => ("little", 0),
            };
            let row = table.split(&format!("{{\"{}\"", relocation.name)).nth(1);
            let expected = format!("endianness::{order}, {size}, ");
            assert!(
                row.unwrap()
                    .split("}, {")
                    .next()
                    .unwrap()
                    .contains(&expected)
            );
        }
    }

    #[test]
    fn unsupported_relocations_are_refused() {
        let good = Relocation::data("R_X_32", 1, Formula::Absolute, 4);
        for addends in [AddendStorage::Record, AddendStorage::InPlace] {
            assert_eq!(check(&good, addends), Ok(()));
        }
        let change = |change: fn(&mut Relocation)| {
            let mut relocation = good.clone();
            change(&mut relocation);
            relocation
        };
        let everywhere = [
            (change(|r| r.name = "R-X".into()), "C identifier"),
            (change(|r| r.name = "3X".into()), "C identifier"),
            (change(|r| r.number = 256), "8 bits of 32-bit ELF"),
            (
                change(|r| r.patches = vec![Patch::new(0, 2, vec![Bits::new(20, 0, 16)])]),
                "a 32-bit value",
            ),
        ];
        for (relocation, problem) in everywhere {
            let error = check(&relocation, AddendStorage::Record).unwrap_err();
            assert!(error.contains(problem), "{error}");
        }
        for relocation in [
            change(|r| r.patches[0].rounding = 0x800),
            change(|r| r.formula = Formula::SameAsHighPart),
        ] {
            assert_eq!(check(&relocation, AddendStorage::Record), Ok(()));
            let error = check(&relocation, AddendStorage::InPlace).unwrap_err();
            assert!(error.contains("addend"), "{error}");
        }
    }
}
