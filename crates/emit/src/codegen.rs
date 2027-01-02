//! Code generation scaffolding: `TargetMachine`, `Subtarget`, register and
//! instruction info, call lowering, `AsmPrinter`, `ABI.h`, frames, branches and
//! words near the code.
use std::collections::HashSet;

use isa_abi::{
    call::EvenRegister,
    registers::{Preservation, ReturnAddress},
};
use model::TargetModel;
use rules::frame_values::MAX_FRAME_VALUES;

use crate::{
    Files,
    arrays::Arrays,
    forms, names,
    template::{Template, template},
};

pub fn emit(model: &TargetModel, files: &mut Files) -> Result<(), String> {
    let id = ("ID", &*model.names.id);
    let name = ("NAME", &*model.names.triple);
    for template in [
        template!("CallLowering.cpp"),
        template!("CallLowering.h"),
        template!("Combiner.td"),
        template!("Combines.cpp"),
        template!("Combines.h"),
        template!("FrameLowering.cpp"),
        template!("FrameLowering.h"),
        template!("InstrInfo.cpp"),
        template!("InstrInfo.h"),
        template!("InstructionSelector.cpp"),
        template!("InstructionSelector.h"),
        template!("LegalizerInfo.cpp"),
        template!("LegalizerInfo.h"),
        template!("MachineFunctionInfo.h"),
        template!("Marks.h"),
        template!("Operations.cpp"),
        template!("Operations.h"),
        template!("RegisterBankInfo.cpp"),
        template!("RegisterBankInfo.h"),
        template!("RegisterInfo.cpp"),
        template!("RegisterInfo.h"),
        template!("Roots.cpp"),
        template!("Roots.h"),
        template!("StepCosts.h"),
        template!("Subtarget.cpp"),
        template!("Subtarget.h"),
        template!("TargetLowering.cpp"),
        template!("TargetLowering.h"),
        template!("TargetMachine.h"),
        template!("TargetTransformInfo.h"),
        template!("Unsupported.cpp"),
        template!("Unsupported.h"),
    ] {
        template.fill(files, &[id]);
    }
    for template in [
        template!("AsmPrinter.cpp"),
        template!("Branches.cpp"),
        template!("DelaySlotFiller.cpp"),
        template!("Marks.cpp"),
        template!("StepCosts.cpp"),
        template!("TargetMachine.cpp"),
        template!("WordPlacement.cpp"),
    ] {
        template.fill(files, &[id, name]);
    }
    for (path, stage, is_first) in [
        ("PreLegalizerCombiner.cpp", "PreLegalizer", "true"),
        ("PostLegalizerCombiner.cpp", "PostLegalizer", "false"),
    ] {
        let template = template!("Combiner.cpp");
        let values = [id, name, ("STAGE", stage), ("IS_FIRST", is_first)];
        Template { path, ..template }.fill(files, &values);
    }
    emit_abi(model, files)
}

fn emit_abi(model: &TargetModel, files: &mut Files) -> Result<(), String> {
    let regs = &model.abi.registers;
    let call = &model.abi.call;
    if let ReturnAddress::Stack { offset } = regs.return_address
        && offset < 0
    {
        return Err(format!(
            "the return address is {} bytes below the stack pointer, where local variables could \
             overwrite it. It must be in a register, or pushed by the call",
            -offset
        ));
    }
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
    let program_counter = names::program_counter(model);

    let mut arrays = Arrays::default();
    let qualify = |expr: String| {
        if expr == "{}" {
            expr
        } else {
            format!("detail::{expr}")
        }
    };

    // Rules can change flags, except those that the ABI reserves or that a function must
    // restore. LLVM must follow where flags are in use, which it does not do for reserved
    // registers, so none is reserved for LLVM. One that always has the same value is never in
    // use, and reading it needs no write before.
    let reserved = regs
        .roles
        .iter()
        .filter(|role| {
            let is_flag = role.register.width == 1 && regs.constant(role.register).is_none();
            role.preservation == Preservation::Reserved && !is_flag
        })
        .map(names::register);
    let reserved_regs = qualify(arrays.add("MCPhysReg", reserved));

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
            ("PROGRAM_COUNTER", &program_counter),
            ("MAX_FRAME_VALUES", &MAX_FRAME_VALUES.to_string()),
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
            (
                "STRICT_ALIGNMENT",
                &model.machine.strict_alignment.to_string(),
            ),
            ("ARRAYS", arrays.definitions.trim_end()),
            ("RESERVED_REGS", &reserved_regs),
            ("ARG_REGS", &arg_regs),
            ("RET_REGS", &ret_regs),
            ("TARGET_FLAG_NAMES", &target_flag_names),
        ],
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use isa_spec::instruction_semantics::{
        Effect, Register, add, constant, fixed_register, read_fixed_register, read_memory, sub,
    };

    use super::*;

    /// A call that stores the return address below the stack pointer and does not move it.
    /// The generated code keeps nothing free for it.
    #[test]
    fn refuses_a_return_address_below_the_stack_pointer() {
        let mut toys = toy_isas::all().into_iter();
        let (mut machine, mut abi) = toys.find(|(m, _)| m.name == "toymin").unwrap();
        let pc = machine.isa.pc;
        let read = |register: Register, width| read_fixed_register(register, width, 32);
        let next = add(
            read(Register(pc.identifier), pc.identifier_width.into()),
            constant(4, 32),
        );
        let slot = || sub(read(Register(14), 4), constant(4, 32));
        for instruction in &mut machine.isa.instructions {
            let jump = fixed_register(Register(pc.identifier), pc.identifier_width.into());
            match &*instruction.name {
                "call" => {
                    instruction.effects.retain(|e| *e.destination() == jump);
                    let store = Effect::write_memory(slot(), next.clone(), 32);
                    instruction.effects.push(store);
                }
                // Now it returns.
                "callr" => {
                    instruction.effects =
                        vec![Effect::write_register(jump, read_memory(slot(), 32))];
                }
                _ => {}
            }
        }
        abi.registers.return_address = ReturnAddress::Stack { offset: -4 };
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let error = emit(&model, &mut Files::new()).unwrap_err();
        assert!(error.contains("4 bytes below the stack pointer"), "{error}");
    }

    #[test]
    fn emits_scaffolding_for_all_toy_isas() {
        for (machine, abi) in toy_isas::all() {
            let model = TargetModel::derive(&machine, &abi).unwrap();
            let files = crate::emit(&model, abi.elf.machine, None, "").unwrap();
            assert!(files.contains_key("ABI.h"));
            assert!(files.contains_key("TargetMachine.cpp"));
            assert!(files.contains_key("AsmPrinter.cpp"));
            assert!(files.contains_key("Branches.cpp"));
            assert!(files.contains_key("FrameLowering.cpp"));
            assert!(!files["TargetMachine.cpp"].contains("dummy"));
        }
    }

    /// LLVM follows where flags are in use, but not a flag that always has the same value,
    /// because no instruction writes it before others read it.
    #[test]
    fn reserves_a_flag_only_if_it_is_hard_wired() {
        let mut toys = toy_isas::all().into_iter();
        let (machine, abi) = toys.find(|(m, _)| m.name == "toyshort").unwrap();
        let mut model = TargetModel::derive(&machine, &abi).unwrap();
        let mut abi = abi.clone();
        let registers = &mut abi.registers;
        // The ABI reserves both, and only one always has the same value.
        let mut roles = registers.roles.iter_mut();
        let flag = roles.find(|role| role.register.width == 1).unwrap();
        flag.preservation = Preservation::Reserved;
        let mut flag = flag.clone();
        let flag_name = names::register(&flag);
        flag.name = "hard_wired".into();
        flag.aliases.clear();
        flag.register.identifier = u8::MAX;
        flag.register.identifier_width = 8;
        registers.constants.push((flag.register, 0));
        let hard_wired = names::register(&flag);
        registers.roles.push(flag);
        model.abi = &abi;
        let mut files = Files::new();
        emit(&model, &mut files).unwrap();
        let header = &files["ABI.h"];
        assert!(header.contains(&hard_wired), "{header}");
        assert!(!header.contains(&flag_name), "{header}");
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
            header.contains("{1u, \"vb-hi\"}, {2u, \"vb-lo\"}"),
            "{header}"
        );
    }
}
