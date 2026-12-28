//! Minimal 32-bit little-endian ISA for compiling C.
//!
//! Features: fixed 32-bit instructions, 16 GPRs (`r0`..`r15`), no multiply or
//! divide, no hard-wired zero register, no sign-extending byte or halfword
//! loads, compare-and-branch on two registers, and a link register (`r15`).
//!
//! Encoding table (32 bits, MSB first; opcode in bits `[31:26]`):
//! - `000000` `0:26`                         `nop`
//! - `000001` `rd:4` `ra:4` `0:18`           `mov`
//! - `000010`..`001011` `rd:4` `ra:4` `rb:4` `0:14`
//!   `add`, `sub`, `and`, `or`, `xor`, `sll`, `srl`, `sra`, `slt`, `sltu`
//! - `010000`..`010101` `rd:4` `ra:4` `00` `imm:16`
//!   `addi`, `andi`, `ori`, `xori`, `slti`, `sltiu`
//! - `010111`..`011001` `rd:4` `ra:4` `shamt:5` `0:13`  `slli`, `srli`, `srai`
//! - `011010` `rd:4` `0:6` `imm:16`          `lui`
//! - `011011`..`011101` `rd:4` `ra:4` `00` `imm:16`  `lbu`, `lhu`, `lw`
//! - `011110`..`100000` `rs:4` `ra:4` `00` `imm:16`  `sb`, `sh`, `sw`
//! - `100001`..`100110` `ra:4` `rb:4` `00` `imm:16`
//!   `beq`, `bne`, `blt`, `bge`, `bltu`, `bgeu` (signed `imm << 2`)
//! - `100111` `00` `imm:24`                  `j` (signed `imm << 2`)
//! - `101000` `00` `imm:24`                  `call` (`lr = pc + 4`)
//! - `101001` `ra:4` `0:22`                  `jr` (`ret` is an alias for `jr lr`)
//! - `101010` `ra:4` `0:22`                  `callr` (`lr = pc + 4`)
use isa_abi::Abi;
use isa_spec::{instruction_semantics::Register, machine::Machine, syntax::Operand};

use crate::{
    common::{COMPARE_BRANCHES, IMMEDIATES, Pc, SET_IF_LESS, forms},
    fixed32::{Fixed32, register_forms},
};

const TOYMIN: Fixed32 = Fixed32 {
    name: "toymin",
    pc: Pc {
        register: Register(16),
        id_width: 5,
        read_offset: 0,
    },
    link_bytes: 4,
    flags: None,
    immediates: &IMMEDIATES,
    signed_loads: false,
    first_shift: 23,
    first_jump: 39,
};

pub fn machine() -> Machine {
    let compare = (10..).zip(SET_IF_LESS);
    let compare = compare
        .map(|(number, (name, op, rule))| TOYMIN.with_register((name, number), true, (op, rule)));
    let branches = (33..).zip(COMPARE_BRANCHES);
    let branches =
        branches.map(|(number, (name, condition))| TOYMIN.compare_branch(name, number, condition));
    let operands = [
        Operand::register("ra"),
        Operand::register("rb"),
        TOYMIN.label(),
    ];
    let names = COMPARE_BRANCHES.map(|branch| branch.0);
    TOYMIN.machine(
        compare.chain(branches).collect(),
        [
            register_forms(SET_IF_LESS.map(|op| op.0)),
            forms(names, "$ra, $rb, $target", &operands),
        ]
        .concat(),
    )
}

pub fn abi() -> Abi {
    TOYMIN.abi(0x7f01, &[("BR16", 6, 16), ("JMP24", 7, 24)])
}
