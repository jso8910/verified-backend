//! Parts that the toy ISAs, the random generator and the rejected ISAs share.
use isa_abi::{
    Abi,
    call::{CallingConvention, EvenRegister},
    data::{DataModel, Layout},
    elf::{AddendStorage, ByteOrder, Elf, Formula, Patch, Range, Relocation},
    registers::{Preservation, RegisterRole, Registers, ReturnAddress},
};
use isa_spec::{
    instruction_semantics::{
        Effect, Expr, Register, add, add_carry_out, add_overflow, and_expr, arithmetic_shift_right,
        bool_const, concat, constant, derived_value, equal, extract, fixed_register,
        immediate_field, logical_shift_right, not_expr, or_expr, read_fixed_register, read_memory,
        register_field, select, shift_left, sign_extend, signed_less_than, sub, sub_carry_out,
        sub_overflow, unsigned_less_than, xor_expr, zero_extend,
    },
    isa_specification::{
        ArchitecturalRegister, ISA, Instruction, InstructionField, InstructionForm, StackDirection,
        StackPointer, dv,
    },
    machine::{Endianness, Machine},
    syntax::{AsmForm, Operand, OperandKind, Syntax},
};

pub type Op = fn(Expr, Expr) -> Expr;

/// How an operation sets the flags, on an ISA where it does.
#[derive(Clone, Copy)]
pub enum FlagRule {
    Add,
    Sub,
    /// Clears the carry and overflow flags.
    Logic,
}

pub const ALU: [(&str, Op, FlagRule); 8] = [
    ("add", add, FlagRule::Add),
    ("sub", sub, FlagRule::Sub),
    ("and", and_expr, FlagRule::Logic),
    ("or", or_expr, FlagRule::Logic),
    ("xor", xor_expr, FlagRule::Logic),
    (
        "sll",
        |a, b| shift_left(a, shift_amount(b)),
        FlagRule::Logic,
    ),
    (
        "srl",
        |a, b| logical_shift_right(a, shift_amount(b)),
        FlagRule::Logic,
    ),
    (
        "sra",
        |a, b| arithmetic_shift_right(a, shift_amount(b)),
        FlagRule::Logic,
    ),
];

pub const SET_IF_LESS: [(&str, Op, FlagRule); 2] = [
    (
        "slt",
        |a, b| zero_extend(signed_less_than(a, b), 32),
        FlagRule::Logic,
    ),
    (
        "sltu",
        |a, b| zero_extend(unsigned_less_than(a, b), 32),
        FlagRule::Logic,
    ),
];

/// An operation with an immediate, which is sign-extended if the `bool` is true.
pub type ImmediateOp = (&'static str, bool, Op, FlagRule);

pub const IMMEDIATES: [ImmediateOp; 6] = [
    ("addi", true, add, FlagRule::Add),
    ("andi", false, and_expr, FlagRule::Logic),
    ("ori", false, or_expr, FlagRule::Logic),
    ("xori", true, xor_expr, FlagRule::Logic),
    ("slti", true, SET_IF_LESS[0].1, FlagRule::Logic),
    ("sltiu", false, SET_IF_LESS[1].1, FlagRule::Logic),
];

/// The amount has five bits, so it is never too large.
pub const SHIFTS: [(&str, Op); 3] = [
    ("slli", shift_left),
    ("srli", logical_shift_right),
    ("srai", arithmetic_shift_right),
];

/// Bits in memory, and whether the value is sign-extended.
pub const LOADS: [(&str, u16, bool); 5] = [
    ("lb", 8, true),
    ("lbu", 8, false),
    ("lh", 16, true),
    ("lhu", 16, false),
    ("lw", 32, false),
];

pub const STORES: [(&str, u16); 3] = [("sb", 8), ("sh", 16), ("sw", 32)];

/// Branches that compare two registers.
pub const COMPARE_BRANCHES: [(&str, Op); 6] = [
    ("beq", equal),
    ("bne", |a, b| not_expr(equal(a, b))),
    ("blt", signed_less_than),
    ("bge", |a, b| not_expr(signed_less_than(a, b))),
    ("bltu", unsigned_less_than),
    ("bgeu", |a, b| not_expr(unsigned_less_than(a, b))),
];

/// Branches that test the flags.
pub const FLAG_BRANCHES: [(&str, fn(Flags) -> Expr); 10] = [
    ("beq", |f| f.read(f.z)),
    ("bne", |f| not_expr(f.read(f.z))),
    ("blt", |f| xor_expr(f.read(f.n), f.read(f.v))),
    ("bge", |f| not_expr(xor_expr(f.read(f.n), f.read(f.v)))),
    ("bcs", |f| f.read(f.c)),
    ("bcc", |f| not_expr(f.read(f.c))),
    ("bmi", |f| f.read(f.n)),
    ("bpl", |f| not_expr(f.read(f.n))),
    ("bvs", |f| f.read(f.v)),
    ("bvc", |f| not_expr(f.read(f.v))),
];

pub fn gpr(Register(identifier): Register, identifier_width: u8) -> ArchitecturalRegister {
    ArchitecturalRegister {
        identifier,
        identifier_width,
        width: 32,
    }
}

/// Registers 0 to `count - 1`.
pub fn gprs(count: u8, identifier_width: u8) -> Vec<ArchitecturalRegister> {
    let register = |id| gpr(Register(id), identifier_width);
    (0..count).map(register).collect()
}

pub fn c32(value: u32) -> Expr {
    constant(value.into(), 32)
}

pub fn zeros(width: usize) -> InstructionField {
    InstructionField::constant(&"0".repeat(width))
}

pub fn register_operand(name: &str, width: usize, read: bool, write: bool) -> InstructionField {
    let mut field = InstructionField::variable(name, width).merge_mode_uses();
    if read {
        field = field.register_read();
    }
    if write {
        field = field.register_write();
    }
    field
}

pub fn immediate(name: &str, width: usize) -> InstructionField {
    InstructionField::variable(name, width).immediate()
}

pub fn instruction(
    name: &str,
    fields: impl IntoIterator<Item = InstructionField>,
    effects: impl IntoIterator<Item = Effect>,
) -> Instruction {
    let form = InstructionForm::new("base").fields(fields);
    let width = form.fields.iter().map(|f| f.pattern.bits.len()).sum();
    Instruction::new(name, width).form(form).effects(effects)
}

/// A load or store of `width` bits. `effect` gets the address.
pub fn memory_access(
    name: &str,
    fields: impl IntoIterator<Item = InstructionField>,
    address: Expr,
    effect: impl Fn(Expr) -> Effect,
) -> Instruction {
    let mut access = instruction(name, fields, [effect(derived_value("addr"))]);
    access.forms[0].derived_values.push(dv("addr", address));
    access
}

pub fn extend(value: Expr, from_width: u16, signed: bool) -> Expr {
    match (from_width, signed) {
        (32, _) => value,
        (_, true) => sign_extend(value, 32),
        (_, false) => zero_extend(value, 32),
    }
}

pub fn load(address: Expr, width: u16, signed: bool) -> Expr {
    extend(read_memory(address, width), width, signed)
}

pub fn store(address: Expr, value: Expr, width: u16) -> Effect {
    let low = match width {
        32 => value,
        _ => extract(value, width - 1, 0),
    };
    Effect::write_memory(address, low, width)
}

/// Bits that an access of `width` bits leaves out of a scaled offset.
pub fn scale(width: u16) -> u16 {
    (width / 8).trailing_zeros() as u16
}

fn shift_amount(value: Expr) -> Expr {
    zero_extend(extract(value, 4, 0), 32)
}

/// The immediate in `fields`, most significant first, with `width` bits in all,
/// followed by `low_zeros` zeros.
pub fn immediate_value(fields: &[&str], width: u16, low_zeros: u16, signed: bool) -> Expr {
    let mut parts: Vec<Expr> = fields.iter().map(|field| immediate_field(field)).collect();
    if low_zeros > 0 {
        parts.push(constant(0, low_zeros));
    }
    let value = match parts.len() {
        1 => parts.remove(0),
        _ => concat(parts),
    };
    extend(value, width + low_zeros, signed)
}

#[derive(Clone, Copy)]
pub struct Pc {
    pub register: Register,
    pub id_width: u8,
    /// `Machine::pc_read_offset`.
    pub read_offset: u32,
}

impl Pc {
    pub fn read(self) -> Expr {
        read_fixed_register(self.register, self.id_width.into(), 32)
    }

    /// Jumps to `distance` from the value that reading the PC gives.
    pub fn jump(self, guard: Expr, distance: Expr) -> Effect {
        self.jump_to(guard, add(self.read(), distance))
    }

    pub fn jump_to(self, guard: Expr, target: Expr) -> Effect {
        let register = fixed_register(self.register, self.id_width.into());
        Effect::write_register_if(guard, register, target)
    }

    /// The address `bytes` after the start of the instruction.
    pub fn after(self, bytes: u32) -> Expr {
        add(self.read(), c32(bytes.wrapping_sub(self.read_offset)))
    }

    /// The operand for the distance that [`Self::jump`] adds.
    pub fn label<'a>(self, fields: impl IntoIterator<Item = &'a str>, low_zeros: u8) -> Operand {
        let offset = self.read_offset as i32;
        Operand::new("target", OperandKind::PcRelative { offset }, fields).low_zeros(low_zeros)
    }
}

#[derive(Clone, Copy)]
pub struct Flags {
    pub z: Register,
    pub n: Register,
    pub c: Register,
    pub v: Register,
    pub id_width: u8,
}

impl Flags {
    fn register(self, flag: Register) -> ArchitecturalRegister {
        ArchitecturalRegister {
            width: 1,
            ..gpr(flag, self.id_width)
        }
    }

    pub fn registers(self) -> [ArchitecturalRegister; 4] {
        [self.z, self.n, self.c, self.v].map(|flag| self.register(flag))
    }

    pub fn roles(self) -> Vec<RegisterRole> {
        let names = ["flag_z", "flag_n", "flag_c", "flag_v"];
        let roles = names.into_iter().zip(self.registers());
        roles
            .map(|(name, register)| role(name, register, Preservation::Caller))
            .collect()
    }

    fn read(self, flag: Register) -> Expr {
        read_fixed_register(flag, self.id_width.into(), 1)
    }

    /// Sets all four from `a`, `b` and the result of their operation. After a
    /// subtraction, the carry flag means that nothing was borrowed, as on ARM.
    pub fn set(self, rule: FlagRule, a: Expr, b: Expr, result: Expr) -> Vec<Effect> {
        let no = || bool_const(false);
        let (carry, overflow) = match rule {
            FlagRule::Add => (
                add_carry_out(a.clone(), b.clone(), no(), 32),
                add_overflow(a, b, no(), 32),
            ),
            FlagRule::Sub => (
                sub_carry_out(a.clone(), b.clone(), no(), 32),
                sub_overflow(a, b, no(), 32),
            ),
            FlagRule::Logic => (no(), no()),
        };
        let values = [
            (self.z, equal(result.clone(), c32(0))),
            (self.n, extract(result, 31, 31)),
            (self.c, carry),
            (self.v, overflow),
        ];
        let write = |(flag, value)| {
            Effect::write_register(fixed_register(flag, self.id_width.into()), value)
        };
        values.map(write).into()
    }
}

pub fn isa(
    registers: Vec<ArchitecturalRegister>,
    instructions: Vec<Instruction>,
    sp: ArchitecturalRegister,
    pc: Pc,
) -> ISA {
    ISA {
        registers,
        instructions,
        sp: StackPointer {
            register: sp,
            stack_size: 32,
            direction: StackDirection::Downwards,
        },
        pc: gpr(pc.register, pc.id_width),
    }
}

/// A little-endian machine with aligned accesses, no delay slots and the largest
/// instruction alignment that its sizes allow.
pub fn machine(name: &str, isa: ISA, pc: Pc, forms: Vec<AsmForm>) -> Machine {
    let sizes = isa.instructions.iter().map(|i| i.width / 8);
    let alignment = sizes.map(|bytes| 1 << bytes.trailing_zeros()).min();
    Machine {
        name: name.into(),
        isa,
        data_endianness: Endianness::Little,
        instruction_endianness: Endianness::Little,
        instruction_alignment: alignment.unwrap(),
        pc_read_offset: pc.read_offset,
        delay_slots: 0,
        delay_slot_exceptions: vec![],
        strict_alignment: true,
        syntax: Syntax {
            comment: "#".into(),
            forms,
            ..Default::default()
        },
        costs: vec![],
    }
}

/// The form of instruction `name`, whose operands follow its name as `text`.
pub fn form(name: &str, text: &str, operands: &[Operand]) -> AsmForm {
    let text = format!("{name} {text}");
    let operands = operands.iter().cloned();
    AsmForm::new(
        name.to_uppercase(),
        (name, "base"),
        text.trim_end(),
        operands,
    )
}

/// Forms that differ only in the name.
pub fn forms<'a>(
    names: impl IntoIterator<Item = &'a str>,
    text: &str,
    operands: &[Operand],
) -> Vec<AsmForm> {
    let names = names.into_iter();
    names.map(|name| form(name, text, operands)).collect()
}

/// A relocation of an instruction.
pub fn relocation(
    name: &str,
    number: u32,
    formula: Formula,
    range: Range,
    alignment: u32,
    patch: Patch,
) -> Relocation {
    Relocation {
        name: name.into(),
        number,
        formula,
        byte_order: ByteOrder::Instruction,
        range,
        alignment,
        patches: vec![patch],
        operator: None,
    }
}

pub fn role(
    name: impl Into<String>,
    register: ArchitecturalRegister,
    preservation: Preservation,
) -> RegisterRole {
    RegisterRole {
        register,
        name: name.into(),
        aliases: vec![],
        preservation,
    }
}

/// The registers with a fixed purpose.
pub struct Purposes {
    pub sp: ArchitecturalRegister,
    pub fp: ArchitecturalRegister,
    pub lr: ArchitecturalRegister,
    pub zero: Option<ArchitecturalRegister>,
}

/// Names `general` registers `r0` and up. A call may change only the return
/// address and the `caller_saved` ones.
pub fn registers(
    general: Vec<ArchitecturalRegister>,
    others: Vec<RegisterRole>,
    purposes: Purposes,
    caller_saved: impl Fn(u8) -> bool,
) -> Registers {
    let Purposes { sp, fp, lr, zero } = purposes;
    let general = general.into_iter().map(|register| {
        let id = register.identifier;
        let (alias, preservation) = match Some(register) {
            r if r == Some(sp) => (Some("sp"), Preservation::Reserved),
            r if r == zero => (Some("zero"), Preservation::Reserved),
            r if r == Some(fp) => (Some("fp"), Preservation::Callee),
            r if r == Some(lr) => (Some("lr"), Preservation::Caller),
            _ if caller_saved(id) => (None, Preservation::Caller),
            _ => (None, Preservation::Callee),
        };
        let mut role = role(format!("r{id}"), register, preservation);
        role.aliases.extend(alias.map(Into::into));
        role
    });
    Registers {
        roles: general.chain(others).collect(),
        stack_pointer: sp,
        return_address: ReturnAddress::Register(lr),
        frame_pointer: fp,
        constants: zero.into_iter().map(|register| (register, 0)).collect(),
    }
}

/// `relocations` gets the prefix of the relocations' names. Those of 1 to 3 are
/// for data.
pub fn abi(
    name: &str,
    machine_number: u16,
    registers: Registers,
    arguments: &[ArchitecturalRegister],
    results: &[ArchitecturalRegister],
    stack_alignment: u32,
    relocations: impl Fn(&str) -> Vec<Relocation>,
) -> Abi {
    let word = Layout::natural(4);
    let double = Layout::natural(8);
    // Only then can a function store variadic arguments aligned and in a row.
    let has_pairs = arguments.len().is_multiple_of(2);
    let prefix = format!("R_{}", name.to_uppercase());
    let data = [(1, 4), (2, 2), (3, 1)].map(|(number, size)| {
        let name = format!("{prefix}_{}", size * 8);
        Relocation::data(name, number, Formula::Absolute, size)
    });
    Abi {
        name: name.into(),
        registers,
        data: DataModel {
            char_signed: false,
            short: Layout::natural(2),
            int: word,
            long: word,
            long_long: double,
            pointer: word,
            float: word,
            double,
            long_double: double,
            wchar: word,
            wchar_signed: true,
            max_align: 8,
        },
        stack_alignment,
        call: CallingConvention {
            arguments: arguments.into(),
            results: results.into(),
            even_register: match has_pairs {
                true => EvenRegister::Always,
                false => EvenRegister::Never,
            },
            by_reference_above: Some(8),
            aggregates_by_reference: false,
            spilled_aggregates_by_reference: false,
            split_arguments: true,
            variadic_on_stack: false,
            max_stack_argument_alignment: if has_pairs { 8 } else { 4 },
            max_direct_scalar: 8,
            max_direct_aggregate: 8,
            returns_result_address: false,
            red_zone: 0,
        },
        elf: Elf {
            machine: machine_number,
            flags: 0,
            addends: AddendStorage::Record,
            relocations: data.into_iter().chain(relocations(&prefix)).collect(),
        },
    }
}

/// `value` unless the register in `field` is number 0, which reads as zero.
pub fn or_zero(field: &str, id_width: u16, value: Expr) -> Expr {
    select(
        equal(register_field(field), constant(0, id_width)),
        c32(0),
        value,
    )
}
