//! The other files of the machine-code layer. They differ between targets only in
//! a few values.
use isa_abi::Abi;
use isa_spec::machine::{Endianness, word_to_bits};
use model::{IdiomOperand, TargetModel};

use crate::{Files, names, template::template};

pub fn emit(model: &TargetModel, machine_number: u16, files: &mut Files) -> Result<(), String> {
    let id = ("ID", &*model.names.id);
    let name = ("NAME", &*model.names.triple);
    for template in [
        template!("AsmParser/AsmParser.cpp"),
        template!("AsmParser/CMakeLists.txt"),
        template!("Disassembler/CMakeLists.txt"),
        template!("Disassembler/Disassembler.cpp"),
        template!("LLD/Target.cpp"),
        template!("MCTargetDesc/AsmInfo.cpp"),
        template!("MCTargetDesc/AsmInfo.h"),
        template!("MCTargetDesc/Bytes.h"),
        template!("MCTargetDesc/CMakeLists.txt"),
        template!("MCTargetDesc/CodeEmitter.cpp"),
        template!("MCTargetDesc/ELFObjectWriter.cpp"),
        template!("MCTargetDesc/Forms.h"),
        template!("MCTargetDesc/InstPrinter.cpp"),
        template!("MCTargetDesc/InstPrinter.h"),
        template!("MCTargetDesc/InternalError.h"),
        template!(dummy "TargetInfo/CMakeLists.txt"),
        template!(dummy "TargetInfo/TargetInfo.h"),
    ] {
        template.fill(files, &[id]);
    }
    template!(dummy "TargetInfo/TargetInfo.cpp").fill(files, &[id, name]);
    // scripts/build-llvm.sh gives the same address to Clang and LLVM.
    let address = include_str!("../bug-report-url.txt").trim_end();
    let version = env!("CARGO_PKG_VERSION");
    template!("MCTargetDesc/InternalError.cpp").fill(
        files,
        &[id, name, ("BUG_REPORT_URL", address), ("VERSION", version)],
    );

    let machine = model.machine;
    let sizes = model
        .instructions
        .iter()
        .map(|instruction| instruction.size);
    template!("MCTargetDesc/MCTargetDesc.h").fill(
        files,
        &[
            id,
            ("DATA_ORDER", names::byte_order(machine.data_endianness)),
            (
                "INSTRUCTION_ORDER",
                names::byte_order(machine.instruction_endianness),
            ),
            (
                "INSTRUCTION_ALIGNMENT",
                &machine.instruction_alignment.to_string(),
            ),
            (
                "MAX_INSTRUCTION_SIZE",
                &sizes.max().unwrap_or(0).to_string(),
            ),
        ],
    );
    template!("MCTargetDesc/AsmBackend.cpp").fill(files, &[id, ("NOP", &nop(model)?)]);

    let return_address = names::return_address(model)?;
    let pc = names::program_counter(model);
    template!("MCTargetDesc/MCTargetDesc.cpp").fill(
        files,
        &[
            id,
            ("RETURN_ADDRESS", &return_address),
            ("PROGRAM_COUNTER", &pc),
        ],
    );

    let relocations = model.abi.elf.relocations.iter();
    let relocations = relocations.map(|r| format!("VB_RELOC({}, {}, {})", id.1, r.name, r.number));
    template!("Target.inc").fill(
        files,
        &[
            id,
            name,
            ("EMACHINE", &format!("{machine_number:#x}")),
            (
                "DATA_LAYOUT",
                &data_layout(model.abi, machine.data_endianness),
            ),
            ("CHARSIGNED", &model.abi.data.char_signed.to_string()),
            ("RELOCATIONS", &relocations.collect::<Vec<_>>().join("\n")),
        ],
    );
    Ok(())
}

/// Bytes of the instruction that does nothing, as C++ initializers.
fn nop(model: &TargetModel) -> Result<String, String> {
    let nop = &model.idioms.nop;
    let values = nop.operands.iter().map(|operand| match operand {
        IdiomOperand::Value(value) => Ok(*value),
        IdiomOperand::Argument => Err("the instruction without effects needs an argument"),
    });
    let form = &model.syntax.forms[nop.form];
    let word = form.encode(&values.collect::<Result<Vec<_>, _>>()?)?;
    let bits = word_to_bits(word.into(), form.pattern.len());
    let bytes = model
        .machine
        .instruction_endianness
        .bytes_from_bits(&bits)?;
    let bytes = bytes.iter().map(|byte| format!("{byte:#04x}"));
    Ok(bytes.collect::<Vec<_>>().join(", "))
}

/// LLVM's description of the C types and the stack. Alignments are listed where
/// they differ from LLVM's defaults. For `i64` that is always, because LLVM's
/// default prefers another alignment than it requires. `ve` gives a vector the
/// alignment of its elements. LLVM copies structures as vectors, which would
/// otherwise need more alignment than the stack has.
fn data_layout(abi: &Abi, order: Endianness) -> String {
    let order = match order {
        Endianness::Little => 'e',
        Endianness::Big => 'E',
    };
    let data = &abi.data;
    let alignments = [
        ("i16", data.short, 2),
        ("i32", data.int, 4),
        ("i64", data.long_long, 0),
        ("f32", data.float, 4),
        ("f64", data.double, 8),
    ];
    let alignments = alignments
        .into_iter()
        .filter(|(_, layout, default)| layout.align != *default)
        .map(|(name, layout, _)| format!("-{name}:{}", 8 * layout.align));
    // LLVM aligns parts of structures to 8 bytes on the stack, if it can choose.
    let stack = 8 * abi.stack_alignment;
    let aggregates = match stack < 64 {
        true => format!("-a:0:{stack}"),
        false => String::new(),
    };
    format!(
        "{order}-m:e-p:32:{}{}{aggregates}-ve-n32-S{stack}",
        8 * data.pointer.align,
        alignments.collect::<String>(),
    )
}

#[cfg(test)]
mod tests {
    use isa_abi::elf::Elf;

    use super::*;

    #[test]
    fn target_facts_come_from_the_isa_and_abi() {
        let (mut machine, mut abi) = toy_isas::all().swap_remove(0);
        assert_eq!(machine.name, "toymin");
        let layout = |abi: &Abi| data_layout(abi, Endianness::Big);
        assert_eq!(layout(&abi), "E-m:e-p:32:32-i64:64-ve-n32-S64");
        abi.stack_alignment = 16;
        abi.data.char_signed = !abi.data.char_signed;
        (abi.data.long_long.align, abi.data.double.align) = (4, 4);
        abi.data.pointer.align = 2;
        assert_eq!(layout(&abi), "E-m:e-p:32:16-i64:32-f64:32-ve-n32-S128");

        let mut small_stack = abi.clone();
        small_stack.stack_alignment = 4;
        assert_eq!(
            layout(&small_stack),
            "E-m:e-p:32:16-i64:32-f64:32-a:0:32-ve-n32-S32"
        );

        abi.elf = Elf {
            relocations: abi.elf.relocations[..1].to_vec(),
            ..abi.elf
        };
        machine.data_endianness = Endianness::Big;
        machine.instruction_endianness = Endianness::Little;
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let mut files = Files::new();
        emit(&model, 0x7661, &mut files).unwrap();
        let relocation = &abi.elf.relocations[0];
        let expected = format!(
            "VB_TARGET(VBToymin, \"vbtoymin\", 0x7661, \"{}\", {})\n\
             VB_RELOC(VBToymin, {}, {})\n",
            data_layout(&abi, machine.data_endianness),
            abi.data.char_signed,
            relocation.name,
            relocation.number
        );
        assert_eq!(files["Target.inc"], expected);
        let header = &files["MCTargetDesc/MCTargetDesc.h"];
        for expected in [
            "DataOrder = endianness::big;",
            "InstructionOrder = endianness::little;",
            "InstructionAlignment = 4;",
            "MaxInstructionSize = 4;",
        ] {
            assert!(header.contains(expected), "{expected}");
        }
        let description = &files["MCTargetDesc/MCTargetDesc.cpp"];
        assert!(description.contains("RA=*/R_R15,"));
    }
}
