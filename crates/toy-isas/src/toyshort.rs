//! Little-endian 16-bit ISA with 8 GPRs, two-address ALU and PC-relative
//! constant-pool loads.
//!
//! Features: 16-bit instructions, 8 GPRs (`r0`..`r7`), separate `sp` (8) and
//! `lr` (9) registers with their own instructions, two-address ALU (`rd = rd op
//! rs`), immediates of at most 8 bits, conditional branches reaching about 256
//! bytes (`imm8 << 1`), jumps and calls reaching about 2 KiB (`imm11 << 1`), and
//! `ldpc`, which loads a word about 256 bytes away (`imm8 << 1`). Reading `pc`
//! gives the instruction's own address plus 4, and distances start there. `jr` can only
//! name `r4` to `r7`, and the ABI reserves the flags.
//!
//! Encoding table (16 bits, MSB first; top 5 bits `[15:11]` select the group):
//! - `00000` `imm:11`                        `j`
//! - `00001` `imm:11`                        `call` (`lr = own address + 2`)
//! - `00010` `rd:3` `imm:8`                  `movi` (zero-extended)
//! - `00011` `rd:3` `imm:8`                  `addi` (signed)
//! - `00100` `rs:3` `imm:8`                  `cmpi` (signed, sets ZNCV)
//! - `00101` `rd:3` `imm:8`                  `ldpc` (`pc + (sext(imm) << 1)`)
//! - `00110` `rd:3` `imm:8`                  `ldsp` (`sp + (imm << 2)`)
//! - `00111` `rs:3` `imm:8`                  `stsp` (`sp + (imm << 2)`)
//! - `01000`..`01100` `rd:3` `rb:3` `imm:5`  `lb`, `lbu`, `lh`, `lhu`, `lw` (scaled)
//! - `01101`..`01111` `rs:3` `rb:3` `imm:5`  `sb`, `sh`, `sw` (scaled)
//! - `10000`..`10010` `000` `rd:3` `shamt:5` `slli`, `srli`, `srai`
//! - `10011` `000` `imm:8`                   `addsp` (`sp += sext(imm) << 2`)
//! - `10100` `cond:3` `imm:8`                `beq`, `bne`, `blt`, `bge`, `bcs`, `bcc`
//! - `10101` `op:5` `rd:3` `rs:3`
//!   `mov`, `add`, `sub`, `and`, `or`, `xor`, `sll`, `srl`, `sra`, `cmp`
//! - `10110` `op:8` `r:3`                    `jr` (`r` is `1xx`), `callr`, `movsp`, `setsp`, `movlr`, `setlr`
//! - `10111` `op:11`                         `nop`, `ret`
use isa_abi::{
    Abi,
    elf::{Bits, Formula, Patch, Range},
    registers::{Preservation, RegisterRole},
};
use isa_spec::{
    instruction_semantics::{
        Effect, Expr, Register, add, bool_const, fixed_register, immediate_field,
        read_fixed_register, read_register_field, register_field, sub,
    },
    isa_specification::{Instruction, InstructionField, c, field_in},
    machine::Machine,
    syntax::{AsmForm, Operand},
};

use crate::common::{self, *};

const FP: Register = Register(7);
const SP: Register = Register(8);
const LR: Register = Register(9);
const FLAGS: Flags = Flags {
    z: Register(10),
    n: Register(11),
    c: Register(12),
    v: Register(13),
    id_width: 4,
};
const PC: Pc = Pc {
    register: Register(14),
    id_width: 4,
    read_offset: 4,
};
/// Width of a register number in an instruction, which names `r0` to `r7`.
const OPERAND_WIDTH: u8 = 3;
/// Width of the numbers of `sp`, `lr`, the flags and the PC.
const SPECIAL_WIDTH: u8 = 4;

fn read(field: &str) -> Expr {
    read_register_field(field, 32)
}

fn write_rd(value: Expr) -> Effect {
    Effect::write_register(register_field("rd"), value)
}

fn read_special(register: Register) -> Expr {
    read_fixed_register(register, SPECIAL_WIDTH.into(), 32)
}

fn write_special(register: Register, value: Expr) -> Effect {
    Effect::write_register(fixed_register(register, SPECIAL_WIDTH.into()), value)
}

fn source(name: &str) -> InstructionField {
    register_operand(name, OPERAND_WIDTH.into(), true, false)
}

fn destination() -> InstructionField {
    register_operand("rd", OPERAND_WIDTH.into(), false, true)
}

/// For `rd = rd op ..`.
fn accumulator() -> InstructionField {
    register_operand("rd", OPERAND_WIDTH.into(), true, true)
}

fn bits(value: u8, width: usize) -> InstructionField {
    InstructionField::constant(&format!("{value:0width$b}"))
}

fn instructions() -> Vec<Instruction> {
    let imm8 = || immediate("imm", 8);
    let number = |low_zeros, signed| immediate_value(&["imm"], 8, low_zeros, signed);
    let always = || bool_const(true);
    let link = || write_special(LR, PC.after(2));
    let short_jump = || PC.jump(always(), immediate_value(&["imm"], 11, 1, true));
    let compare = |b: Expr| {
        let difference = sub(read("rs"), b.clone());
        FLAGS.set(FlagRule::Sub, read("rs"), b, difference)
    };
    let stack_slot = || add(read_special(SP), number(2, false));

    let mut all = vec![
        instruction("j", [c("00000"), immediate("imm", 11)], [short_jump()]),
        instruction(
            "call",
            [c("00001"), immediate("imm", 11)],
            [link(), short_jump()],
        ),
        instruction(
            "movi",
            [c("00010"), destination(), imm8()],
            [write_rd(number(0, false))],
        ),
        instruction(
            "addi",
            [c("00011"), accumulator(), imm8()],
            [write_rd(add(read("rd"), number(0, true)))],
        ),
        instruction(
            "cmpi",
            [c("00100"), source("rs"), imm8()],
            compare(number(0, true)),
        ),
        memory_access(
            "ldpc",
            [c("00101"), destination(), imm8()],
            add(PC.read(), number(1, true)),
            |address| write_rd(load(address, 32, false)),
        ),
        memory_access(
            "ldsp",
            [c("00110"), destination(), imm8()],
            stack_slot(),
            |address| write_rd(load(address, 32, false)),
        ),
        memory_access(
            "stsp",
            [c("00111"), source("rs"), imm8()],
            stack_slot(),
            |address| store(address, read("rs"), 32),
        ),
        instruction(
            "addsp",
            [c("10011"), c("000"), imm8()],
            [write_special(SP, add(read_special(SP), number(2, true)))],
        ),
    ];
    let address = |width| {
        let offset = immediate_value(&["imm"], 5, scale(width), false);
        add(read("rb"), offset)
    };
    let access = |group, data| [bits(group, 5), data, source("rb"), immediate("imm", 5)];
    for (group, (name, width, signed)) in (8..).zip(LOADS) {
        let fields = access(group, destination());
        all.push(memory_access(name, fields, address(width), |address| {
            write_rd(load(address, width, signed))
        }));
    }
    for (group, (name, width)) in (13..).zip(STORES) {
        let fields = access(group, source("rs"));
        all.push(memory_access(name, fields, address(width), |address| {
            store(address, read("rs"), width)
        }));
    }
    for (group, (name, op)) in (16..).zip(SHIFTS) {
        let fields = [
            bits(group, 5),
            c("000"),
            accumulator(),
            immediate("shamt", 5),
        ];
        let amount = extend(immediate_field("shamt"), 5, false);
        all.push(instruction(
            name,
            fields,
            [write_rd(op(read("rd"), amount))],
        ));
    }
    for (number_of, (name, condition)) in (0..).zip(branches()) {
        let fields = [c("10100"), bits(number_of, 3), imm8()];
        all.push(instruction(
            name,
            fields,
            [PC.jump(condition(FLAGS), number(1, true))],
        ));
    }
    all.push(instruction(
        "mov",
        [c("10101"), c("00000"), destination(), source("rs")],
        [write_rd(read("rs"))],
    ));
    for (number, (name, op, _)) in (1..).zip(ALU) {
        let fields = [c("10101"), bits(number, 5), accumulator(), source("rs")];
        all.push(instruction(
            name,
            fields,
            [write_rd(op(read("rd"), read("rs")))],
        ));
    }
    all.push(instruction(
        "cmp",
        [c("10101"), c("01001"), source("rs"), source("rb")],
        compare(read("rb")),
    ));
    let jump = || PC.jump_to(always(), read("rs"));
    for (number, name, register, effects) in [
        (0, "jr", source("rs"), vec![jump()]),
        (1, "callr", source("rs"), vec![link(), jump()]),
        (2, "movsp", destination(), vec![write_rd(read_special(SP))]),
        (
            3,
            "setsp",
            source("rs"),
            vec![write_special(SP, read("rs"))],
        ),
        (4, "movlr", destination(), vec![write_rd(read_special(LR))]),
        (
            5,
            "setlr",
            source("rs"),
            vec![write_special(LR, read("rs"))],
        ),
    ] {
        all.push(instruction(
            name,
            [c("10110"), bits(number, 8), register],
            effects,
        ));
    }
    let jr = all.iter_mut().find(|instruction| instruction.name == "jr");
    jr.expect("it was just added").forms[0].when = field_in("rs", ["100", "101", "110", "111"]);
    let ret = PC.jump_to(always(), read_special(LR));
    all.extend([
        instruction("nop", [c("10111"), zeros(11)], []),
        instruction("ret", [c("10111"), bits(1, 11)], [ret]),
    ]);
    all
}

/// Those whose condition number fits in three bits.
fn branches() -> impl Iterator<Item = (&'static str, fn(Flags) -> Expr)> {
    FLAG_BRANCHES.into_iter().take(6)
}

fn syntax() -> Vec<AsmForm> {
    let r = Operand::register;
    let imm = |signed, low_zeros| Operand::immediate("imm", signed, ["imm"]).low_zeros(low_zeros);
    let shamt = Operand::immediate("shamt", false, ["shamt"]);
    let label = || PC.label(["imm"], 1);
    let mut all = vec![
        form("movi", "$rd, $imm", &[r("rd"), imm(false, 0)]),
        form("addi", "$rd, $imm", &[r("rd"), imm(true, 0)]),
        form("cmpi", "$rs, $imm", &[r("rs"), imm(true, 0)]),
        form("ldpc", "$rd, $target", &[r("rd"), label()]),
        form("ldsp", "$rd, $imm", &[r("rd"), imm(false, 2)]),
        form("stsp", "$rs, $imm", &[r("rs"), imm(false, 2)]),
        form("addsp", "$imm", &[imm(true, 2)]),
        form("mov", "$rd, $rs", &[r("rd"), r("rs")]),
        form("cmp", "$rs, $rb", &[r("rs"), r("rb")]),
    ];
    for (name, width, data, text) in LOADS
        .map(|(name, width, _)| (name, width, "rd", "$rd, $imm($rb)"))
        .into_iter()
        .chain(STORES.map(|(name, width)| (name, width, "rs", "$rs, $imm($rb)")))
    {
        let operands = [r(data), imm(false, scale(width) as u8), r("rb")];
        all.push(form(name, text, &operands));
    }
    let jumps = ["j", "call"].into_iter().chain(branches().map(|b| b.0));
    all.extend(forms(jumps, "$target", &[label()]));
    all.extend(forms(SHIFTS.map(|s| s.0), "$rd, $shamt", &[r("rd"), shamt]));
    all.extend(forms(ALU.map(|op| op.0), "$rd, $rs", &[r("rd"), r("rs")]));
    all.extend(forms(["jr", "callr", "setsp", "setlr"], "$rs", &[r("rs")]));
    all.extend(forms(["movsp", "movlr"], "$rd", &[r("rd")]));
    all.extend(forms(["nop", "ret"], "", &[]));
    all
}

pub fn machine() -> Machine {
    let mut registers = gprs(8, OPERAND_WIDTH);
    registers.extend([SP, LR].map(|register| gpr(register, SPECIAL_WIDTH)));
    registers.extend(FLAGS.registers());
    let isa = isa(registers, instructions(), gpr(SP, SPECIAL_WIDTH), PC);
    common::machine("toyshort", isa, PC, syntax())
}

pub fn abi() -> Abi {
    let general = gprs(8, OPERAND_WIDTH);
    let [sp, lr] = [SP, LR].map(|register| gpr(register, SPECIAL_WIDTH));
    let mut others = vec![
        role("sp", sp, Preservation::Reserved),
        role("lr", lr, Preservation::Caller),
    ];
    let flags = FLAGS.roles().into_iter();
    others.extend(flags.map(|flag| RegisterRole {
        preservation: Preservation::Reserved,
        ..flag
    }));
    let purposes = Purposes {
        sp,
        fp: gpr(FP, OPERAND_WIDTH),
        lr,
        zero: None,
    };
    let registers = registers(general.clone(), others, purposes, |id| id < 4);
    let relocations = |prefix: &str| {
        let labels = [("PC8", 4, 8), ("PC11", 5, 11)];
        let labels = labels.map(|(name, number, width)| {
            let patch = Patch::new(0, 2, vec![Bits::new(1, 0, width)]);
            let (formula, range) = (Formula::PcRelative, Range::Signed(width + 1));
            relocation(
                &format!("{prefix}_{name}"),
                number,
                formula,
                range,
                2,
                patch,
            )
        });
        labels.into()
    };
    let (arguments, results) = (&general[..3], &general[..2]);
    common::abi(
        "toyshort",
        0x7f03,
        registers,
        arguments,
        results,
        8,
        relocations,
    )
}
