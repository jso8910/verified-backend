//! Runs instructions on given values, and checks what the lines say.
mod common;

use common::{Target, Toy, toyflags, toymin};
use rules::test::given::{Values, read, run};

fn or1k() -> Toy {
    (isa_or1k::machine(), isa_or1k::abi::abi())
}

fn arm() -> Toy {
    (isa_arm::machine(), isa_arm::abi::aapcs32())
}

type Given<'a> = (&'a str, &'a [(&'a str, i64)], &'a [(u32, &'a str)]);

fn riscv() -> Toy {
    (isa_riscv::machine(), isa_riscv::abi::ilp32())
}

/// Runs each of them, and compares the lines, or the error.
fn compare(target: Toy, cases: &[(Given, Result<&[&str], &str>)]) {
    target.with(|model| {
        for ((text, values, memory), expected) in cases {
            let lines = || {
                let mut given = Values::default();
                for (name, value) in *values {
                    given.add(model, name, *value)?;
                }
                for (address, bytes) in *memory {
                    given.add_memory(*address, bytes)?;
                }
                run(model, &read(model, text)?, &given)
            };
            let expected = expected.map(|lines| lines.iter().map(|line| line.to_string()));
            let expected = expected.map(Vec::from_iter).map_err(String::from);
            assert_eq!(lines(), expected, "{text}");
        }
    });
}

#[test]
fn shows_registers() {
    let cases: &[(Given, _)] = &[
        (
            (
                "SLLI rd=$t ra=$a shamt=1\nADD rd=$dst ra=$t rb=$b",
                &[("$a", 5), ("$b", 1)],
                &[],
            ),
            Ok(&[
                "1 SLLI: reads $a=0x5, $t: unknown -> 0xa",
                "2 ADD: reads $t=0xa, $b=0x1, $dst: unknown -> 0xb",
            ][..]),
        ),
        // One name in two operands, and a name that gets a new value, which no rule may do.
        (
            (
                "ADD rd=$a ra=$a rb=$a\nADD rd=$a ra=$a rb=$a",
                &[("$a", 0xffff_ffff)],
                &[],
            ),
            Ok(&[
                "1 ADD: reads $a=0xffffffff, $a: 0xffffffff -> 0xfffffffe",
                "2 ADD: reads $a=0xfffffffe, $a: 0xfffffffe -> 0xfffffffc",
            ]),
        ),
        // No rule may change the stack pointer. Constants are signed.
        (
            (
                "ADDI rd=sp ra=sp imm=c\nADDI rd=$dst ra=sp imm=c + 1",
                &[("sp", 0x100), ("#c", 0xffff_fff8)],
                &[],
            ),
            Ok(&[
                "1 ADDI: reads r14=0x100, r14: 0x100 -> 0xf8",
                "2 ADDI: reads r14=0xf8, $dst: unknown -> 0xf1",
            ]),
        ),
    ];
    compare(toymin(), cases);
}

#[test]
fn shows_memory() {
    let cases: &[(Given, _)] = &[
        // It stores to memory that nobody gave, and stops where it would load such a byte.
        (
            (
                "LW rd=$t ra=$a imm=0\nSW rs=$t ra=$a imm=4\nSB rs=$a ra=$a imm=1\n\
                 LW rd=$u ra=$a imm=4\nLW rd=$v ra=$a imm=8\nMOV rd=$w ra=$v",
                &[("$a", 0x100)],
                &[(0x100, "78 56 34 12"), (0x108, "01 02 03")],
            ),
            Ok(&[
                "1 LW: reads $a=0x100, $t: unknown -> 0x12345678, loads 78 56 34 12 at 0x100",
                "2 SW: reads $t=0x12345678, $a=0x100, memory at 0x104: ?? ?? ?? ?? -> 78 56 34 12",
                "3 SB: reads $a=0x100, memory at 0x101: 56 -> 00",
                "4 LW: reads $a=0x100, $u: unknown -> 0x12345678, loads 78 56 34 12 at 0x104",
                "5 LW: reads $a=0x100, $v: unknown, STOPPED: the byte of memory at 0x10b is missing",
            ][..]),
        ),
    ];
    compare(toymin(), cases);
}

#[test]
fn shows_flags_and_jumps() {
    let text = "CMP ra=$a rb=$b\nBCS target=@l";
    let compared = "1 CMP: reads $a=0x1, $b=0x2, flag_z: unknown -> 0x0, flag_n: unknown -> 0x1, \
                    flag_c: unknown -> 0x0, flag_v: unknown -> 0x0";
    let cases: &[(Given, _)] = &[
        (
            (
                text,
                &[("$a", 1), ("$b", 2), ("@l", 0x40), ("pc", 0x10)],
                &[],
            ),
            Ok(&[compared, "2 BCS: reads flag_c=0x0, pc=0x14, does not jump"][..]),
        ),
        (
            (
                "BCS target=@l",
                &[("flag_c", 1), ("@l", 0x40), ("pc", 0x10)],
                &[],
            ),
            Ok(&["1 BCS: reads flag_c=0x1, pc=0x10, goes to 0x40"]),
        ),
        (
            (text, &[("$a", 1)], &[]),
            Err("these values are missing: $b, @l, pc"),
        ),
        (
            ("BCS target=@l\nCMP ra=$a rb=$b", &[], &[]),
            Err("instruction 1, `BCS`: only the last instruction can jump"),
        ),
    ];
    compare(toyflags(), cases);
}

#[test]
fn stops_where_the_manual_defines_nothing() {
    let text = "DIVU rd=$t ra=$a rb=$b\nADD rd=$dst ra=$t rb=$b";
    let cases: &[(Given, _)] = &[
        (
            (text, &[("$a", 7), ("$b", 0)], &[]),
            Ok(&[
                "1 DIVU: reads $a=0x7, $b=0x0, $t: undefined, sr_cy: undefined, STOPPED: the \
                 manual does not define it if the divisor in rB is 0",
            ][..]),
        ),
        (
            (
                "SFLTU ra=$a rb=$b\nBF target=@l",
                &[("$a", 7), ("$b", 9), ("@l", 0x1000), ("pc", 0x100)],
                &[],
            ),
            Ok(&[
                "1 SFLTU: reads $a=0x7, $b=0x9, sr_f: unknown -> 0x1",
                "2 BF: reads sr_f=0x1, pc=0x104, goes to 0x1000",
            ]),
        ),
    ];
    compare(or1k(), cases);
}

/// LLVM's description of Lanai does not say what the flags are after a comparison whose
/// condition is false.
#[test]
fn stops_where_a_value_is_unknown() {
    let text = "SUBS_R_COND rs1=$a rs2=$b rd=$d -> $u cond=eq\nSCC rd=$dst cond=eq";
    let given = |z| {
        let flags = [("sr_z", z), ("sr_n", 0), ("sr_v", 0), ("sr_c", 0)];
        [&[("$a", 5), ("$b", 5), ("$d", 1)][..], &flags].concat()
    };
    let cases: &[(Given, _)] = &[
        (
            (text, &given(1), &[]),
            Ok(&[
                "1 SUBS_R_COND: reads $a=0x5, $b=0x5, $d=0x1, sr_z=0x1, sr_n=0x0, sr_v=0x0, \
                 sr_c=0x0, $u: unknown -> 0x0, sr_z: 0x1 -> 0x1, sr_n: 0x0 -> 0x0, sr_v: 0x0 -> \
                 0x0, sr_c: 0x0 -> 0x1",
                "2 SCC: reads sr_z=0x1, sr_n=0x0, sr_v=0x0, sr_c=0x1, $dst: unknown -> 0x1",
            ][..]),
        ),
        (
            (text, &given(0), &[]),
            Ok(&[
                "1 SUBS_R_COND: reads $a=0x5, $b=0x5, $d=0x1, sr_z=0x0, sr_n=0x0, sr_v=0x0, \
                 sr_c=0x0, $u: unknown -> 0x1, sr_z: 0x0 -> unknown, sr_n: 0x0 -> unknown, \
                 sr_v: 0x0 -> unknown, sr_c: 0x0 -> unknown",
                "2 SCC: reads sr_z=unknown, sr_n=unknown, sr_v=unknown, sr_c=unknown, $dst: \
                 unknown, STOPPED: an instruction before gave `sr_z` and `sr_n` and `sr_v` and \
                 `sr_c` a value that the manual does not say",
            ]),
        ),
    ];
    compare((isa_lanai::machine(), isa_lanai::abi::abi()), cases);
}

#[test]
fn chooses_registers_that_the_instruction_can_have() {
    let cases: &[(Given, _)] = &[
        // `rd` and `rm` must differ.
        (
            ("MUL rd=$dst rm=$a rs=$b", &[("$a", 7), ("$b", 9)], &[]),
            Ok(&["1 MUL: reads $a=0x7, $b=0x9, $dst: unknown -> 0x3f"][..]),
        ),
        (
            ("MUL rd=$a rm=$a rs=$b", &[("$a", 7), ("$b", 9)], &[]),
            Err(
                "instruction 1, `MUL`: operands `rd` and `rm` must be different registers, but \
                 both use `$a`",
            ),
        ),
        // The word comes after the code, at an address that is a multiple of 4.
        (
            (
                "LDR_I_PCREL rd=$dst offset=pool(c)",
                &[("#c", 0x1234_5678), ("pc", 0x100)],
                &[],
            ),
            Ok(&[
                "1 LDR_I_PCREL: reads pc=0x100, $dst: unknown -> 0x12345678, loads 78 56 34 12 at \
                 0x104",
            ]),
        ),
        // The word would replace a byte of the agent.
        (
            (
                "LDR_I_PCREL rd=$dst offset=pool(c)",
                &[("#c", 1), ("pc", 0x100)],
                &[(0x106, "ff")],
            ),
            Err(
                "instruction 1: a word near the code is in the place of other memory: `memory` has a byte \
                 at 0x106. Give another `pc`, or other addresses",
            ),
        ),
        // The same byte does no harm.
        (
            (
                "LDR_I_PCREL rd=$dst offset=pool(c)",
                &[("#c", 1), ("pc", 0x100)],
                &[(0x104, "01")],
            ),
            Ok(&[
                "1 LDR_I_PCREL: reads pc=0x100, $dst: unknown -> 0x1, loads 01 00 00 00 at 0x104",
            ]),
        ),
        // On ARM, an instruction reads its own address plus 8.
        (
            (
                "MOV_R rd=$d rm=pc\nADD_I rd=$e rn=pc imm=0",
                &[("pc", 0x100)],
                &[],
            ),
            Ok(&[
                "1 MOV_R: reads pc=0x100, $d: unknown -> 0x108",
                "2 ADD_I: reads pc=0x104, $e: unknown -> 0x10c",
            ]),
        ),
        (
            ("MOV_R rd=$d rm=pc", &[], &[]),
            Err("these values are missing: pc"),
        ),
        // The old value of `rd` and `rm` would be in one register.
        (
            (
                "MOV_R_COND rd=$d -> $c rm=$c cond=eq",
                &[("$d", 1), ("$c", 2)],
                &[],
            ),
            Err(
                "instruction 1, `MOV_R_COND`: `rd` and `rm` need different values in one \
                 register, because the new value of one has the name that the other one reads. \
                 Give the new value another name",
            ),
        ),
        // The flags would get a value that nobody knows.
        (
            ("MULS rd=$d rm=$a rs=$b", &[("$a", 2), ("$b", 3)], &[]),
            Err(
                "instruction 1, `MULS`: it has an effect that the ISA specification does not \
                 describe: it sets the carry flag to a meaningless value. So nobody can show all \
                 that it does",
            ),
        ),
        // `r4` keeps its old value if the condition is false, and `$d` would replace it.
        (
            (
                "MOV_R_COND rd=$d -> r4 rm=r4 cond=eq",
                &[("$d", 1), ("r4", 2)],
                &[],
            ),
            Err(
                "instruction 1, `MOV_R_COND`: `rd` replaces the value of `r4`, which `rm` reads. \
                 Copy the old value in an instruction before, as in `$old`, and read `$old` \
                 instead of `r4`",
            ),
        ),
        // Also if the old value of `r4` goes to another register: LLVM could replace it before
        // it is copied.
        (
            ("UMLAL rdlo=$a -> r4 rdhi=r4 -> $c rm=$b rs=$b", &[], &[]),
            Err(
                "instruction 1, `UMLAL`: `rdlo` replaces the value of `r4`, which `rdhi` reads. \
                 Copy the old value in an instruction before, as in `$old`, and read `$old` \
                 instead of `r4`",
            ),
        ),
        // The same value is no problem.
        (
            (
                "MOV_R_COND rd=$c -> $c rm=$c cond=eq",
                &[
                    ("$c", 2),
                    ("cpsr_z", 0),
                    ("cpsr_n", 0),
                    ("cpsr_c", 0),
                    ("cpsr_v", 0),
                ],
                &[],
            ),
            Ok(&[
                "1 MOV_R_COND: reads $c=0x2, cpsr_n=0x0, cpsr_z=0x0, cpsr_c=0x0, cpsr_v=0x0, $c: \
                 0x2 -> 0x2",
            ]),
        ),
        // It jumps through an operand.
        (
            ("MOV_R rd=pc rm=$a\nMOV_R rd=$d rm=$a", &[("$a", 0x40)], &[]),
            Err("instruction 1, `MOV_R`: only the last instruction can jump"),
        ),
        // A register that may keep its value needs one. The model reads all flags for any
        // condition.
        (
            (
                "MOV_R_COND rd=$d -> $e rm=$c cond=eq",
                &[
                    ("$d", 1),
                    ("$c", 2),
                    ("cpsr_z", 0),
                    ("cpsr_n", 0),
                    ("cpsr_c", 0),
                    ("cpsr_v", 0),
                ],
                &[],
            ),
            Ok(&[
                "1 MOV_R_COND: reads $d=0x1, $c=0x2, cpsr_n=0x0, cpsr_z=0x0, cpsr_c=0x0, cpsr_v=0x0, $e: unknown -> 0x1",
            ]),
        ),
    ];
    compare(arm(), cases);
}

#[test]
fn refuses_wrong_input() {
    let text = "ADDI rd=$dst ra=$a imm=5";
    let cases: &[(Given, Result<&[&str], _>)] = &[
        (("", &[], &[]), Err("there are no instructions")),
        ((text, &[], &[]), Err("these values are missing: $a")),
        (
            (text, &[("a", 1)], &[]),
            Err(
                "`a` is no name of a value. Write `$a`, `#c` or `@s` as in a rule, the ABI name \
                 of a register or flag, or `pc` for the address of the first instruction",
            ),
        ),
        (
            (text, &[("$a", 1 << 32)], &[]),
            Err("the value of `$a` does not fit in 32 bits"),
        ),
        (
            (text, &[("pc", 2)], &[]),
            Err("`pc` must be a multiple of 4"),
        ),
        (
            (text, &[("sp", 256), ("r14", 5)], &[]),
            Err("the register `r14` is given twice, with two names"),
        ),
        (
            (text, &[("$a", 1)], &[(0, "1 2")]),
            Err("`1` is no byte. Write each byte with two digits, as in `78 56 34 12`"),
        ),
        (
            (text, &[("$a", 1)], &[(0, "01 02"), (1, "03")]),
            Err("the byte of memory at 0x1 is given twice"),
        ),
        (
            (
                "ADDI rd=$dst ra=$a imm=c",
                &[("$a", 1), ("#c", 0x12345)],
                &[],
            ),
            Err("instruction 1, `ADDI`, cannot hold its numbers"),
        ),
        (
            ("ADDI rd=$dst ra=$a -> $b imm=5", &[("$a", 1)], &[]),
            Err("instruction 1, `ADDI`: it only reads a register"),
        ),
    ];
    compare(toymin(), cases);
}

#[test]
fn knows_registers_that_never_change() {
    let text = "ADDI rd=zero rs1=zero imm=5\nADDI rd=$dst rs1=zero imm=5";
    let cases: &[(Given, _)] = &[
        (
            (text, &[], &[]),
            Ok(&[
                "1 ADDI: reads zero=0x0, zero: 0x0 -> 0x0",
                "2 ADDI: reads zero=0x0, $dst: unknown -> 0x5",
            ][..]),
        ),
        ((text, &[("zero", 1)], &[]), Err("`zero` is always 0x0")),
        (
            ("LW rd=zero rs1=$a offset=0", &[("$a", 0)], &[]),
            Err(
                "instruction 1, `LW`: with a register that never changes in this place, a \
                 processor may still access memory, but the ISA specification leaves the access \
                 out. So nobody can show all that it does",
            ),
        ),
    ];
    compare(riscv(), cases);
}
