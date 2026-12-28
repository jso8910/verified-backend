//! The other files of the machine-code layer, and stand-ins for the parts that
//! are not generated yet. They differ between targets only in a few values.
use isa_abi::{Abi, registers::ReturnAddress};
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
        template!(dummy "Clang/ABIInfo.cpp"),
        template!(dummy "TargetInfo/CMakeLists.txt"),
        template!(dummy "TargetInfo/TargetInfo.h"),
        template!(dummy "TargetMachine.cpp"),
    ] {
        template.fill(files, &[id]);
    }
    for template in [
        template!(dummy "Clang/TargetInfo.cpp"),
        template!(dummy "TargetInfo/TargetInfo.cpp"),
    ] {
        template.fill(files, &[id, name]);
    }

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

    let none = || format!("{}::NoRegister", model.names.id);
    let return_address = match model.abi.registers.return_address {
        ReturnAddress::Register(register) => names::register_of(model, register)?,
        ReturnAddress::Stack { .. } => none(),
    };
    let pc = model.abi.registers.get(machine.isa.pc);
    template!("MCTargetDesc/MCTargetDesc.cpp").fill(
        files,
        &[
            id,
            ("RETURN_ADDRESS", &return_address),
            ("PROGRAM_COUNTER", &pc.map_or_else(none, names::register)),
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
/// they differ from LLVM's defaults.
fn data_layout(abi: &Abi, order: Endianness) -> String {
    let order = match order {
        Endianness::Little => 'e',
        Endianness::Big => 'E',
    };
    let data = &abi.data;
    let alignments = [
        ("i16", data.short, 2),
        ("i32", data.int, 4),
        ("i64", data.long_long, 4),
        ("f32", data.float, 4),
        ("f64", data.double, 8),
    ];
    let alignments = alignments
        .into_iter()
        .filter(|(_, layout, default)| layout.align != *default)
        .map(|(name, layout, _)| format!("-{name}:{}", 8 * layout.align));
    format!(
        "{order}-m:e-p:32:{}{}-n32-S{}",
        8 * data.pointer.align,
        alignments.collect::<String>(),
        8 * abi.stack_alignment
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
        assert_eq!(layout(&abi), "E-m:e-p:32:32-i64:64-n32-S64");
        abi.stack_alignment = 16;
        abi.data.char_signed = !abi.data.char_signed;
        (abi.data.long_long.align, abi.data.double.align) = (4, 4);
        abi.data.pointer.align = 2;
        assert_eq!(layout(&abi), "E-m:e-p:32:16-f64:32-n32-S128");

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
