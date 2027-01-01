//! ISAs that the generator must refuse, one for each case in
//! `docs/unsupported.md`. Each is [`crate::toymin`] with one change.
use isa_abi::{
    Abi,
    data::Layout,
    registers::{Preservation, ReturnAddress},
};
use isa_spec::{
    instruction_semantics::{
        Effect, Expr, OperandRef, Register, RegisterRef, add, constant, derived_value, extract,
        fixed_register, read_fixed_register,
    },
    isa_specification::{Instruction, InstructionField, StackDirection, and, field_in},
    machine::Machine,
};

use crate::{
    common::{ALU, IMMEDIATES, LOADS, SET_IF_LESS, SHIFTS, STORES, gpr, role, zeros},
    toymin,
};

pub struct Rejected {
    pub name: &'static str,
    pub machine: Machine,
    pub abi: Abi,
    /// Part of the error that the generator must give.
    pub reason: &'static str,
}

type Change = fn(&mut Machine, &mut Abi);

/// The name of each case, part of its error, and its change to `toymin`.
const CASES: [(&str, &str, Change); 9] = [
    (
        "two_register_banks",
        "two register banks",
        two_register_banks,
    ),
    ("upward_stack", "stack grows upwards", |machine, _| {
        machine.isa.sp.direction = StackDirection::Upwards;
    }),
    ("overlapping_encodings", "overlap", |machine, _| {
        let opcode = instruction(machine, "add").forms[0].fields[0].clone();
        instruction(machine, "sub").forms[0].fields[0] = opcode;
    }),
    ("accumulator", "accumulator machine", accumulator),
    ("register_windows", "register windows", register_windows),
    ("wide_registers", "32-bit registers", wide_registers),
    ("partial_byte", "whole number of bytes", |machine, _| {
        let nop = instruction(machine, "nop");
        nop.width = 28;
        nop.forms[0].fields[1] = zeros(22);
    }),
    ("long_instruction", "at most 64 bits", |machine, _| {
        let nop = instruction(machine, "nop");
        nop.width = 72;
        nop.forms[0].fields.push(zeros(40));
    }),
    ("three_delay_slots", "3 delay slots", |machine, _| {
        machine.delay_slots = 3;
    }),
];

pub fn all() -> Vec<Rejected> {
    let cases = CASES.map(|(name, reason, change)| {
        let (mut machine, mut abi) = (toymin::machine(), toymin::abi());
        change(&mut machine, &mut abi);
        Rejected {
            name,
            machine,
            abi,
            reason,
        }
    });
    cases.into()
}

fn instruction<'a>(machine: &'a mut Machine, name: &str) -> &'a mut Instruction {
    let mut all = machine.isa.instructions.iter_mut();
    all.find(|i| i.name == name).unwrap()
}

/// Instructions that calculate `rd` from `ra` and something else.
fn calculates(instruction: &Instruction) -> bool {
    let registers = ALU.iter().chain(&SET_IF_LESS).map(|op| op.0);
    let immediates = IMMEDIATES.iter().map(|op| op.0);
    let mut all = registers.chain(immediates).chain(SHIFTS.map(|op| op.0));
    all.any(|name| name == instruction.name)
}

/// Calculates with registers 0 to 7 only and addresses memory with the others,
/// like the data and address registers of M68k.
fn two_register_banks(machine: &mut Machine, _: &mut Abi) {
    let memory = LOADS.iter().map(|load| load.0);
    let memory: Vec<_> = memory.chain(STORES.map(|store| store.0)).collect();
    for instruction in &mut machine.isa.instructions {
        let is_calculation = calculates(instruction);
        let form = &mut instruction.forms[0];
        if is_calculation {
            let registers = ["rd", "ra", "rb"].into_iter();
            let used =
                registers.filter(|r| form.fields.iter().any(|f| f.name.as_deref() == Some(*r)));
            form.when = and(used.map(|register| field_in(register, ["0xxx"])));
        } else if memory.contains(&&*instruction.name) {
            form.when = field_in("ra", ["1xxx"]);
        }
    }
}

/// Applies `change` to every expression that names the register in a field.
fn change_register_fields(instruction: &mut Instruction, change: &dyn Fn(&str, Expr) -> Expr) {
    fn apply(expr: Expr, change: &dyn Fn(&str, Expr) -> Expr) -> Expr {
        match &expr {
            Expr::Operand(OperandRef::RegisterField(RegisterRef::FromField(name))) => {
                let name = name.clone();
                change(&name, expr)
            }
            _ => expr.map_children(|child| apply(child, change)),
        }
    }
    for value in &mut instruction.forms[0].derived_values {
        value.value = apply(value.value.clone(), change);
    }
    for effect in &mut instruction.effects {
        let (guard, place) = match effect {
            Effect::WriteRegister {
                guard,
                register,
                value,
            } => {
                *value = value.map(|part| apply(part.clone(), change));
                (guard, register)
            }
            Effect::WriteMemory {
                guard,
                address,
                value,
                ..
            } => {
                *value = apply(value.clone(), change);
                (guard, address)
            }
        };
        for expr in [guard, place] {
            *expr = apply(expr.clone(), change);
        }
    }
}

/// Every calculation reads and writes `r0`, as in `add rb`.
fn accumulator(machine: &mut Machine, _: &mut Abi) {
    let is_fixed = |name: &str| name == "rd" || name == "ra";
    for instruction in &mut machine.isa.instructions {
        if !calculates(instruction) {
            continue;
        }
        change_register_fields(instruction, &|name, expr| match is_fixed(name) {
            true => fixed_register(Register(0), 4),
            false => expr,
        });
        for field in &mut instruction.forms[0].fields {
            if field.name.as_deref().is_some_and(is_fixed) {
                *field = InstructionField::constant("0000");
            }
        }
        let mut forms = machine.syntax.forms.iter_mut();
        let form = forms.find(|f| f.instruction == instruction.name).unwrap();
        form.operands.retain(|operand| !is_fixed(&operand.name));
        form.text = form.text.replace("$rd, $ra, ", "");
    }
}

/// Every register number counts from a window pointer, which calls move by four
/// registers.
fn register_windows(machine: &mut Machine, abi: &mut Abi) {
    let pointer = gpr(Register(17), 5);
    let read = || read_fixed_register(Register(17), 5, 32);
    for instruction in &mut machine.isa.instructions {
        change_register_fields(instruction, &|_, number| add(number, extract(read(), 3, 0)));
        if instruction.name.starts_with("call") {
            let next = add(read(), constant(4, 32));
            let slide = Effect::write_register(fixed_register(Register(17), 5), next);
            instruction.effects.push(slide);
        }
    }
    machine.isa.registers.push(pointer);
    let role = role("window", pointer, Preservation::Reserved);
    abi.registers.roles.push(role);
}

/// The effects still calculate with 32 bits. The generator must refuse the
/// registers before it looks at them.
fn wide_registers(machine: &mut Machine, abi: &mut Abi) {
    let isa = &mut machine.isa;
    let registers = &mut abi.registers;
    let ReturnAddress::Register(link) = &mut registers.return_address else {
        unreachable!("toymin has a link register")
    };
    let single = [
        &mut isa.sp.register,
        &mut isa.pc,
        &mut registers.stack_pointer,
        &mut registers.frame_pointer,
        link,
    ];
    let roles = registers.roles.iter_mut().map(|role| &mut role.register);
    let passed = abi.call.arguments.iter_mut().chain(&mut abi.call.results);
    let all = isa.registers.iter_mut().chain(single).chain(roles);
    for register in all.chain(passed) {
        register.width = 64;
    }
    abi.data.pointer = Layout::natural(8);
    abi.data.long = Layout::natural(8);
}

/// The same instruction, but nobody can say when it writes its registers, because a
/// value for this is missing.
pub fn with_unknown_guards(instruction: &Instruction) -> Instruction {
    let mut instruction = instruction.clone();
    for effect in &mut instruction.effects {
        if let Effect::WriteRegister { guard, .. } = effect {
            *guard = derived_value("missing");
        }
    }
    instruction
}
