//! Valid ISAs with random encodings, for assembler and disassembler tests.
//!
//! Each generated machine varies byte orders, instruction widths (16, 32, 48,
//! 64), alignment, delay slots, PC read offset, register count, field layout,
//! immediate splitting/ordering/signedness/scaling, constant fields and
//! predicates (`FieldEq` / `FieldIn`).
//!
//! Each instruction gets an opcode that no other opcode starts with, stored in
//! the first bits of the first byte. So no two encodings overlap, even if their
//! sizes differ.
use isa_spec::{
    bit::BitPattern,
    instruction_semantics::{
        Effect, Register, add, derived_value, field_is, fixed_register, read_fixed_register,
        read_register_field, register_field, select,
    },
    isa_specification::{Instruction, InstructionField, dv, field_eq, field_in},
    machine::{Endianness, Machine},
    syntax::{AsmForm, Operand, OperandKind},
};
use rand::{prelude::*, rngs::StdRng};

use crate::common::{self, *};

const WIDTHS: [usize; 4] = [16, 32, 48, 64];
/// Leaves room for operands in 16 bits.
const MAX_OPCODE_BITS: usize = 6;

/// `count` bit strings of which none starts with another.
fn prefix_codes(rng: &mut StdRng, count: usize) -> Vec<String> {
    let mut codes = vec![String::new()];
    while codes.len() < count {
        let index = rng.random_range(0..codes.len());
        if codes[index].len() < MAX_OPCODE_BITS {
            let code = codes.swap_remove(index);
            codes.extend([format!("{code}0"), format!("{code}1")]);
        }
    }
    codes
}

/// Splits `total` into `parts` numbers above zero.
fn partition(rng: &mut StdRng, total: usize, parts: usize) -> Vec<usize> {
    let mut sizes = vec![1; parts];
    for _ in parts..total {
        *sizes.choose_mut(rng).unwrap() += 1;
    }
    sizes
}

/// The parts of one instruction chosen so far.
struct Body {
    /// Bits that no field uses yet.
    free: usize,
    fields: Vec<InstructionField>,
    operands: Vec<Operand>,
}

impl Body {
    fn push(&mut self, field: InstructionField) {
        self.free -= field.pattern.bits.len();
        self.fields.push(field);
    }
}

/// An instruction that calculates with all of its operands.
fn random_instruction(
    rng: &mut StdRng,
    name: &str,
    width: usize,
    opcode: &str,
    order: Endianness,
    id_width: usize,
) -> (Instruction, AsmForm) {
    let mut body = Body {
        free: width - opcode.len(),
        fields: vec![],
        operands: vec![],
    };
    let registers = rng.random_range(0..=(body.free / id_width).min(2));
    for (name, read, write) in [("rd", registers == 1, true), ("rs", true, false)]
        .into_iter()
        .take(registers)
    {
        body.push(register_operand(name, id_width, read, write));
        body.operands.push(Operand::register(name));
    }

    // A field with one or two allowed values. Two have names in assembly.
    let mut when = None;
    let mut fixed = None;
    let mut mode = None;
    if body.free >= 2 && rng.random_ratio(1, 3) {
        let width = rng.random_range(1..=body.free.min(3));
        body.push(InstructionField::variable("mode", width));
        let binary = |value: u32| format!("{value:0width$b}");
        let count = 1 << width;
        let first = rng.random_range(0..count);
        if width >= 2 && rng.random() {
            let second = (first + rng.random_range(1..count)) % count;
            when = Some(field_in("mode", [binary(first), binary(second)]));
            let names = vec![(first, "a".into()), (second, "b".into())];
            let operand = Operand::new("mode", OperandKind::Names(names), ["mode"]);
            body.operands.push(operand);
            mode = Some(field_is("mode", first.into(), width as u16));
        } else {
            when = Some(field_eq("mode", &binary(first)));
            fixed = Some(("mode".into(), BitPattern::parse(&binary(first))));
        }
    }

    // A scaled immediate in up to three fields.
    let mut derived = None;
    if body.free >= 2 && rng.random_ratio(3, 4) {
        let low_zeros = rng.random_range(0..=2);
        let width = rng.random_range(2..=body.free.min(32 - usize::from(low_zeros)));
        let signed = rng.random();
        let parts = rng.random_range(1..=width.min(3));
        let names = &["imm0", "imm1", "imm2"][..parts];
        for (name, width) in names.iter().zip(partition(rng, width, parts)) {
            body.push(immediate(name, width));
        }
        let value = immediate_value(names, width as u16, low_zeros.into(), signed);
        derived = Some(dv("imm", value));
        let operand = Operand::immediate("imm", signed, names.iter().copied());
        body.operands.push(operand.low_zeros(low_zeros));
    }

    if body.free > 0 {
        let parts = rng.random_range(1..=body.free.min(2));
        for width in partition(rng, body.free, parts) {
            let bits: String = (0..width)
                .map(|_| *['0', '1'].choose(rng).unwrap())
                .collect();
            body.push(InstructionField::constant(&bits));
        }
    }

    // The opcode goes at the first bits of the first stored byte.
    let Body {
        mut fields,
        operands,
        ..
    } = body;
    fields.shuffle(rng);
    match order {
        Endianness::Big => fields.insert(0, InstructionField::constant(opcode)),
        Endianness::Little => {
            let reversed: String = opcode.chars().rev().collect();
            fields.push(InstructionField::constant(&reversed));
        }
    }

    // The stack pointer replaces a missing register, but an instruction
    // without operands does nothing.
    let sp = stack_pointer(id_width);
    let mut value = match registers {
        0 => read_fixed_register(sp, id_width as u16, 32),
        1 => read_register_field("rd", 32),
        _ => read_register_field("rs", 32),
    };
    if derived.is_some() {
        value = ALU.choose(rng).unwrap().1(value, derived_value("imm"));
    }
    if let Some(is_first) = mode {
        value = select(is_first, value.clone(), add(value, c32(1)));
    }
    let destination = match registers {
        0 => fixed_register(sp, id_width as u16),
        _ => register_field("rd"),
    };
    let effect = Effect::write_register(destination, value);
    let effect = (!operands.is_empty()).then_some(effect);

    let mut instruction = instruction(name, fields, effect);
    instruction.forms[0].derived_values.extend(derived);
    if let Some(when) = when {
        instruction.forms[0].when = when;
    }
    let placeholders: Vec<_> = operands.iter().map(|o| format!("${}", o.name)).collect();
    let mut form = form(name, &placeholders.join(", "), &operands);
    form.fixed.extend(fixed);
    (instruction, form)
}

/// The last general register.
fn stack_pointer(id_width: usize) -> Register {
    Register((1 << id_width) - 1)
}

/// The same `seed` always gives the same machine.
pub fn machine(seed: u64) -> Machine {
    let mut rng = StdRng::seed_from_u64(seed);
    let rng = &mut rng;
    let orders = [Endianness::Little, Endianness::Big];
    let instruction_endianness = *orders.choose(rng).unwrap();
    let count = rng.random_range(1..=WIDTHS.len());
    let widths: Vec<usize> = WIDTHS.sample(rng, count).copied().collect();
    let id_width = rng.random_range(2..=5);

    let count = rng.random_range(6..=12);
    let codes = prefix_codes(rng, count);
    let instructions = codes.iter().enumerate().map(|(index, code)| {
        let (name, width) = (format!("op{index}"), *widths.choose(rng).unwrap());
        random_instruction(rng, &name, width, code, instruction_endianness, id_width)
    });
    let (instructions, forms): (Vec<_>, Vec<_>) = instructions.unzip();

    let registers = gprs(1 << id_width, id_width as u8);
    let sp = gpr(stack_pointer(id_width), id_width as u8);
    let pc = Pc {
        register: Register(1 << id_width),
        id_width: id_width as u8 + 1,
        read_offset: *[0, 4, 8].choose(rng).unwrap(),
    };
    let isa = isa(registers, instructions, sp, pc);
    let mut machine = common::machine(&format!("rand{seed}"), isa, pc, forms);
    machine.data_endianness = *orders.choose(rng).unwrap();
    machine.instruction_endianness = instruction_endianness;
    let largest = machine.instruction_alignment;
    let alignments = [2, 4, 8].into_iter().filter(|a| *a <= largest);
    machine.instruction_alignment = alignments.choose(rng).unwrap();
    machine.delay_slots = rng.random_range(0..=2);
    machine.strict_alignment = rng.random();
    machine.syntax.comment = ";".into();
    machine.syntax.immediate_prefix = (*["", "#"].choose(rng).unwrap()).into();
    machine
}
