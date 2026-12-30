//! Calls, returns and jumps. LLVM sees each as one pseudo-instruction, and the
//! assembly printer writes the instructions of the idiom from a table.
use std::slice::from_ref;

use isa_abi::registers::ReturnAddress;
use isa_spec::isa_specification::ArchitecturalRegister;
use model::{Idiom, IdiomOperand, TargetModel};
use rules::idiom;

use crate::{
    Files,
    arrays::Arrays,
    description::{Classes, let_in},
    names,
    operands::layout,
    template::template,
};

struct Pseudo<'a> {
    name: &'static str,
    /// What LLVM should know about it.
    flags: &'static [&'static str],
    /// The class of its operand if that is not a register.
    operand: &'static str,
    /// Empty if the ISA cannot do this.
    steps: &'a [Idiom],
}

fn pseudos<'a>(model: &'a TargetModel) -> [Pseudo<'a>; 5] {
    let idioms = &model.idioms;
    [
        Pseudo {
            name: "CALL",
            flags: &["isCall"],
            operand: "i32imm",
            steps: &idioms.call,
        },
        Pseudo {
            name: "CALL_REGISTER",
            flags: &["isCall"],
            operand: "GPR",
            steps: idioms.call_register.as_deref().unwrap_or_default(),
        },
        Pseudo {
            name: "RETURN",
            flags: &["isReturn", "isTerminator", "isBarrier"],
            operand: "",
            steps: from_ref(&idioms.ret),
        },
        Pseudo {
            name: "JUMP",
            flags: &["isBranch", "isTerminator", "isBarrier"],
            operand: "Label",
            steps: from_ref(&idioms.jump),
        },
        Pseudo {
            name: "JUMP_REGISTER",
            flags: &["isBranch", "isIndirectBranch", "isTerminator", "isBarrier"],
            operand: "GPR",
            steps: from_ref(&idioms.jump_register),
        },
    ]
}

/// Writes `Idioms.h`, `Idioms.cpp` and `Idioms.inc`.
pub fn emit(model: &TargetModel, files: &mut Files) -> Result<(), String> {
    for template in [template!("Idioms.h"), template!("Idioms.cpp")] {
        template.fill(files, &[("ID", &model.names.id)]);
    }
    let mut arrays = Arrays::default();
    let nop = step(model, &model.idioms.nop, &mut arrays)?;
    let mut idioms = vec![];
    for pseudo in pseudos(model) {
        let steps = pseudo
            .steps
            .iter()
            .map(|idiom| step(model, idiom, &mut arrays));
        let steps = steps.collect::<Result<Vec<_>, _>>()?;
        idioms.push(format!(
            "    {{{}, {}}},\n",
            pseudo.name,
            arrays.add("IdiomStep", steps)
        ));
    }
    let table = format!(
        "{}\nconstexpr IdiomStep Nop = {nop};\n\n\
         constexpr std::pair<unsigned, ArrayRef<IdiomStep>> Idioms[] = {{\n{}}};\n",
        arrays.definitions,
        idioms.concat(),
    );
    files.insert("Idioms.inc".into(), table);
    Ok(())
}

/// An `IdiomStep`, with the operands that LLVM's instruction has.
fn step(model: &TargetModel, idiom: &Idiom, arrays: &mut Arrays) -> Result<String, String> {
    let mut operands = vec![];
    for operand in layout(model, idiom.form).operands {
        let operand = operand.operand;
        operands.push(
            match (
                idiom::register(model, idiom, operand)?,
                idiom.operands[operand],
            ) {
                (Some(register), _) => {
                    let register = names::register_of(model, register)?;
                    format!("{{IdiomOperand::Register, {register}}}")
                }
                (None, IdiomOperand::Value(value)) => {
                    format!("{{IdiomOperand::Immediate, {value}}}")
                }
                (None, IdiomOperand::Argument) => "{IdiomOperand::Argument, 0}".into(),
            },
        );
    }
    let operands = arrays.add("IdiomOperand", operands);
    let opcode = names::opcode(model.syntax.forms[idiom.form].form);
    Ok(format!("{{{opcode}, {operands}}}"))
}

/// Definitions of the pseudo-instructions for `Target.td`.
pub fn definitions(model: &TargetModel, classes: &mut Classes) -> Result<String, String> {
    let mut text = String::new();
    for pseudo in pseudos(model) {
        text += &definition(model, &pseudo, classes)
            .map_err(|error| format!("{}: {error}", pseudo.name))?;
    }
    Ok(text)
}

fn definition(
    model: &TargetModel,
    pseudo: &Pseudo,
    classes: &mut Classes,
) -> Result<String, String> {
    let mut sequence = idiom::sequence(model, pseudo.steps)?;
    // LLVM knows that jumps change the PC. The code that restores the return
    // address tells it that a return reads that.
    let registers = &model.abi.registers;
    let is_link =
        |r| pseudo.name == "RETURN" && registers.return_address == ReturnAddress::Register(r);
    let is_visible = |r: &ArchitecturalRegister| *r != model.machine.isa.pc && !is_link(*r);
    sequence.uses.retain(is_visible);
    sequence.defs.retain(is_visible);

    let operand = match pseudo.operand {
        "" => String::new(),
        "GPR" if !pseudo.steps.is_empty() => {
            let class = classes.name(idiom::address_registers(model, pseudo.steps)?);
            format!(" {class}:$target")
        }
        class => format!(" {class}:$target"),
    };
    let size = pseudo
        .steps
        .iter()
        .map(|idiom| u32::from(model.instructions[idiom.form].size));
    let last = pseudo
        .steps
        .last()
        .map(|idiom| &model.instructions[idiom.form]);
    let slots = last.map_or(0, |facts| facts.delay_slots);
    Ok(format!(
        "{}def {} : VBPseudo<{}, (outs), (ins{operand})>;\n",
        let_in(model, &sequence, slots, pseudo.flags.iter().copied())?,
        pseudo.name,
        size.sum::<u32>(),
    ))
}
