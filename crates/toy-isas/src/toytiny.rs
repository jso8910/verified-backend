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
//! - `00` `op:8` `rd:2` `ra:2` `rb:2`  the instructions of [`ODD`]
//! - `01` `0:8` `0` `0` `rd:2` `ra:2`  `mov`
//! - `10` `op:4` `imm:10`              `nop`, `j`, `call`, `ret`
//! - `11` `op:4` `0:8` `ra:2`          `jr`, `callr`
use isa_abi::{
    Abi,
    elf::{Bits, Formula, Patch, Range},
    registers::Preservation,
};
use isa_spec::{
    instruction_semantics::{
        Effect, Expr, OperandRef, Register, add, bool_const, constant, equal, extract,
        fixed_register, read_fixed_register, read_register_field, register_field, select, sub,
        zero_extend,
    },
    isa_specification::{Instruction, InstructionField, Predicate, c},
    machine::Machine,
    syntax::Operand,
};

use crate::common::{self, *};

const FP: Register = Register(3);
const SP: Register = Register(4);
const LR: Register = Register(5);
const PC: Pc = Pc {
    register: Register(6),
    id_width: 3,
    read_offset: 0,
};
/// Width of a register number in an instruction, which names `r0` to `r3`.
const OPERAND_WIDTH: u8 = 2;
/// Width of the numbers of `sp`, `lr` and the PC.
const SPECIAL_WIDTH: u8 = 3;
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
    /// `rd = rd + rb - ra`
    Accumulate,
    /// `rd = ra - rb`, but it also reads the old value of `rd`.
    Ignore,
    /// `rd = ra - r1`
    ReadsR1,
    /// `rd = rd + ra - r1`
    AccumulateR1,
    /// `r1 = ra - rb`
    WritesR1,
}

/// The instructions that do something else for certain registers. There, the result
/// is the last operand, and not what [`Kind`] says.
pub const ODD: [(&str, Kind, When); 23] = [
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
    ("rd1_a1", Kind::ReadsR1, When::IsR1("ra")),
    ("rd1_da", Kind::ReadsR1, When::Same("rd", "ra")),
    ("acr_a1", Kind::AccumulateR1, When::IsR1("ra")),
    ("acr_da", Kind::AccumulateR1, When::Same("rd", "ra")),
    ("wr1_ab", Kind::WritesR1, When::Same("ra", "rb")),
    ("wr1_a1", Kind::WritesR1, When::IsR1("ra")),
];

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

fn odd(number: usize, (name, kind, when): (&str, Kind, When)) -> Instruction {
    let width = OPERAND_WIDTH.into();
    let r1 = || low(read_fixed_register(SPECIAL, width, 32));
    let source = |name| register_operand(name, width.into(), true, false);
    let destination = |read| register_operand("rd", width.into(), read, true);
    let none = || zeros(width.into());
    let mut b = source("rb");
    if let Kind::Narrow = kind {
        b.pattern.bits[0] = c("1").pattern.bits[0];
    }
    let (rd, rb, usual, last) = match kind {
        Kind::Plain | Kind::Distinct | Kind::Narrow => {
            (destination(false), b, sub(read("ra"), read("rb")), "rb")
        }
        Kind::Accumulate => {
            let sum = add(read("rd"), read("rb"));
            (destination(true), b, sub(sum, read("ra")), "rb")
        }
        Kind::Ignore => {
            let nothing = sub(read("rd"), read("rd"));
            let usual = add(sub(read("ra"), read("rb")), nothing);
            (destination(true), b, usual, "rb")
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
        _ => select(is_odd, read(last), low(usual)),
    };
    let register = match kind {
        Kind::WritesR1 => fixed_register(SPECIAL, width),
        _ => register_field("rd"),
    };
    let opcode = InstructionField::constant(&format!("{number:08b}"));
    let fields = [c("00"), opcode, rd, source("ra"), rb];
    let mut instruction = instruction(name, fields, [Effect::write_register(register, value)]);
    if let Kind::Distinct = kind {
        let field_names = vec!["rd".into(), "ra".into()];
        instruction.forms[0].when = Predicate::FieldsDiffer { field_names };
    }
    instruction
}

fn instructions() -> Vec<Instruction> {
    let read = |field| read_register_field(field, 32);
    let lr = || fixed_register(LR, SPECIAL_WIDTH.into());
    let link = || Effect::write_register(lr(), PC.after(2));
    let always = || bool_const(true);
    let jump = || PC.jump(always(), immediate_value(&["imm"], 10, 1, true));
    let ret = PC.jump_to(always(), read_fixed_register(LR, SPECIAL_WIDTH.into(), 32));
    let register = |name| register_operand(name, OPERAND_WIDTH.into(), name == "ra", name == "rd");
    let imm = || immediate("imm", 10);
    let mut all: Vec<_> = (0..).zip(ODD).map(|(number, op)| odd(number, op)).collect();
    all.extend([
        instruction(
            "mov",
            [c("01"), zeros(10), register("rd"), register("ra")],
            [Effect::write_register(register_field("rd"), read("ra"))],
        ),
        instruction("nop", [c("100000"), zeros(10)], []),
        instruction("j", [c("100001"), imm()], [jump()]),
        instruction("call", [c("100010"), imm()], [link(), jump()]),
        instruction("ret", [c("100011"), zeros(10)], [ret]),
        instruction(
            "jr",
            [c("110000"), zeros(8), register("ra")],
            [PC.jump_to(always(), read("ra"))],
        ),
        instruction(
            "callr",
            [c("110001"), zeros(8), register("ra")],
            [link(), PC.jump_to(always(), read("ra"))],
        ),
    ]);
    all
}

pub fn machine() -> Machine {
    let mut registers = gprs(4, OPERAND_WIDTH);
    registers.extend([SP, LR].map(|register| gpr(register, SPECIAL_WIDTH)));
    let isa = isa(registers, instructions(), gpr(SP, SPECIAL_WIDTH), PC);
    let r = Operand::register;
    let mut syntax: Vec<_> = ODD
        .iter()
        .map(|(name, kind, _)| match kind {
            Kind::ReadsR1 | Kind::AccumulateR1 => form(name, "$rd, $ra", &[r("rd"), r("ra")]),
            Kind::WritesR1 => form(name, "$ra, $rb", &[r("ra"), r("rb")]),
            _ => form(name, "$rd, $ra, $rb", &[r("rd"), r("ra"), r("rb")]),
        })
        .collect();
    syntax.push(form("mov", "$rd, $ra", &[r("rd"), r("ra")]));
    syntax.extend(forms(["nop", "ret"], "", &[]));
    syntax.extend(forms(["j", "call"], "$target", &[PC.label(["imm"], 1)]));
    syntax.extend(forms(["jr", "callr"], "$ra", &[r("ra")]));
    common::machine("toytiny", isa, PC, syntax)
}

pub fn abi() -> Abi {
    let general = gprs(4, OPERAND_WIDTH);
    let [sp, lr] = [SP, LR].map(|register| gpr(register, SPECIAL_WIDTH));
    let others = vec![
        role("sp", sp, Preservation::Reserved),
        role("lr", lr, Preservation::Caller),
    ];
    let purposes = Purposes {
        sp,
        fp: gpr(FP, OPERAND_WIDTH),
        lr,
        zero: None,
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
    let (arguments, results) = (&general[..2], &general[..2]);
    common::abi("toytiny", 0x7f05, registers, arguments, results, 8, label)
}
