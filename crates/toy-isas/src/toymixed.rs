//! Little-endian mixed-width ISA with 16-, 32- and 48-bit instructions.
//!
//! Features: length tag in bits `[1:0]` of the first stored byte (`00` = 16-bit,
//! `01` = 32-bit, `10` = 48-bit), 32 GPRs with `r0` hard-wired to zero,
//! scattered/out-of-order immediates (stores split into 3 fields, jumps into 4
//! out-of-order fields, branches into 5 out-of-order fields), 48-bit
//! instructions carrying a full 32-bit immediate, scaled base+immediate loads
//! and stores, and conditional moves (`cmovz`, `cmovnz`).
//!
//! Encoding table (MSB first):
//! 16-bit (`[1:0] = 00`):
//! - `0000` `0:10` `00`                      `nop`
//! - `0001` `0:10` `00`                      `cret` (`pc = r1`)
//! - `0010` `rd:5` `rs1:5` `00`              `cmv`
//! - `0011` `rd:5` `rs1:5` `00`              `cadd` (`rd = rd + rs1`)
//! - `0100` `rs1:5` `0:5` `00`               `cjr`
//!
//! 32-bit (`[1:0] = 01`, opcode in `[6:2]`):
//! - `00000` `funct3:3` `0:7` `rs2:5` `rs1:5` `rd:5` `00000` `01`
//!   `add`, `sub`, `and`, `or`, `xor`, `sll`, `srl`, `sra`
//! - `00001` `funct3:3` `0:7` `rs2:5` `rs1:5` `rd:5` `00001` `01`
//!   `slt`, `sltu`, `cmovz`, `cmovnz`
//! - `00010` `imm:12` `rs1:5` `funct3:3` `rd:5` `00010` `01`
//!   `addi`, `andi`, `ori`, `xori`, `slti`, `sltiu`
//! - `00011` `0:7` `shamt:5` `rs1:5` `funct3:3` `rd:5` `00011` `01`
//!   `slli`, `srli`, `srai`
//! - `00100` `imm:12` `rs1:5` `funct3:3` `rd:5` `00100` `01`
//!   `lb`(s0), `lbu`(s0), `lh`(s1), `lhu`(s1), `lw`(s2) (scaled)
//! - `00101` `imm_11_8:4` `rs2:5` `imm_7_4:4` `rs1:5` `imm_3_0:4` `funct3:3` `00101` `01`
//!   `sb`(s0), `sh`(s1), `sw`(s2) (3 scattered fields, scaled)
//! - `00110` `imm_5_2:4` `imm_11:1` `rs2:5` `rs1:5` `imm_10_6:5` `imm_1:1` `imm_12:1` `funct3:3` `00110` `01`
//!   `beq`, `bne`, `blt`, `bge`, `bltu`, `bgeu` (5 out-of-order fields, `<< 1`)
//! - `00111` `imm_10_1:10` `imm_20:1` `imm_19_12:8` `imm_11:1` `funct5:5` `00111` `01`
//!   `j`(`00000`), `call`(`00001`, `r1 = pc + 4`) (4 out-of-order fields, `<< 1`)
//! - `01000` `0:12` `rs1:5` `funct3:3` `0:5` `01000` `01`
//!   `jr`(`000`), `callr`(`001`, `r1 = pc + 4`)
//!
//! 48-bit (`[1:0] = 10`, opcode in `[15:12]`):
//! - `imm:32` `0000` `rd:5` `0:5` `10`       `movi32` (unsigned 32-bit immediate)
//! - `imm:32` `0001` `rd:5` `rs1:5` `10`     `addi32` (signed 32-bit immediate)
use isa_abi::{
    Abi,
    elf::{Bits, Formula, Patch, Range},
};
use isa_spec::{
    instruction_semantics::{
        Effect, Expr, Register, add, and_expr, bool_const, constant, equal, fixed_register,
        immediate_field, not_expr, read_fixed_register, read_register_field, register_field,
    },
    isa_specification::{Instruction, InstructionField, c},
    machine::Machine,
    syntax::{AsmForm, Operand},
};

use crate::common::{self, *};

const LR: Register = Register(1);
const SP: Register = Register(2);
const FP: Register = Register(8);
const ID_WIDTH: u8 = 5;
const PC: Pc = Pc {
    register: Register(32),
    id_width: 6,
    read_offset: 0,
};

// Most significant first. The encodings put them in another order.
const STORE_IMM: [&str; 3] = ["imm_11_8", "imm_7_4", "imm_3_0"];
const BRANCH_IMM: [&str; 5] = ["imm_12", "imm_11", "imm_10_6", "imm_5_2", "imm_1"];
const JUMP_IMM: [&str; 4] = ["imm_20", "imm_19_12", "imm_11", "imm_10_1"];

fn read(field: &str) -> Expr {
    or_zero(field, ID_WIDTH.into(), read_register_field(field, 32))
}

/// Writes `rd` if `condition` is true and it is not the zero register.
fn write_rd_if(condition: Expr, value: Expr) -> Effect {
    let is_zero = equal(register_field("rd"), constant(0, ID_WIDTH.into()));
    let guard = and_expr(condition, not_expr(is_zero));
    Effect::write_register_if(guard, register_field("rd"), value)
}

fn write_rd(value: Expr) -> Effect {
    write_rd_if(bool_const(true), value)
}

fn source(name: &str) -> InstructionField {
    register_operand(name, ID_WIDTH.into(), true, false)
}

fn destination() -> InstructionField {
    register_operand("rd", ID_WIDTH.into(), false, true)
}

/// `rd` of an instruction that may keep its old value.
fn accumulator() -> InstructionField {
    register_operand("rd", ID_WIDTH.into(), true, true)
}

fn bits(value: u8, width: usize) -> InstructionField {
    InstructionField::constant(&format!("{value:0width$b}"))
}

/// A 32-bit instruction, whose lowest bits hold its opcode and size.
fn word<const N: usize>(
    name: &str,
    opcode: &'static str,
    fields: [InstructionField; N],
    effects: impl IntoIterator<Item = Effect>,
) -> Instruction {
    instruction(
        name,
        fields.into_iter().chain([c(opcode), c("01")]),
        effects,
    )
}

fn instructions() -> Vec<Instruction> {
    let imm12 = || immediate("imm", 12);
    let always = || bool_const(true);
    let link = || Effect::write_register(fixed_register(LR, ID_WIDTH.into()), PC.after(4));
    let jump_register = || PC.jump_to(always(), read("rs1"));

    let ret = PC.jump_to(always(), read_fixed_register(LR, ID_WIDTH.into(), 32));
    let mut all = vec![
        instruction("nop", [c("0000"), zeros(10), c("00")], []),
        instruction("cret", [c("0001"), zeros(10), c("00")], [ret]),
        instruction(
            "cmv",
            [c("0010"), destination(), source("rs1"), c("00")],
            [write_rd(read("rs1"))],
        ),
        instruction(
            "cadd",
            [c("0011"), accumulator(), source("rs1"), c("00")],
            [write_rd(add(read("rd"), read("rs1")))],
        ),
        instruction(
            "cjr",
            [c("0100"), source("rs1"), zeros(5), c("00")],
            [jump_register()],
        ),
        instruction(
            "movi32",
            [
                immediate("imm", 32),
                c("0000"),
                destination(),
                zeros(5),
                c("10"),
            ],
            [write_rd(immediate_field("imm"))],
        ),
        instruction(
            "addi32",
            [
                immediate("imm", 32),
                c("0001"),
                destination(),
                source("rs1"),
                c("10"),
            ],
            [write_rd(add(read("rs1"), immediate_field("imm")))],
        ),
    ];

    let registers = |function, rd| {
        [
            bits(function, 3),
            zeros(7),
            source("rs2"),
            source("rs1"),
            rd,
        ]
    };
    for (opcode, group) in [("00000", &ALU[..]), ("00001", &SET_IF_LESS)] {
        for (function, (name, op, _)) in (0..).zip(group) {
            let result = write_rd(op(read("rs1"), read("rs2")));
            all.push(word(
                name,
                opcode,
                registers(function, destination()),
                [result],
            ));
        }
    }
    let is_zero = || equal(read("rs2"), c32(0));
    for (function, name, condition) in [(2, "cmovz", is_zero()), (3, "cmovnz", not_expr(is_zero()))]
    {
        let fields = registers(function, accumulator());
        all.push(word(
            name,
            "00001",
            fields,
            [write_rd_if(condition, read("rs1"))],
        ));
    }
    for (function, (name, signed, op, _)) in (0..).zip(IMMEDIATES) {
        let fields = [imm12(), source("rs1"), bits(function, 3), destination()];
        let value = op(read("rs1"), immediate_value(&["imm"], 12, 0, signed));
        all.push(word(name, "00010", fields, [write_rd(value)]));
    }
    for (function, (name, op)) in (0..).zip(SHIFTS) {
        let amount = immediate("shamt", 5);
        let fields = [
            zeros(7),
            amount,
            source("rs1"),
            bits(function, 3),
            destination(),
        ];
        let value = op(read("rs1"), extend(immediate_field("shamt"), 5, false));
        all.push(word(name, "00011", fields, [write_rd(value)]));
    }

    let address =
        |fields: &[&str], width| add(read("rs1"), immediate_value(fields, 12, scale(width), true));
    for (function, (name, width, signed)) in (0..).zip(LOADS) {
        let fields = [
            imm12(),
            source("rs1"),
            bits(function, 3),
            destination(),
            c("00100"),
            c("01"),
        ];
        all.push(memory_access(
            name,
            fields,
            address(&["imm"], width),
            |address| write_rd(load(address, width, signed)),
        ));
    }
    for (function, (name, width)) in (0..).zip(STORES) {
        let fields = [
            immediate("imm_11_8", 4),
            source("rs2"),
            immediate("imm_7_4", 4),
            source("rs1"),
            immediate("imm_3_0", 4),
            bits(function, 3),
            c("00101"),
            c("01"),
        ];
        all.push(memory_access(
            name,
            fields,
            address(&STORE_IMM, width),
            |address| store(address, read("rs2"), width),
        ));
    }

    for (function, (name, condition)) in (0..).zip(COMPARE_BRANCHES) {
        let fields = [
            immediate("imm_5_2", 4),
            immediate("imm_11", 1),
            source("rs2"),
            source("rs1"),
            immediate("imm_10_6", 5),
            immediate("imm_1", 1),
            immediate("imm_12", 1),
            bits(function, 3),
        ];
        let distance = immediate_value(&BRANCH_IMM, 12, 1, true);
        let jump = PC.jump(condition(read("rs1"), read("rs2")), distance);
        all.push(word(name, "00110", fields, [jump]));
    }
    for (function, name, link) in [(0, "j", None), (1, "call", Some(link()))] {
        let fields = [
            immediate("imm_10_1", 10),
            immediate("imm_20", 1),
            immediate("imm_19_12", 8),
            immediate("imm_11", 1),
            bits(function, 5),
        ];
        let jump = PC.jump(always(), immediate_value(&JUMP_IMM, 20, 1, true));
        all.push(word(name, "00111", fields, link.into_iter().chain([jump])));
    }
    for (function, name, link) in [(0, "jr", None), (1, "callr", Some(link()))] {
        let fields = [zeros(12), source("rs1"), bits(function, 3), zeros(5)];
        all.push(word(
            name,
            "01000",
            fields,
            link.into_iter().chain([jump_register()]),
        ));
    }
    all
}

fn syntax() -> Vec<AsmForm> {
    let r = Operand::register;
    let imm = |signed| Operand::immediate("imm", signed, ["imm"]);
    let two = [r("rd"), r("rs1")];
    let three = [r("rd"), r("rs1"), r("rs2")];
    let shift = [
        r("rd"),
        r("rs1"),
        Operand::immediate("shamt", false, ["shamt"]),
    ];
    let compare = [r("rs1"), r("rs2"), PC.label(BRANCH_IMM, 1)];
    let mut all = vec![
        form("movi32", "$rd, $imm", &[r("rd"), imm(false)]),
        form("addi32", "$rd, $rs1, $imm", &[r("rd"), r("rs1"), imm(true)]),
    ];
    all.extend(forms(["nop", "cret"], "", &[]));
    all.extend(forms(["cmv", "cadd"], "$rd, $rs1", &two));
    all.extend(forms(["cjr", "jr", "callr"], "$rs1", &[r("rs1")]));
    all.extend(forms(["j", "call"], "$target", &[PC.label(JUMP_IMM, 1)]));
    let names = ALU.iter().chain(&SET_IF_LESS).map(|op| op.0);
    let names = names.chain(["cmovz", "cmovnz"]);
    all.extend(forms(names, "$rd, $rs1, $rs2", &three));
    all.extend(IMMEDIATES.map(|(name, signed, ..)| {
        form(name, "$rd, $rs1, $imm", &[r("rd"), r("rs1"), imm(signed)])
    }));
    all.extend(forms(SHIFTS.map(|s| s.0), "$rd, $rs1, $shamt", &shift));
    all.extend(LOADS.map(|(name, width, _)| {
        let offset = imm(true).low_zeros(scale(width) as u8);
        form(name, "$rd, $imm($rs1)", &[r("rd"), offset, r("rs1")])
    }));
    all.extend(STORES.map(|(name, width)| {
        let offset = Operand::immediate("imm", true, STORE_IMM).low_zeros(scale(width) as u8);
        form(name, "$rs2, $imm($rs1)", &[r("rs2"), offset, r("rs1")])
    }));
    let names = COMPARE_BRANCHES.map(|branch| branch.0);
    all.extend(forms(names, "$rs1, $rs2, $target", &compare));
    all
}

pub fn machine() -> Machine {
    let isa = isa(gprs(32, ID_WIDTH), instructions(), gpr(SP, ID_WIDTH), PC);
    common::machine("toymixed", isa, PC, syntax())
}

pub fn abi() -> Abi {
    let general = gprs(32, ID_WIDTH);
    let purposes = Purposes {
        sp: gpr(SP, ID_WIDTH),
        fp: gpr(FP, ID_WIDTH),
        lr: gpr(LR, ID_WIDTH),
        zero: Some(general[0]),
    };
    let registers = registers(general.clone(), vec![], purposes, |id| {
        !(8..18).contains(&id)
    });
    let relocations = |prefix: &str| {
        let label = |name, number, range, bits| {
            let patch = Patch::new(0, 4, bits);
            let name = format!("{prefix}_{name}");
            relocation(&name, number, Formula::PcRelative, range, 2, patch)
        };
        let branch = [(1, 11, 1), (2, 28, 4), (6, 12, 5), (11, 27, 1), (12, 10, 1)];
        let jump = [(1, 22, 10), (11, 12, 1), (12, 13, 8), (20, 21, 1)];
        let bits = |all: &[(u8, u8, u8)]| {
            let all = all.iter();
            all.map(|&(value, field, width)| Bits::new(value, field, width))
                .collect()
        };
        // The immediate of `movi32` and `addi32` fills their last four bytes.
        let word = Patch::new(2, 4, vec![Bits::new(0, 0, 32)]);
        let name = format!("{prefix}_IMM32");
        vec![
            label("BR12", 4, Range::Signed(13), bits(&branch)),
            label("JMP20", 5, Range::Signed(21), bits(&jump)),
            relocation(&name, 6, Formula::Absolute, Range::Wrapping, 1, word),
        ]
    };
    let (arguments, results) = (&general[18..26], &general[18..20]);
    common::abi(
        "toymixed",
        0x7f04,
        registers,
        arguments,
        results,
        16,
        relocations,
    )
}
