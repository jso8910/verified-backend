//! Small ISAs with features that RV32IM and OpenRISC lack.
use isa_abi::{
    Abi,
    elf::{Bits, ByteOrder, Formula, Patch, Range, Relocation},
    registers::{Preservation, RegisterRole, Registers, ReturnAddress},
};
use isa_spec::{
    instruction_semantics::*,
    isa_specification::*,
    machine::{Endianness, Machine},
    syntax::{AsmForm, Operand, OperandKind, Syntax},
};

pub const Z: u8 = 16;
pub const C: u8 = 17;

/// An instruction with one form, and its syntax.
pub struct Toy(pub Instruction, pub AsmForm);

/// `fields` lists constant bits, registers as `%name:width` and immediates as
/// `name:width`, most significant first. Each named field is an operand.
pub fn toy(name: &str, fields: &str, effects: Vec<Effect>) -> Toy {
    let mut form = InstructionForm::new("base");
    let mut operands = vec![];
    for field in fields.split_whitespace() {
        let Some((name, width)) = field.split_once(':') else {
            form = form.field(InstructionField::constant(field));
            continue;
        };
        let width = width.parse().unwrap();
        form = form.field(match name.strip_prefix('%') {
            Some(name) => {
                operands.push(Operand::register(name));
                InstructionField::variable(name, width).register_read()
            }
            None => {
                operands.push(Operand::immediate(name, true, [name]));
                InstructionField::variable(name, width).immediate()
            }
        });
    }
    let instruction = Instruction::new(name, form.width())
        .form(form)
        .effects(effects);
    let syntax = AsmForm::new(name.to_uppercase(), (name, "base"), "", []);
    Toy(instruction, syntax).operands(operands)
}

impl Toy {
    /// Replaces the operands, and writes them all after the mnemonic.
    pub fn operands(mut self, operands: Vec<Operand>) -> Self {
        let names = operands.iter().map(|o| format!("${}", o.name));
        self.1.text = format!("{} {}", self.0.name, names.collect::<Vec<_>>().join(", "));
        self.1.text = self.1.text.trim_end().into();
        self.1.operands = operands;
        self
    }

    /// Replaces the operand with this name.
    pub fn with(self, operand: Operand) -> Self {
        let mut operands = self.1.operands.clone();
        let old = operands.iter_mut().find(|o| o.name == operand.name);
        *old.expect("a known operand") = operand;
        self.operands(operands)
    }
}

pub fn label(name: &str, offset: i32, low_zeros: u8) -> Operand {
    Operand::new(name, OperandKind::PcRelative { offset }, [name]).low_zeros(low_zeros)
}

pub fn gpr(identifier: u8) -> ArchitecturalRegister {
    ArchitecturalRegister {
        identifier,
        identifier_width: 4,
        width: 32,
    }
}

pub fn flag(identifier: u8) -> ArchitecturalRegister {
    ArchitecturalRegister {
        identifier,
        identifier_width: 5,
        width: 1,
    }
}

pub fn c32(value: i32) -> Expr {
    constant(value as u32 as u128, 32)
}

pub fn field(name: &str) -> Expr {
    read_register_field(name, 32)
}

pub fn fixed(identifier: u8) -> Expr {
    read_fixed_register(Register(identifier), 4, 32)
}

pub fn set(name: &str, value: Expr) -> Effect {
    Effect::write_register(register_field(name), value)
}

pub fn set_fixed(identifier: u8, value: Expr) -> Effect {
    Effect::write_register(fixed_register(Register(identifier), 4), value)
}

pub fn set_fixed_if(guard: Expr, identifier: u8, value: Expr) -> Effect {
    Effect::write_register_if(guard, fixed_register(Register(identifier), 4), value)
}

pub fn read_flag(identifier: u8) -> Expr {
    read_fixed_register(Register(identifier), 5, 1)
}

pub fn set_flag(identifier: u8, value: Expr) -> Effect {
    Effect::write_register(fixed_register(Register(identifier), 5), value)
}

/// A signed immediate times 2 to the power of `zeros`.
pub fn signed(name: &str, zeros: u16) -> Expr {
    let value = immediate_field(name);
    let value = match zeros {
        0 => value,
        _ => concat([value, constant(0, zeros)]),
    };
    sign_extend(value, 32)
}

/// Relocation that writes `width` bits from bit `value_low` of the value.
pub fn relocation(
    name: &str,
    number: u32,
    formula: Formula,
    size: u8,
    bits: &[(u8, u8, u8)],
) -> Relocation {
    let width: u8 = bits.iter().map(|(_, _, width)| width).sum();
    let low = bits.iter().map(|(low, _, _)| *low).min().unwrap_or(0);
    let bits = bits
        .iter()
        .map(|&(value, field, width)| Bits::new(value, field, width));
    let is_distance = formula == Formula::PcRelative;
    Relocation {
        name: name.into(),
        number,
        formula,
        byte_order: ByteOrder::Instruction,
        range: if is_distance {
            Range::Signed(width + low)
        } else {
            Range::Wrapping
        },
        alignment: if is_distance { 1 << low } else { 1 },
        patches: vec![Patch::new(0, size, bits.collect())],
        operator: None,
    }
}

pub struct Target {
    pub machine: Machine,
    pub abi: Abi,
}

pub const PC: u8 = 15;
pub const LINK: u8 = 14;
pub const SP: u8 = 13;

/// r0 to r12 are free, r13 is the stack pointer, r14 the link register and r15
/// the PC, which is a general register.
pub fn target(name: &str, toys: Vec<Toy>, relocations: Vec<Relocation>) -> Target {
    let (instructions, forms) = toys.into_iter().map(|Toy(i, f)| (i, f)).unzip();
    let registers: Vec<_> = (0..16).map(gpr).chain([flag(Z), flag(C)]).collect();
    let roles = registers.iter().map(|&register| RegisterRole {
        register,
        name: match register.identifier {
            SP => "sp".into(),
            Z => "z".into(),
            C => "c".into(),
            id => format!("r{id}"),
        },
        aliases: vec![],
        preservation: match register.identifier {
            SP | PC => Preservation::Reserved,
            6..=11 => Preservation::Callee,
            _ => Preservation::Caller,
        },
    });
    // The data model and calling convention have no part in these tests.
    let mut abi = isa_or1k::abi::abi();
    abi.registers = Registers {
        roles: roles.collect(),
        stack_pointer: gpr(SP),
        return_address: ReturnAddress::Register(gpr(LINK)),
        frame_pointer: gpr(11),
        constants: vec![],
    };
    abi.call.arguments = (0..4).map(gpr).collect();
    abi.call.results = (0..2).map(gpr).collect();
    abi.elf.relocations = relocations;
    let machine = Machine {
        name: name.into(),
        isa: ISA {
            registers,
            instructions,
            sp: StackPointer {
                register: gpr(SP),
                stack_size: 0,
                direction: StackDirection::Downwards,
            },
            pc: gpr(PC),
        },
        data_endianness: Endianness::Big,
        instruction_endianness: Endianness::Big,
        instruction_alignment: 4,
        pc_read_offset: 0,
        delay_slots: 0,
        delay_slot_exceptions: vec![],
        strict_alignment: false,
        syntax: Syntax {
            comment: ";".into(),
            forms,
            ..Default::default()
        },
        costs: vec![],
    };
    Target { machine, abi }
}

impl Target {
    /// Replaces the instructions with these names.
    pub fn replace(&mut self, names: &[&str], toys: impl IntoIterator<Item = Toy>) {
        let instructions = &mut self.machine.isa.instructions;
        let forms = &mut self.machine.syntax.forms;
        instructions.retain(|i| !names.contains(&&*i.name));
        forms.retain(|f| !names.contains(&&*f.instruction));
        for Toy(instruction, form) in toys {
            instructions.push(instruction);
            forms.push(form);
        }
    }
}

/// A 16-bit little-endian ISA whose calls push the return address. PC reads give
/// the address plus 4. One instruction has 32 bits. The opcode is in the lowest
/// bits, which are stored first.
pub fn stack16() -> Target {
    let rs = || field("rs");
    let own = || sub(fixed(PC), c32(4));
    let push = |value| {
        vec![
            Effect::write_memory(sub(fixed(SP), c32(4)), value, 32),
            set_fixed(SP, sub(fixed(SP), c32(4))),
        ]
    };
    let far = |name: &str, opcode: &str, mut effects: Vec<Effect>| {
        effects.push(set_fixed(PC, add(fixed(PC), signed("target", 1))));
        toy(name, &format!("target:11 {opcode} 0101"), effects).with(label("target", 4, 1))
    };
    let mut toys = vec![
        // Not the best no-operation, because it is longer than another.
        toy("idle", "0000000000000000 0000 0001 0000 0111", vec![]),
        toy("mov", "0010 %rs:4 %rd:4 0000", vec![set("rd", rs())]),
        toy(
            "load",
            "%rd:4 %ra:4 %rb:4 0001",
            vec![set("rd", read_memory(add(field("ra"), field("rb")), 32))],
        ),
        // A shorter range than the next one.
        toy(
            "jump_near",
            "1000 target:8 0110",
            vec![set_fixed(PC, add(fixed(PC), signed("target", 1)))],
        )
        .with(label("target", 4, 1)),
        far("jump", "0", vec![]),
        far("call", "1", push(add(own(), c32(2)))),
        toy(
            "jump_register",
            "0100 0000 %rs:4 0110",
            vec![set_fixed(PC, rs())],
        ),
        toy(
            "ret",
            "0101 0000 0000 0110",
            vec![
                set_fixed(PC, read_memory(fixed(SP), 32)),
                set_fixed(SP, add(fixed(SP), c32(4))),
            ],
        ),
        toy("push", "0110 0000 %rs:4 0110", push(rs())),
        toy(
            "load_immediate",
            "imm:16 0000 0000 %rd:4 0111",
            vec![set("rd", signed("imm", 0))],
        ),
    ];
    let mut call_register = push(add(own(), c32(2)));
    call_register.push(set_fixed(PC, rs()));
    toys.push(toy("call_register", "0111 0000 %rs:4 0110", call_register));
    // Would move a label.
    let mut rounded = relocation("ROUNDED", 10, Formula::PcRelative, 2, &[(1, 5, 11)]);
    rounded.patches[0].rounding = 2;
    let relocations = vec![
        relocation("ABSOLUTE", 1, Formula::Absolute, 2, &[(1, 5, 11)]),
        relocation("JUMP", 2, Formula::PcRelative, 2, &[(1, 5, 11)]),
        // The same bits, but cut at another place. The one above is not a
        // distance.
        relocation("JUMP_PAGE", 3, Formula::PcRelative, 2, &[(12, 5, 11)]),
        relocation("IMMEDIATE", 4, Formula::Absolute, 4, &[(0, 16, 16)]),
        // The upper halfword of a little-endian instruction, on its own.
        Relocation {
            patches: vec![Patch::new(2, 2, vec![Bits::new(0, 0, 16)])],
            ..relocation("HALF", 5, Formula::Absolute, 2, &[])
        },
        // Patches the right bits, in the wrong order.
        relocation(
            "SWAPPED",
            6,
            Formula::Absolute,
            4,
            &[(8, 16, 8), (0, 24, 8)],
        ),
        rounded,
        // One bit less, and one bit more.
        relocation("SHORT", 7, Formula::Absolute, 4, &[(0, 16, 15)]),
        relocation("LONG", 8, Formula::Absolute, 4, &[(0, 15, 17)]),
        // Reaches beyond a 16-bit instruction.
        relocation("WIDE", 9, Formula::PcRelative, 4, &[(1, 5, 11)]),
    ];
    let mut target = target("stack16", toys, relocations);
    target.machine.data_endianness = Endianness::Little;
    target.machine.instruction_endianness = Endianness::Little;
    target.machine.instruction_alignment = 2;
    target.machine.pc_read_offset = 4;
    target.abi.registers.return_address = ReturnAddress::Stack { offset: 0 };
    target
}

/// `stack16` with an instruction that can leave registers with values that the manual does
/// not say: `z` in a case with two conditions, `c` always, and `r5` in one of two cases.
pub fn leaves_unknown() -> Target {
    let flag = |identifier: u8| fixed_register(Register(identifier), 5);
    let is_less = || unsigned_less_than(field("ra"), field("rb"));
    let is_zero = || equal(field("ra"), c32(0));
    let effects = vec![
        Effect::write_register_known_if(read_flag(C), is_less(), flag(Z), is_zero()),
        Effect::WriteRegister {
            guard: bool_const(true),
            register: flag(C),
            value: RegisterValue::unknown(1),
        },
        Effect::write_register_known_if(
            bool_const(true),
            is_zero(),
            fixed_register(Register(5), 4),
            add(field("rb"), c32(1)),
        ),
    ];
    let mut target = stack16();
    let fields = "%ra:4 %rb:4 0000 0000 0000 0011 0000 0111";
    target.replace(&[], [toy("leave", fields, effects)]);
    target
}

/// The plain ISA with `leave`, which leaves this register unknown if its field `imm` is
/// [`RARE`], and otherwise copies `%ra` to it. The form has these last 4 bits.
pub fn rare_unknown(last: &str, register: Expr) -> Target {
    let is_known = not_expr(equal(immediate_field("imm"), constant(RARE, 20)));
    let effect = Effect::write_register_known_if(bool_const(true), is_known, register, field("ra"));
    let mut toys = plain();
    let fields = format!("1000 %ra:4 imm:20 {last}");
    toys.push(toy("leave", &fields, vec![effect]));
    target("plain", toys, vec![])
}

/// One of 2^20 numbers, so random tests hardly ever have it.
pub const RARE: u128 = 0x54321;

/// A 32-bit big-endian ISA with two delay slots after most transfers.
pub fn slots2() -> Target {
    let calculate = |name: &str, opcode: &str, value: Expr| {
        toy(
            name,
            &format!("0000 {opcode} %rd:4 %ra:4 %rb:4 000000000000"),
            vec![set("rd", value)],
        )
    };
    let (a, b) = (|| field("ra"), || field("rb"));
    let target_address = || add(fixed(PC), signed("target", 2));
    // Clears two bits, as if the low bits of an address selected a mode.
    let jump_target = || {
        let sum = add(add(a(), signed("offset", 0)), c32(8));
        and_expr(sum, c32(!3))
    };
    let magnitude = || zero_extend(immediate_field("magnitude"), 32);
    let address = || {
        let positive = add(a(), magnitude());
        select(field_is("up", 1, 1), positive, sub(a(), magnitude()))
    };
    let byte = read_memory(add(a(), zero_extend(immediate_field("offset"), 32)), 8);
    let limit = || immediate_field("limit");
    let nested = select(
        unsigned_less_than(limit(), constant(4, 12)),
        select(unsigned_less_than(constant(8, 12), limit()), fixed(5), a()),
        b(),
    );
    let offset = || Operand::new("offset", OperandKind::SignMagnitude, ["up", "magnitude"]);
    let branch = |name: &str, opcode: &str, taken: Expr| {
        toy(
            name,
            &format!("0010 {opcode} %ra:4 %rb:4 target:16"),
            vec![set_fixed_if(taken, PC, target_address())],
        )
        .with(label("target", 0, 2))
    };
    let less = || signed_less_than(a(), b());
    let not_zero = || not_expr(equal(a(), c32(0)));
    let choice = equal(immediate_field("cond"), constant(2, 2));
    let mut by_choice = toy(
        "choose",
        "1011 cond:2 00 %rd:4 %ra:4 %rb:4 000000000000",
        vec![set("rd", select(choice, b(), a()))],
    );
    by_choice.0.forms[0].when = field_in("cond", ["0x", "10"]);
    let toys = vec![
        calculate("add", "0000", add(a(), b())),
        calculate("select", "0010", select(read_flag(Z), a(), b())),
        // A value that depends on whether two operands are equal.
        calculate(
            "same",
            "0011",
            select(
                equal(immediate_field("ra"), immediate_field("rb")),
                c32(1),
                a(),
            ),
        ),
        toy(
            "load",
            "0001 000 up:1 %rd:4 %ra:4 magnitude:16",
            vec![set("rd", read_memory(address(), 32))],
        )
        .operands(vec![
            Operand::register("rd"),
            Operand::register("ra"),
            offset(),
        ]),
        toy(
            "load_unsigned",
            "0001 0110 %rd:4 %ra:4 offset:16",
            vec![set("rd", zero_extend(byte, 32))],
        )
        .with(Operand::immediate("offset", false, ["offset"])),
        // No operand value leads to the read of r5.
        toy(
            "nested",
            "0001 1000 %rd:4 %ra:4 %rb:4 limit:12",
            vec![set("rd", nested)],
        ),
        // Also moves the base register, but a loaded value wins.
        toy(
            "load_update",
            "0001 001 up:1 %rd:4 %ra:4 magnitude:16",
            vec![
                set("rd", read_memory(a(), 32)),
                Effect::write_register_if(
                    not_expr(equal(register_field("rd"), register_field("ra"))),
                    register_field("ra"),
                    address(),
                ),
            ],
        )
        .operands(vec![
            Operand::register("rd"),
            Operand::register("ra"),
            offset(),
        ]),
        // The address has this shape only when the load happens.
        toy(
            "load_else",
            "0001 1001 %rd:4 %ra:4 0000000000000000",
            vec![Effect::write_register_if(
                read_flag(Z),
                register_field("rd"),
                read_memory(select(read_flag(Z), add(a(), c32(8)), a()), 32),
            )],
        ),
        // Loads only if the flag is set.
        toy(
            "load_if",
            "0001 0100 %rd:4 %ra:4 0000000000000000",
            vec![Effect::write_register_if(
                read_flag(Z),
                register_field("rd"),
                read_memory(add(a(), c32(-4)), 32),
            )],
        ),
        branch("blt", "0000", less()),
        // Reads rb for one value of the first operand only.
        by_choice,
        // Unconditional, but by two effects.
        toy(
            "jump_twice",
            "1000 target:28",
            vec![
                set_fixed_if(read_flag(Z), PC, target_address()),
                set_fixed_if(not_expr(read_flag(Z)), PC, target_address()),
            ],
        )
        .with(label("target", 0, 2)),
        // Rounds the target down to an instruction address.
        toy(
            "jump_rounded",
            "1001 target:28",
            vec![set_fixed(
                PC,
                and_expr(add(fixed(PC), signed("target", 1)), c32(!3)),
            )],
        )
        .with(label("target", 0, 1)),
        // Writes a register when it jumps, but not with the return address.
        toy(
            "count_down",
            "1010 %rd:4 %ra:4 0000 target:16",
            vec![
                Effect::write_register_if(not_zero(), register_field("rd"), sub(a(), c32(1))),
                set_fixed_if(not_zero(), PC, target_address()),
            ],
        )
        .with(label("target", 0, 2)),
        toy(
            "jump_link",
            "0100 0000 %rd:4 %ra:4 offset:16",
            vec![
                set("rd", add(fixed(PC), c32(12))),
                set_fixed(PC, jump_target()),
            ],
        ),
        toy(
            "jump_plain",
            "0100 0001 0000 %ra:4 offset:16",
            vec![set_fixed(PC, jump_target())],
        ),
        toy(
            "call",
            "0101 target:28",
            vec![
                set_fixed(LINK, add(fixed(PC), c32(12))),
                set_fixed(PC, add(fixed(PC), signed("target", 2))),
            ],
        )
        .with(label("target", 0, 2)),
        // One slot, and the return address is that of the second instruction.
        toy(
            "call_short",
            "0110 target:28",
            vec![
                set_fixed(LINK, add(fixed(PC), c32(8))),
                set_fixed(PC, add(fixed(PC), signed("target", 2))),
            ],
        )
        .with(label("target", 0, 2)),
        toy("nothing", "0111 0000000000000000000000000000", vec![]),
    ];
    let relocations = vec![
        relocation("CALL", 1, Formula::PcRelative, 4, &[(2, 0, 28)]),
        // The low halfword of a big-endian instruction, on its own.
        Relocation {
            patches: vec![Patch::new(2, 2, vec![Bits::new(2, 0, 16)])],
            ..relocation("BRANCH", 2, Formula::PcRelative, 2, &[(2, 0, 16)])
        },
        // At the wrong end.
        relocation("HIGH", 3, Formula::PcRelative, 2, &[(2, 0, 16)]),
    ];
    let mut target = target("slots2", toys, relocations);
    target.machine.delay_slots = 2;
    target.machine.delay_slot_exceptions = vec![("call_short".into(), 1)];
    target
}

/// General registers and a flag whose numbers all have five bits. The operands
/// can name only the general registers.
pub fn shared_numbers() -> Target {
    let register = |identifier| ArchitecturalRegister {
        identifier,
        identifier_width: 5,
        width: if identifier < Z { 32 } else { 1 },
    };
    let read = |identifier| {
        let ArchitecturalRegister { width, .. } = register(identifier);
        read_fixed_register(Register(identifier), 5, width.into())
    };
    let write_if = |guard, identifier, value| {
        Effect::write_register_if(guard, fixed_register(Register(identifier), 5), value)
    };
    let write = |identifier, value| write_if(bool_const(true), identifier, value);
    let (a, b) = (|| field("ra"), || field("rb"));
    let there = || add(read(PC), signed("target", 2));
    // The highest bit of each register operand is 0.
    let low = |mut toy: Toy| {
        let operands = toy.1.operands.iter();
        let registers = operands.filter(|o| o.kind == OperandKind::Register);
        toy.0.forms[0].when = and(registers.map(|o| field_in(&o.name, ["0xxxx"])));
        toy
    };
    let toys = vec![
        low(toy(
            "add",
            "00000 %rd:5 %ra:5 %rb:5 000000000000",
            vec![
                set("rd", add(a(), b())),
                write(Z, equal(add(a(), b()), c32(0))),
            ],
        )),
        low(toy(
            "choose",
            "00001 %rd:5 %ra:5 %rb:5 000000000000",
            vec![set("rd", select(read(Z), a(), b()))],
        )),
        low(toy(
            "load",
            "00010 %rd:5 %ra:5 00000000000000000",
            vec![Effect::write_register_if(
                read(Z),
                register_field("rd"),
                read_memory(a(), 32),
            )],
        )),
        low(toy(
            "store",
            "00011 %ra:5 %rb:5 00000000000000000",
            vec![Effect::write_memory(a(), b(), 32)],
        )),
        toy("nothing", "00100 000000000000000000000000000", vec![]),
        toy("jump", "00101 target:27", vec![write(PC, there())]).with(label("target", 0, 2)),
        toy(
            "call",
            "00110 target:27",
            vec![write(LINK, add(read(PC), c32(4))), write(PC, there())],
        )
        .with(label("target", 0, 2)),
        low(toy(
            "branch",
            "00111 %ra:5 %rb:5 target:17",
            vec![write_if(and_expr(equal(a(), b()), read(Z)), PC, there())],
        )
        .with(label("target", 0, 2))),
        low(toy(
            "jump_register",
            "01000 %ra:5 0000000000000000000000",
            vec![write(PC, a())],
        )),
    ];
    let mut target = target("shared", toys, vec![]);
    let isa = &mut target.machine.isa;
    isa.registers = (0..=Z).map(register).collect();
    isa.pc = register(PC);
    isa.sp.register = register(SP);
    let registers = &mut target.abi.registers;
    registers.roles.retain(|role| role.register.identifier <= Z);
    for role in &mut registers.roles {
        role.register = register(role.register.identifier);
    }
    registers.stack_pointer = register(SP);
    registers.return_address = ReturnAddress::Register(register(LINK));
    registers.frame_pointer = register(11);
    target.abi.call.arguments = (0..4).map(register).collect();
    target.abi.call.results = (0..2).map(register).collect();
    target
}

/// Three-operand calculations and jumps through `%r`, without memory access.
/// Tests of refusals change one thing about it.
pub fn plain() -> Vec<Toy> {
    let (a, b) = (|| field("ra"), || field("rb"));
    vec![
        toy(
            "add",
            "0000 %rd:4 %ra:4 %rb:4 0000000000000000",
            vec![set("rd", add(a(), b()))],
        ),
        toy("nothing", "0001 0000000000000000000000000000", vec![]),
        toy(
            "jump",
            "0010 target:28",
            vec![set_fixed(PC, add(fixed(PC), signed("target", 2)))],
        )
        .with(label("target", 0, 2)),
        toy(
            "call",
            "0011 target:28",
            vec![
                set_fixed(LINK, add(fixed(PC), c32(4))),
                set_fixed(PC, add(fixed(PC), signed("target", 2))),
            ],
        )
        .with(label("target", 0, 2)),
        toy(
            "jump_register",
            "0100 %ra:4 000000000000000000000000",
            vec![set_fixed(PC, a())],
        ),
    ]
}
