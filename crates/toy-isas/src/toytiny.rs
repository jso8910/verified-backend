//! Four registers and values of two bits, to try everything that a rule can do.
//!
//! No compiler is built for this ISA. It is for a test of the prover, which tries
//! every choice of registers and all inputs for short rules. So most instructions
//! do something else for certain registers: [`ODD`] lists them. No real ISA should
//! have so many of them, but a prover must see each one.
//!
//! An instruction only looks at the lowest two bits of what it reads, and leaves
//! zeros above them. So the four numbers 0 to 3 are all that a value can be.
//!
//! Encoding table (16 bits, MSB first):
//! - `00` `op:5` `rd:3` `ra:3` `rb:3`  the instructions of [`ODD`]
//! - `01` `0:8` `rd:3` `ra:3`          `mov`
//! - `10` `op:4` `imm:10`              `nop`, `j`, `call`, `ret`
//! - `11` `op:4` `0:7` `ra:3`          `jr`, `callr`
//!
//! The first bit of `rd`, `ra` and `rb` is 0, so they name `r0` to `r3`. Only those of
//! `ign_sp` and `cmp_sp` can also name `sp` and `lr`, but not `r0` and `r1`.
//! `flg_a1` also writes a flag, for two results in one register that nobody reads.
//!
//! [`machine_with_zero`] and [`abi_with_zero`] are a second ISA, in which `r1` is always
//! 0. It has [`WITH_ZERO`] in place of the instructions that write `r1` by themselves.
use isa_abi::{
    Abi,
    elf::{Bits, Formula, Patch, Range},
    registers::Preservation,
};
use isa_spec::{
    instruction_semantics::{
        Effect, Expr, OperandRef, Register, add, bool_const, constant, equal, extract,
        fixed_register, not_expr, read_fixed_register, read_register_field, register_field, select,
        sub, zero_extend,
    },
    isa_specification::{ArchitecturalRegister, Instruction, InstructionField, Predicate, c},
    machine::Machine,
    syntax::Operand,
};

use crate::common::{self, *};

const FP: Register = Register(3);
/// One bit. No instruction reads it.
const FLAG: Register = Register(5);
const SP: Register = Register(6);
const LR: Register = Register(7);
const PC: Pc = Pc {
    register: Register(4),
    id_width: ID_WIDTH,
    read_offset: 0,
};
const ID_WIDTH: u8 = 3;
/// The register that some instructions treat differently, read or write by
/// themselves.
const SPECIAL: Register = Register(1);

/// When an instruction does something else.
#[derive(Clone, Copy, Debug)]
pub enum When {
    Never,
    /// Two operands are the same register.
    Same(&'static str, &'static str),
    /// An operand is `r1`.
    IsR1(&'static str),
}

/// How an instruction uses its operands and `r1`.
#[derive(Clone, Copy, Debug)]
pub enum Kind {
    /// `rd = ra - rb`
    Plain,
    /// `rd = ra - rb`, where `rd` and `ra` must be different registers.
    Distinct,
    /// `rd = ra - rb`, where `rb` can only be `r2` or `r3`.
    Narrow,
    /// The same, where `ra` can only be `r2` or `r3`.
    NarrowFirst,
    /// `rd = ra - rb`, and [`FLAG`] says whether `ra` and `rb` hold the same number.
    WritesFlag,
    /// `rd = rd + rb - ra`
    Accumulate,
    /// `rd = ra - rb`, but it also reads the old value of `rd`.
    Ignore,
    /// `rd = rd`, but it also reads `ra`. Both can only be `r2`, `r3`, `sp` or `lr`.
    NamesSp,
    /// `rd = rd`, but it also reads the others and `r1`. If `rb` is `r1`, then
    /// `rd = rd + ra - r1`. `rd` and `ra` can only be `r2`, `r3`, `sp` or `lr`.
    ComparesSp,
    /// `rd = ra - r1`
    ReadsR1,
    /// `rd = rd + ra - r1`
    AccumulateR1,
    /// `r1 = ra - rb`
    WritesR1,
    /// `rd = ra + rb`, and one more in its odd case.
    Add,
}

/// The instructions that do something else for certain registers. There, the result
/// is the last operand, and not what [`Kind`] says, except for [`Kind::ComparesSp`] and
/// [`Kind::Add`].
pub const ODD: [(&str, Kind, When); 27] = [
    ("sub", Kind::Plain, When::Never),
    ("sub_ab", Kind::Plain, When::Same("ra", "rb")),
    ("sub_da", Kind::Plain, When::Same("rd", "ra")),
    ("sub_db", Kind::Plain, When::Same("rd", "rb")),
    ("sub_a1", Kind::Plain, When::IsR1("ra")),
    ("sub_b1", Kind::Plain, When::IsR1("rb")),
    ("sub_d1", Kind::Plain, When::IsR1("rd")),
    ("dis_db", Kind::Distinct, When::Same("rd", "rb")),
    ("dis_ab", Kind::Distinct, When::Same("ra", "rb")),
    ("nar_ab", Kind::Narrow, When::Same("ra", "rb")),
    ("acc", Kind::Accumulate, When::Never),
    ("acc_ab", Kind::Accumulate, When::Same("ra", "rb")),
    ("acc_da", Kind::Accumulate, When::Same("rd", "ra")),
    ("acc_a1", Kind::Accumulate, When::IsR1("ra")),
    ("acc_d1", Kind::Accumulate, When::IsR1("rd")),
    ("ign_db", Kind::Ignore, When::Same("rd", "rb")),
    ("ign_d1", Kind::Ignore, When::IsR1("rd")),
    ("ign_sp", Kind::NamesSp, When::Never),
    ("cmp_sp", Kind::ComparesSp, When::IsR1("rb")),
    ("rd1_a1", Kind::ReadsR1, When::IsR1("ra")),
    ("rd1_da", Kind::ReadsR1, When::Same("rd", "ra")),
    ("acr_a1", Kind::AccumulateR1, When::IsR1("ra")),
    ("acr_da", Kind::AccumulateR1, When::Same("rd", "ra")),
    ("wr1_ab", Kind::WritesR1, When::Same("ra", "rb")),
    ("wr1_a1", Kind::WritesR1, When::IsR1("ra")),
    ("nar_ba", Kind::NarrowFirst, When::Same("ra", "rb")),
    ("flg_a1", Kind::WritesFlag, When::IsR1("ra")),
];

/// Only for the ISA in which `r1` is always 0.
pub const WITH_ZERO: [(&str, Kind, When); 2] = [
    ("add", Kind::Add, When::IsR1("ra")),
    ("add_b1", Kind::Add, When::IsR1("rb")),
];

/// The instructions of [`ODD`] that both ISAs have, and the additional ones.
pub fn odd_with_zero() -> impl Iterator<Item = (&'static str, Kind, When)> {
    let both = ODD
        .into_iter()
        .filter(|(_, kind, _)| !matches!(kind, Kind::WritesR1));
    both.chain(WITH_ZERO)
}

/// The lowest two bits of a register.
fn low(value: Expr) -> Expr {
    zero_extend(extract(value, 1, 0), 32)
}

fn read(field: &str) -> Expr {
    low(read_register_field(field, 32))
}

fn number_of(field: &str) -> Expr {
    Expr::Operand(OperandRef::ImmediateField(field.into()))
}

/// A register number that starts with these bits.
fn operand(name: &str, start: &'static str, read: bool, write: bool) -> InstructionField {
    let mut field = register_operand(name, ID_WIDTH.into(), read, write);
    let start = c(start).pattern.bits;
    field.pattern.bits[..start.len()].clone_from_slice(&start);
    field
}

/// Writes `rd`, unless that is `r1` and always 0.
fn write_rd(value: Expr, has_zero: bool) -> Effect {
    let is_zero = equal(
        register_field("rd"),
        constant(SPECIAL.0.into(), ID_WIDTH.into()),
    );
    match has_zero {
        true => Effect::write_register_if(not_expr(is_zero), register_field("rd"), value),
        false => Effect::write_register(register_field("rd"), value),
    }
}

fn odd(number: usize, (name, kind, when): (&str, Kind, When), has_zero: bool) -> Instruction {
    let width = ID_WIDTH.into();
    let r1 = || low(read_fixed_register(SPECIAL, width, 32));
    let source = |name| operand(name, "0", true, false);
    let destination = |read| operand("rd", "0", read, true);
    let none = || zeros(width.into());
    let narrow = |name| operand(name, "01", true, false);
    let a = match kind {
        Kind::NarrowFirst => narrow("ra"),
        _ => source("ra"),
    };
    let b = match kind {
        Kind::Narrow => narrow("rb"),
        _ => source("rb"),
    };
    let (rd, rb, usual, last) = match kind {
        Kind::Plain | Kind::Distinct | Kind::Narrow | Kind::NarrowFirst | Kind::WritesFlag => {
            (destination(false), b, sub(read("ra"), read("rb")), "rb")
        }
        Kind::Add => (destination(false), b, add(read("ra"), read("rb")), "rb"),
        Kind::Accumulate => {
            let sum = add(read("rd"), read("rb"));
            (destination(true), b, sub(sum, read("ra")), "rb")
        }
        Kind::Ignore => {
            let nothing = sub(read("rd"), read("rd"));
            let usual = add(sub(read("ra"), read("rb")), nothing);
            (destination(true), b, usual, "rb")
        }
        Kind::NamesSp => {
            let nothing = sub(read("ra"), read("ra"));
            let rd = register_operand("rd", width.into(), true, true);
            (rd, none(), add(read("rd"), nothing), "ra")
        }
        Kind::ComparesSp => {
            let rd = register_operand("rd", width.into(), true, true);
            let nothing = sub(read("rb"), read("rb"));
            (rd, b, add(read("rd"), nothing), "rb")
        }
        Kind::ReadsR1 => (destination(false), none(), sub(read("ra"), r1()), "ra"),
        Kind::AccumulateR1 => {
            let sum = add(read("rd"), read("ra"));
            (destination(true), none(), sub(sum, r1()), "ra")
        }
        Kind::WritesR1 => (none(), b, sub(read("ra"), read("rb")), "rb"),
    };
    let is_odd = match when {
        When::Never => bool_const(false),
        When::Same(a, b) => equal(number_of(a), number_of(b)),
        When::IsR1(field) => equal(number_of(field), constant(SPECIAL.0.into(), width)),
    };
    let value = match when {
        When::Never => low(usual),
        _ if let Kind::ComparesSp = kind => {
            let sum = add(read("rd"), read("ra"));
            select(is_odd, low(sub(sum, r1())), low(usual))
        }
        _ if let Kind::Add = kind => {
            let more = add(usual.clone(), constant(1, 32));
            select(is_odd, low(more), low(usual))
        }
        _ => select(is_odd, read(last), low(usual)),
    };
    let write = match kind {
        Kind::WritesR1 => Effect::write_register(fixed_register(SPECIAL, width), value),
        _ => write_rd(value, has_zero),
    };
    let opcode = InstructionField::constant(&format!("{number:05b}"));
    let mut fields = [c("00"), opcode, rd, a, rb];
    if let Kind::NamesSp | Kind::ComparesSp = kind {
        fields[3] = register_operand("ra", width.into(), true, false);
        // Those have the numbers 2, 3, 6 and 7.
        for field in &mut fields[2..4] {
            field.pattern.bits[1] = c("1").pattern.bits[0].clone();
        }
    }
    let mut effects = vec![write];
    if let Kind::WritesFlag = kind {
        let flag = fixed_register(FLAG, width);
        let is_equal = equal(read("ra"), read("rb"));
        effects.push(Effect::write_register(flag, is_equal));
    }
    let mut instruction = instruction(name, fields, effects);
    if let Kind::Distinct = kind {
        let field_names = vec!["rd".into(), "ra".into()];
        instruction.forms[0].when = Predicate::FieldsDiffer { field_names };
    }
    instruction
}

fn instructions(odd_ones: &[(&str, Kind, When)], has_zero: bool) -> Vec<Instruction> {
    let read = |field| read_register_field(field, 32);
    let lr = || fixed_register(LR, ID_WIDTH.into());
    let link = || Effect::write_register(lr(), PC.after(2));
    let always = || bool_const(true);
    let jump = || PC.jump(always(), immediate_value(&["imm"], 10, 1, true));
    let ret = PC.jump_to(always(), read_fixed_register(LR, ID_WIDTH.into(), 32));
    let register = |name| operand(name, "0", name == "ra", name == "rd");
    let imm = || immediate("imm", 10);
    let all = (0..).zip(odd_ones);
    let mut all: Vec<_> = all.map(|(number, op)| odd(number, *op, has_zero)).collect();
    all.extend([
        instruction(
            "mov",
            [c("01"), zeros(8), register("rd"), register("ra")],
            [write_rd(read("ra"), has_zero)],
        ),
        instruction("nop", [c("100000"), zeros(10)], []),
        instruction("j", [c("100001"), imm()], [jump()]),
        instruction("call", [c("100010"), imm()], [link(), jump()]),
        instruction("ret", [c("100011"), zeros(10)], [ret]),
        instruction(
            "jr",
            [c("110000"), zeros(7), register("ra")],
            [PC.jump_to(always(), read("ra"))],
        ),
        instruction(
            "callr",
            [c("110001"), zeros(7), register("ra")],
            [link(), PC.jump_to(always(), read("ra"))],
        ),
    ]);
    all
}

fn flag() -> ArchitecturalRegister {
    ArchitecturalRegister {
        width: 1,
        ..gpr(FLAG, ID_WIDTH)
    }
}

pub fn machine() -> Machine {
    machine_of("toytiny", &ODD, false)
}

pub fn machine_with_zero() -> Machine {
    machine_of("toytiny0", &Vec::from_iter(odd_with_zero()), true)
}

fn machine_of(name: &str, odd_ones: &[(&str, Kind, When)], has_zero: bool) -> Machine {
    let mut registers = gprs(4, ID_WIDTH);
    registers.extend([SP, LR].map(|register| gpr(register, ID_WIDTH)));
    registers.push(flag());
    let instructions = instructions(odd_ones, has_zero);
    let isa = isa(registers, instructions, gpr(SP, ID_WIDTH), PC);
    let r = Operand::register;
    let mut syntax: Vec<_> = odd_ones
        .iter()
        .map(|(name, kind, _)| match kind {
            Kind::NamesSp | Kind::ReadsR1 | Kind::AccumulateR1 => {
                form(name, "$rd, $ra", &[r("rd"), r("ra")])
            }
            Kind::WritesR1 => form(name, "$ra, $rb", &[r("ra"), r("rb")]),
            _ => form(name, "$rd, $ra, $rb", &[r("rd"), r("ra"), r("rb")]),
        })
        .collect();
    syntax.push(form("mov", "$rd, $ra", &[r("rd"), r("ra")]));
    syntax.extend(forms(["nop", "ret"], "", &[]));
    syntax.extend(forms(["j", "call"], "$target", &[PC.label(["imm"], 1)]));
    syntax.extend(forms(["jr", "callr"], "$ra", &[r("ra")]));
    common::machine(name, isa, PC, syntax)
}

pub fn abi() -> Abi {
    abi_of("toytiny", None)
}

pub fn abi_with_zero() -> Abi {
    abi_of("toytiny0", Some(gpr(SPECIAL, ID_WIDTH)))
}

fn abi_of(name: &str, zero: Option<ArchitecturalRegister>) -> Abi {
    let general = gprs(4, ID_WIDTH);
    let [sp, lr] = [SP, LR].map(|register| gpr(register, ID_WIDTH));
    let others = vec![
        role("sp", sp, Preservation::Reserved),
        role("lr", lr, Preservation::Caller),
        role("flag", flag(), Preservation::Caller),
    ];
    let purposes = Purposes {
        sp,
        fp: gpr(FP, ID_WIDTH),
        lr,
        zero,
    };
    let registers = registers(general.clone(), others, purposes, |id| id < 3);
    let label = |prefix: &str| {
        let patch = Patch::new(0, 2, vec![Bits::new(0, 0, 10)]);
        let (formula, range) = (Formula::PcRelative, Range::Signed(11));
        vec![relocation(
            &format!("{prefix}_PC10"),
            4,
            formula,
            range,
            2,
            patch,
        )]
    };
    let free = general
        .into_iter()
        .filter(|register| Some(*register) != zero);
    let free: Vec<_> = free.collect();
    common::abi(name, 0x7f05, registers, &free[..2], &free[..2], 8, label)
}
