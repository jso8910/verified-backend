//! Big-endian 32-bit ISA with condition flags and one branch delay slot.
//!
//! Features: big-endian, 16 GPRs (`r0`..`r15`), 1 delay slot (`call`/`callr`
//! link `pc + 8`), strict alignment. Every ALU instruction (including `add`,
//! `addi`, `sub`, `subi`) overwrites all four flags `Z`, `N`, `C`, `V`.
//! Branches test flags only. Loads, stores, `mov`, `lui` and `nop` leave flags
//! unchanged. Subtraction uses not-borrow carry (`C = 1` iff `a >=u b`).
//!
//! Encoding table (32 bits, MSB first; opcode in bits `[31:26]`):
//! - `000000` `0:26`                         `nop`
//! - `000001` `rd:4` `ra:4` `0:18`           `mov` (flags unchanged)
//! - `000010`..`001001` `rd:4` `ra:4` `rb:4` `0:14`
//!   `add`, `sub`, `and`, `or`, `xor`, `sll`, `srl`, `sra` (overwrite ZNCV)
//! - `001011` `0:4` `ra:4` `rb:4` `0:14`     `cmp` (overwrite ZNCV)
//! - `010000`..`010100` `rd:4` `ra:4` `00` `imm:16`
//!   `addi`, `subi`, `andi`, `ori`, `xori` (overwrite ZNCV)
//! - `010101` `0:4` `ra:4` `00` `imm:16`     `cmpi` (overwrite ZNCV)
//! - `010110`..`011000` `rd:4` `ra:4` `shamt:5` `0:13`
//!   `slli`, `srli`, `srai` (overwrite ZNCV)
//! - `011001` `rd:4` `0:6` `imm:16`          `lui` (flags unchanged)
//! - `011010`..`011110` `rd:4` `ra:4` `00` `imm:16`
//!   `lb`, `lbu`, `lh`, `lhu`, `lw` (flags unchanged)
//! - `011111`..`100001` `rs:4` `ra:4` `00` `imm:16`  `sb`, `sh`, `sw`
//! - `100010`..`101011` `00` `imm:24`
//!   `beq`, `bne`, `blt`, `bge`, `bcs`, `bcc`, `bmi`, `bpl`, `bvs`, `bvc`
//! - `101100` `00` `imm:24`                  `j`
//! - `101101` `00` `imm:24`                  `call` (`lr = pc + 8`)
//! - `101110` `ra:4` `0:22`                  `jr` (`ret` is an alias for `jr lr`)
//! - `101111` `ra:4` `0:22`                  `callr` (`lr = pc + 8`)
use isa_abi::Abi;
use isa_spec::{
    instruction_semantics::{Register, add, and_expr, or_expr, sub, xor_expr},
    machine::{Endianness, Machine},
    syntax::Operand,
};

use crate::{
    common::{FLAG_BRANCHES, FlagRule, Flags, ImmediateOp, Pc, form, forms},
    fixed32::Fixed32,
};

const FLAGS: Flags = Flags {
    z: Register(16),
    n: Register(17),
    c: Register(18),
    v: Register(19),
    id_width: 5,
};

const IMMEDIATES: [ImmediateOp; 5] = [
    ("addi", true, add, FlagRule::Add),
    ("subi", true, sub, FlagRule::Sub),
    ("andi", false, and_expr, FlagRule::Logic),
    ("ori", false, or_expr, FlagRule::Logic),
    ("xori", true, xor_expr, FlagRule::Logic),
];

const TOYFLAGS: Fixed32 = Fixed32 {
    name: "toyflags",
    pc: Pc {
        register: Register(20),
        id_width: 5,
        read_offset: 0,
    },
    link_bytes: 8, // Skips the delay slot.
    flags: Some(FLAGS),
    immediates: &IMMEDIATES,
    signed_loads: true,
    first_shift: 22,
    first_jump: 44,
};

pub fn machine() -> Machine {
    let compare = (sub as _, FlagRule::Sub);
    let mut instructions = vec![
        TOYFLAGS.with_register(("cmp", 11), false, compare),
        TOYFLAGS.with_immediate(("cmpi", 21), false, true, compare),
    ];
    for (number, (name, condition)) in (34..).zip(FLAG_BRANCHES) {
        instructions.push(TOYFLAGS.jump(name, number, condition(FLAGS), false));
    }
    let [ra, rb] = ["ra", "rb"].map(Operand::register);
    let imm = Operand::immediate("imm", true, ["imm"]);
    let mut syntax = vec![
        form("cmp", "$ra, $rb", &[ra.clone(), rb]),
        form("cmpi", "$ra, $imm", &[ra, imm]),
    ];
    let branches = FLAG_BRANCHES.map(|branch| branch.0);
    syntax.extend(forms(branches, "$target", &[TOYFLAGS.label()]));
    Machine {
        data_endianness: Endianness::Big,
        instruction_endianness: Endianness::Big,
        delay_slots: 1,
        ..TOYFLAGS.machine(instructions, syntax)
    }
}

pub fn abi() -> Abi {
    TOYFLAGS.abi(0x7f02, &[("BR24", 6, 24)])
}
