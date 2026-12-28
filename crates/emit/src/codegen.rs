//! Code generation scaffolding: `TargetMachine`, `Subtarget`, register and
//! instruction info, call lowering, `AsmPrinter`, `ABI.h`, and stubs for units
//! 15-17.
use std::collections::HashSet;

use isa_abi::{
    call::EvenRegister,
    registers::{Preservation, ReturnAddress},
};
use model::TargetModel;

use crate::{Files, arrays::Arrays, forms, names, template::template};

pub fn emit(model: &TargetModel, files: &mut Files) -> Result<(), String> {
    let id = ("ID", &*model.names.id);
    let name = ("NAME", &*model.names.triple);
    for template in [
        template!("Branches.cpp"),
        template!("CallLowering.cpp"),
        template!("CallLowering.h"),
        template!("FrameLowering.h"),
        template!("InstrInfo.cpp"),
        template!("InstrInfo.h"),
        template!("InstructionSelector.cpp"),
        template!("InstructionSelector.h"),
        template!("LegalizerInfo.cpp"),
        template!("LegalizerInfo.h"),
        template!("MachineFunctionInfo.h"),
        template!("RegisterBankInfo.cpp"),
        template!("RegisterBankInfo.h"),
        template!("RegisterInfo.cpp"),
        template!("RegisterInfo.h"),
        template!("Subtarget.cpp"),
        template!("Subtarget.h"),
        template!("TargetLowering.h"),
        template!("TargetMachine.cpp"),
        template!("TargetMachine.h"),
    ] {
        template.fill(files, &[id]);
    }
    for template in [template!("AsmPrinter.cpp"), template!("FrameLowering.cpp")] {
        template.fill(files, &[id, name]);
    }
    emit_abi(model, files)
}

fn emit_abi(model: &TargetModel, files: &mut Files) -> Result<(), String> {
    let regs = &model.abi.registers;
    let call = &model.abi.call;
    // C code finds variadic arguments with one pointer.
    let has_pairs = call.max_stack_argument_alignment > 4;
    let keeps_pairs =
        call.even_register != EvenRegister::Never && call.arguments.len().is_multiple_of(2);
    let pushes = regs.return_address.pushed_bytes() > 0;
    if !call.variadic_on_stack && (pushes || has_pairs && !keeps_pairs) {
        return Err(
            "variadic arguments in registers cannot be stored in a row with those on the stack"
                .into(),
        );
    }
    let stack_pointer = names::register_of(model, regs.stack_pointer)?;
    let frame_pointer = names::register_of(model, regs.frame_pointer)?;
    let return_address = names::return_address(model)?;
    let return_address_offset = match regs.return_address {
        ReturnAddress::Register(_) => "0".into(),
        ReturnAddress::Stack { offset } => offset.to_string(),
    };
    let program_counter = names::program_counter(model);

    let mut arrays = Arrays::default();
    let qualify = |expr: String| {
        if expr == "{}" {
            expr
        } else {
            format!("detail::{expr}")
        }
    };

    let reserved = regs
        .roles
        .iter()
        .filter(|role| role.preservation == Preservation::Reserved)
        .map(names::register);
    let reserved_regs = qualify(arrays.add("MCPhysReg", reserved));

    let mut constants = vec![];
    for &(register, value) in &regs.constants {
        let name = names::register_of(model, register)?;
        constants.push(format!("{{{name}, {value}u}}"));
    }
    let constant_regs = qualify(arrays.add("ConstantRegister", constants));

    let flags = regs
        .roles
        .iter()
        .filter(|role| role.register.width == 1)
        .map(names::register);
    let flag_regs = qualify(arrays.add("MCPhysReg", flags));

    let mut arg_regs = vec![];
    for &register in &call.arguments {
        arg_regs.push(names::register_of(model, register)?);
    }
    let arg_regs = qualify(arrays.add("MCPhysReg", arg_regs));

    let mut ret_regs = vec![];
    for &register in &call.results {
        ret_regs.push(names::register_of(model, register)?);
    }
    let ret_regs = qualify(arrays.add("MCPhysReg", ret_regs));

    let mut target_flags = vec![];
    let mut seen_flags = HashSet::new();
    for (index, operator) in forms::operators(model).into_iter().enumerate() {
        let flag = names::target_flag_name(operator);
        if !seen_flags.insert(flag.clone()) {
            return Err(format!(
                "relocation operator `{operator}` collides as MIR target flag `{flag}`"
            ));
        }
        target_flags.push(format!("{{{}u, {}}}", 1 + index, names::string(&flag)));
    }
    let target_flag_names = qualify(arrays.add("std::pair<unsigned, const char *>", target_flags));

    template!("ABI.h").fill(
        files,
        &[
            ("ID", &model.names.id),
            ("STACK_POINTER", &stack_pointer),
            ("FRAME_POINTER", &frame_pointer),
            ("RETURN_ADDRESS", &return_address),
            ("RETURN_ADDRESS_OFFSET", &return_address_offset),
            ("PROGRAM_COUNTER", &program_counter),
            ("STACK_ALIGNMENT", &model.abi.stack_alignment.to_string()),
            (
                "PUSHED_BYTES",
                &regs.return_address.pushed_bytes().to_string(),
            ),
            (
                "MAX_STACK_ARG_ALIGNMENT",
                &call.max_stack_argument_alignment.to_string(),
            ),
            ("EVEN_REGISTER", &format!("{:?}", call.even_register)),
            ("SPLIT_ARGUMENTS", &call.split_arguments.to_string()),
            ("VARIADIC_ON_STACK", &call.variadic_on_stack.to_string()),
            (
                "RETURNS_RESULT_ADDRESS",
                &call.returns_result_address.to_string(),
            ),
            (
                "HAS_DELAY_SLOTS",
                &(model.machine.delay_slots > 0).to_string(),
            ),
            ("ARRAYS", arrays.definitions.trim_end()),
            ("RESERVED_REGS", &reserved_regs),
            ("CONSTANT_REGS", &constant_regs),
            ("FLAG_REGS", &flag_regs),
            ("ARG_REGS", &arg_regs),
            ("RET_REGS", &ret_regs),
            ("TARGET_FLAG_NAMES", &target_flag_names),
        ],
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emits_scaffolding_for_all_toy_isas() {
        for (machine, abi) in toy_isas::all() {
            let model = TargetModel::derive(&machine, &abi).unwrap();
            let files = crate::emit(&model, abi.elf.machine, None).unwrap();
            assert!(files.contains_key("ABI.h"));
            assert!(files.contains_key("TargetMachine.cpp"));
            assert!(files.contains_key("AsmPrinter.cpp"));
            assert!(files.contains_key("Branches.cpp"));
            assert!(files.contains_key("FrameLowering.cpp"));
            assert!(!files["TargetMachine.cpp"].contains("dummy"));
        }
    }

    #[test]
    fn abi_table_reflects_target_model() {
        let mut toys = toy_isas::all().into_iter();
        let (machine, abi) = toys.find(|(m, _)| m.name == "toyflags").unwrap();
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let mut files = Files::new();
        emit(&model, &mut files).unwrap();
        let header = &files["ABI.h"];
        assert!(
            header.contains("constexpr bool HasDelaySlots = true;"),
            "{header}"
        );
        assert!(
            header.contains("R_FLAG_Z, R_FLAG_N, R_FLAG_C, R_FLAG_V"),
            "{header}"
        );
        assert!(
            header.contains("{1u, \"vb-hi\"}, {2u, \"vb-lo\"}"),
            "{header}"
        );
    }
}
