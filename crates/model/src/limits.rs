//! Refuses the ISAs that the generators cannot handle. `docs/unsupported.md`
//! defines each case.
use std::collections::HashSet;

use isa_abi::{Abi, registers::Preservation};
use isa_spec::{
    isa_specification::{ArchitecturalRegister, StackDirection},
    machine::Machine,
    syntax::OperandKind,
};

use crate::{
    Write,
    form::{Form, Named, Read, reads_in},
    instruction::Facts,
};

const REGISTER_BITS: u8 = 32;
const MAX_INSTRUCTION_BITS: usize = 64;

/// Checks that need no instruction effects. They come before
/// [`Machine::validate`], whose messages do not mention the limits of this tool.
pub(crate) fn check_machine(machine: &Machine, abi: &Abi) -> Result<(), String> {
    for instruction in &machine.isa.instructions {
        let (name, bits) = (&instruction.name, instruction.width);
        if bits == 0 || !bits.is_multiple_of(8) {
            return Err(format!(
                "instruction {name} has {bits} bits, which is not a whole number of bytes"
            ));
        }
        if bits > MAX_INSTRUCTION_BITS {
            return Err(format!(
                "instruction {name} has {bits} bits, but at most {MAX_INSTRUCTION_BITS} bits are \
                 supported"
            ));
        }
    }
    let isa = &machine.isa;
    if isa.sp.direction == StackDirection::Upwards {
        return Err(
            "the stack grows upwards, but only stacks that grow downwards are supported".into(),
        );
    }
    let named = |register: &ArchitecturalRegister| match abi.registers.get(*register) {
        Some(role) => role.name.clone(),
        None => format!("number {}", register.identifier),
    };
    // One-bit registers are flags.
    let wrong = isa
        .registers
        .iter()
        .find(|r| ![1, REGISTER_BITS].contains(&r.width));
    let main = [&isa.pc, &isa.sp.register];
    let wrong = wrong.or(main.into_iter().find(|r| r.width != REGISTER_BITS));
    if let Some(register) = wrong {
        return Err(format!(
            "only 32-bit registers and one-bit flags are supported, but register {} has {} bits",
            named(register),
            register.width
        ));
    }
    if abi.word_size() != u32::from(REGISTER_BITS) / 8 {
        return Err(format!(
            "only 32-bit registers and pointers are supported, but pointers have {} bytes",
            abi.word_size()
        ));
    }
    Ok(())
}

/// The registers that an operand lets the register allocator choose from.
struct Choice<'f> {
    form: &'f str,
    operand: &'f str,
    registers: HashSet<ArchitecturalRegister>,
}

/// Whether the register allocator may use a register.
pub(crate) fn is_allocatable(abi: &Abi, register: ArchitecturalRegister) -> bool {
    let role = abi.registers.get(register);
    register.width == REGISTER_BITS
        && role.is_some_and(|r| r.preservation != Preservation::Reserved)
}

/// Checks on how the instructions use the registers.
pub(crate) fn check_registers(facts: &[Facts], abi: &Abi) -> Result<(), String> {
    let allocatable = |register: &ArchitecturalRegister| is_allocatable(abi, *register);
    let mut choices = vec![];
    for Facts { form, .. } in facts {
        for (index, registers) in form.registers.iter().enumerate() {
            let operand = form.operand(index).operand;
            let registers = registers.iter().map(|(_, register)| *register);
            let registers: HashSet<_> = registers.filter(allocatable).collect();
            if operand.kind == OperandKind::Register && !registers.is_empty() {
                choices.push(Choice {
                    form: &form.syntax.form.name,
                    operand: &operand.name,
                    registers,
                });
            }
        }
    }
    check_accumulator(facts, &choices)?;
    check_banks(&choices)
}

/// Whether the form fills a register that an operand names from the values of
/// two others, not counting the stack pointer and the PC.
fn combines(form: &Form) -> bool {
    let isa = &form.context.machine.isa;
    form.register_writes().any(|(_, register, value)| {
        let mut sources = vec![];
        for part in value.parts() {
            reads_in(form.context, part, &mut vec![], &mut |read, _| {
                if let Read::Register {
                    selector,
                    width: 32,
                } = read
                {
                    sources.extend(form.name(&selector));
                }
            });
        }
        sources.retain(|s| ![isa.sp.register, isa.pc].map(Named::Fixed).contains(s));
        value.width() == Some(32)
            && matches!(form.name(register), Ok(Named::Operand(_)))
            && sources.iter().any(|source| *source != sources[0])
    })
}

fn check_accumulator(facts: &[Facts], choices: &[Choice]) -> Result<(), String> {
    // An instruction that updates a register without an operand for it.
    let implicit = facts.iter().find_map(|facts| {
        let sp = facts.form.context.machine.isa.sp.register;
        let updated = facts.model.implicit.iter().find(|(register, access)| {
            register.width == REGISTER_BITS
                && *register != sp
                && access.read
                && access.write != Write::Never
        });
        updated.map(|(register, _)| (&facts.form, *register))
    });
    let computes = |facts: &Facts| facts.model.memory.is_empty() && combines(&facts.form);
    if let Some((form, register)) = implicit
        && !facts.iter().any(computes)
    {
        let role = form.context.abi.registers.get(register);
        return Err(format!(
            "this is an accumulator machine: {} updates {}, which no operand names, and no \
             instruction combines two registers into one that an operand names",
            form.syntax.form.name,
            role.map_or("a register", |role| &role.name)
        ));
    }
    let all: HashSet<_> = choices.iter().flat_map(|c| &c.registers).collect();
    let operands = |form: &str| choices.iter().filter(|c| c.form == form).count();
    let largest = choices.iter().max_by_key(|c| operands(c.form));
    let Some((form, count)) = largest.map(|c| (c.form, operands(c.form))) else {
        return Err(
            "no operand can name an allocatable register, as on an accumulator machine".into(),
        );
    };
    // One more holds the address of a spilled value.
    if all.len() < count + 1 {
        return Err(format!(
            "operands can name only {} allocatable registers, but {form} needs {count} and a \
             spill address needs another. ISAs with so few registers, such as accumulator \
             machines, are not supported",
            all.len()
        ));
    }
    Ok(())
}

fn check_banks(choices: &[Choice]) -> Result<(), String> {
    for (i, a) in choices.iter().enumerate() {
        for b in &choices[i + 1..] {
            if a.registers.is_disjoint(&b.registers) {
                return Err(format!(
                    "the ISA has two register banks: operand `{}` of {} and operand `{}` of {} \
                     have no allocatable register in common",
                    a.operand, a.form, b.operand, b.form
                ));
            }
        }
    }
    Ok(())
}
