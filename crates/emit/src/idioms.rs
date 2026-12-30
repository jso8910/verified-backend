//! Calls, returns and jumps. LLVM sees each as one pseudo-instruction, and the
//! assembly printer writes the instructions of the idiom from a table.
use std::slice::from_ref;

use isa_abi::registers::ReturnAddress;
use isa_spec::{isa_specification::ArchitecturalRegister, syntax::OperandKind};
use model::{Idiom, IdiomOperand, TargetModel};
use rules::sequence::Sequence;

use crate::{
    Files,
    arrays::Arrays,
    description::{Classes, let_in, members},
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

/// The register that an operand of an idiom names, if it names one.
fn register(
    model: &TargetModel,
    idiom: &Idiom,
    operand: usize,
) -> Result<Option<ArchitecturalRegister>, String> {
    let form = &model.syntax.forms[idiom.form];
    let IdiomOperand::Value(value) = idiom.operands[operand] else {
        return Ok(None);
    };
    if form.operands[operand].operand.kind != OperandKind::Register {
        return Ok(None);
    }
    let mut registers = model.instructions[idiom.form].operands[operand]
        .registers
        .iter();
    let register = registers.find(|(number, _)| *number == value);
    let register = register.ok_or_else(|| format!("{}: no register {value}", form.form.name))?;
    Ok(Some(register.1))
}

/// An `IdiomStep`, with the operands that LLVM's instruction has.
fn step(model: &TargetModel, idiom: &Idiom, arrays: &mut Arrays) -> Result<String, String> {
    let mut operands = vec![];
    for operand in layout(model, idiom.form).operands {
        let operand = operand.operand;
        operands.push(
            match (register(model, idiom, operand)?, idiom.operands[operand]) {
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
    let mut sequence = Sequence::default();
    for idiom in pseudo.steps {
        let (mut reads, mut writes) = (vec![], vec![]);
        for (index, facts) in model.instructions[idiom.form].operands.iter().enumerate() {
            let register = register(model, idiom, index)?;
            reads.extend(register.filter(|_| facts.access.needs_old_value()));
            writes.extend(register.filter(|_| facts.access.write != model::Write::Never));
        }
        sequence.add(model, idiom.form, reads, writes);
    }
    // LLVM knows that jumps change the PC. The code that restores the return
    // address tells it that a return reads that.
    let registers = &model.abi.registers;
    let is_link =
        |r| pseudo.name == "RETURN" && registers.return_address == ReturnAddress::Register(r);
    let is_visible = |r: &ArchitecturalRegister| *r != model.machine.isa.pc && !is_link(*r);
    sequence.uses.retain(is_visible);
    sequence.defs.retain(is_visible);

    let mut operand = pseudo.operand.to_string();
    let steps = pseudo.steps.iter();
    for (idiom, facts) in steps.map(|idiom| (idiom, &model.instructions[idiom.form])) {
        let argument = idiom
            .operands
            .iter()
            .position(|o| *o == IdiomOperand::Argument);
        if let Some(index) = argument
            && pseudo.operand == "GPR"
        {
            // Those that an instruction of the idiom changes may be needed later.
            let named = facts.operands[index].registers.iter().map(|(_, r)| *r);
            let mut named: Vec<_> = named.filter(|r| model.is_allocatable(*r)).collect();
            named.retain(|register| !sequence.defs.contains(register));
            for pair in &model.syntax.forms[idiom.form].distinct {
                let other = match *pair {
                    [a, b] if a == index => b,
                    [a, b] if b == index => a,
                    _ => continue,
                };
                let other = register(model, idiom, other)?;
                named.retain(|register| Some(*register) != other);
            }
            if named.is_empty() {
                return Err("no allocatable register can have the address".into());
            }
            operand = classes.name(members(model, |register| named.contains(&register)));
        }
    }
    let operand = match &*operand {
        "" => String::new(),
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
