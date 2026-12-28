//! Small programs, which test how instructions work together: calls, delay
//! slots, stack use, loops, and constants stored near the code.
use isa_spec::{evaluator::Runner, machine::Endianness, semantic_matching::BitWord};
use toy_isas::{toyflags, toymin, toymixed, toyshort};

use crate::{Toy, set_byte};
use Arg::{To, Value};
use Item::{Align, Inst, Label, Word32};

const CODE: u32 = 0x100;
const DATA: i64 = 0x400;
const STACK_TOP: u32 = 0x500;

#[derive(Clone, Copy)]
enum Arg {
    Value(i64),
    /// The distance to a label.
    To(&'static str),
}

enum Item<'a> {
    Label(&'static str),
    Inst(&'static str, &'a [Arg]),
    Word32(u32),
    Align(usize),
}

/// The bytes of `program`. `address_of` gives the address of a label.
fn assemble(toy: &Toy, program: &[Item], address_of: &dyn Fn(&str) -> u32) -> Vec<u8> {
    let mut bytes = vec![];
    for item in program {
        let here = CODE + bytes.len() as u32;
        match item {
            Label(_) => {}
            Inst(form, args) => {
                let distance = |label| i64::from(address_of(label)) - i64::from(here);
                let args = args.iter().map(|arg| match arg {
                    Value(value) => *value,
                    To(label) => distance(label),
                });
                bytes.extend(toy.encode(form, &args.collect::<Vec<_>>()));
            }
            Word32(value) => bytes.extend(match toy.machine.data_endianness {
                Endianness::Little => value.to_le_bytes(),
                Endianness::Big => value.to_be_bytes(),
            }),
            Align(alignment) => bytes.resize(bytes.len().next_multiple_of(*alignment), 0),
        }
    }
    bytes
}

/// Runs `program` up to the label `exit`. Returns the general registers and the
/// first eight bytes of data.
fn run(toy: &Toy, program: &[Item]) -> (Vec<u32>, Vec<u8>) {
    // Sizes do not depend on labels, so any distance that every operand can
    // hold is enough to find the addresses.
    let address_of = |label: &str| {
        let is_label = |item: &Item| matches!(item, Label(name) if *name == label);
        let position = program.iter().position(is_label).expect(label);
        let mut address = CODE as usize;
        for item in &program[..position] {
            address = match item {
                Label(_) => address,
                Inst(form, _) => address + toy.size(form),
                Word32(_) => address + 4,
                Align(alignment) => address.next_multiple_of(*alignment),
            };
        }
        address as u32
    };
    let mut state = toy.state(CODE);
    for (address, byte) in (CODE..).zip(assemble(toy, program, &address_of)) {
        set_byte(&mut state, address, byte);
    }
    for address in DATA as u32..STACK_TOP {
        set_byte(&mut state, address, 0xa5);
    }
    let sp = toy.machine.isa.sp.register.identifier;
    let top = BitWord::new(STACK_TOP.into(), 32);
    state.registers.insert(sp.into(), top);

    let exit = address_of("exit");
    let pc = u128::from(toy.machine.isa.pc.identifier);
    let mut runner = Runner::new(toy.machine).unwrap();
    for _ in 0..500 {
        if state.registers[&pc].value == exit.into() {
            assert_eq!(state.registers[&sp.into()], top, "stack pointer");
            let registers = (0..32).map_while(|id| state.registers.get(&id));
            let data = DATA as u128..DATA as u128 + 8;
            return (
                registers.map(|r| r.value as u32).collect(),
                data.map(|address| state.memory[&(address, 8)].value as u8)
                    .collect(),
            );
        }
        runner.step(&mut state).unwrap();
    }
    panic!("{} did not reach the exit", toy.machine.name);
}

#[test]
fn toymin_program() {
    let toy = Toy::new(toymin::machine());
    let (registers, data) = run(
        &toy,
        &[
            Inst("LUI", &[Value(0), Value(0)]),
            Inst("ORI", &[Value(0), Value(0), Value(DATA)]),
            Inst("XOR", &[Value(1), Value(1), Value(1)]),
            Inst("ADDI", &[Value(1), Value(1), Value(4)]),
            Inst("CALL", &[To("fn_work")]),
            Label("exit"),
            Inst("NOP", &[]), // Gives the function another address.
            Label("fn_work"),
            Inst("ADDI", &[Value(14), Value(14), Value(-4)]),
            Inst("SW", &[Value(15), Value(0), Value(14)]),
            Inst("XOR", &[Value(5), Value(5), Value(5)]),
            Inst("ADDI", &[Value(6), Value(5), Value(0x5a)]),
            Inst("SB", &[Value(6), Value(0), Value(0)]),
            Inst("LBU", &[Value(7), Value(0), Value(0)]),
            Inst("ADDI", &[Value(6), Value(5), Value(0x123)]),
            Inst("SH", &[Value(6), Value(2), Value(0)]),
            Inst("LHU", &[Value(8), Value(2), Value(0)]),
            Inst("SW", &[Value(8), Value(4), Value(0)]),
            Inst("LW", &[Value(9), Value(4), Value(0)]),
            Inst("ADD", &[Value(5), Value(5), Value(9)]),
            Inst("ADD", &[Value(5), Value(5), Value(7)]),
            Inst("XOR", &[Value(6), Value(6), Value(6)]),
            Label("loop"),
            Inst("ADD", &[Value(5), Value(5), Value(6)]),
            Inst("ADDI", &[Value(6), Value(6), Value(1)]),
            Inst("BGE", &[Value(1), Value(6), To("loop")]),
            Inst("MOV", &[Value(0), Value(5)]),
            Inst("LW", &[Value(15), Value(0), Value(14)]),
            Inst("ADDI", &[Value(14), Value(14), Value(4)]),
            Inst("JR", &[Value(15)]),
        ],
    );
    assert_eq!(registers[0], 0x123 + 0x5a + 10);
    assert_eq!(data, [0x5a, 0xa5, 0x23, 0x01, 0x23, 0x01, 0, 0]);
}

#[test]
fn toyflags_program() {
    let toy = Toy::new(toyflags::machine());
    let (registers, data) = run(
        &toy,
        &[
            Inst("LUI", &[Value(0), Value(0)]),
            Inst("ORI", &[Value(0), Value(0), Value(DATA)]),
            Inst("XOR", &[Value(1), Value(1), Value(1)]),
            Inst("ADDI", &[Value(1), Value(1), Value(4)]),
            Inst("CALL", &[To("fn_work")]),
            Inst("ADDI", &[Value(2), Value(1), Value(1)]), // delay slot: r2 = 5
            Label("exit"),
            Inst("NOP", &[]), // Gives the function another address.
            Label("fn_work"),
            Inst("ADDI", &[Value(14), Value(14), Value(-4)]),
            Inst("SW", &[Value(15), Value(0), Value(14)]),
            Inst("XOR", &[Value(5), Value(5), Value(5)]),
            Inst("ADDI", &[Value(6), Value(5), Value(-3)]),
            Inst("SB", &[Value(6), Value(0), Value(0)]),
            Inst("LB", &[Value(7), Value(0), Value(0)]),
            Inst("LBU", &[Value(8), Value(0), Value(0)]),
            Inst("ADDI", &[Value(6), Value(5), Value(0x100)]),
            Inst("SH", &[Value(6), Value(2), Value(0)]),
            Inst("LHU", &[Value(9), Value(2), Value(0)]),
            Inst("SW", &[Value(9), Value(4), Value(0)]),
            Inst("CMPI", &[Value(1), Value(4)]),
            Inst("LW", &[Value(10), Value(4), Value(0)]), // must leave Z=1 unchanged
            Inst("BNE", &[To("bad")]),
            Inst("NOP", &[]),
            Inst("SUBI", &[Value(6), Value(2), Value(1)]), // r6 = 5 - 1 = 4
            Label("loop"),
            Inst("ADD", &[Value(5), Value(5), Value(6)]),
            Inst("SUBI", &[Value(6), Value(6), Value(1)]),
            Inst("BNE", &[To("loop")]),
            Inst("NOP", &[]),
            Inst("ADD", &[Value(5), Value(5), Value(7)]),
            Inst("ADD", &[Value(5), Value(5), Value(8)]),
            Inst("ADD", &[Value(5), Value(5), Value(10)]),
            Inst("MOV", &[Value(0), Value(5)]),
            Inst("LW", &[Value(15), Value(0), Value(14)]),
            Inst("ADDI", &[Value(14), Value(14), Value(4)]),
            Inst("JR", &[Value(15)]),
            Inst("NOP", &[]),
            Label("bad"),
            Inst("ADDI", &[Value(0), Value(5), Value(-99)]),
            Inst("JR", &[Value(15)]),
            Inst("NOP", &[]),
        ],
    );
    assert_eq!(registers[0], 10 - 3 + 253 + 256);
    assert_eq!(data, [0xfd, 0xa5, 0x01, 0x00, 0, 0, 0x01, 0x00]);
}

#[test]
fn toyshort_program() {
    let toy = Toy::new(toyshort::machine());
    let (registers, data) = run(
        &toy,
        &[
            Inst("LDPC", &[Value(0), To("const_buf")]),
            Inst("LDPC", &[Value(1), To("const_magic")]),
            Inst("CALL", &[To("fn_work")]),
            Label("exit"),
            Inst("NOP", &[]), // Gives the function another address.
            Label("fn_work"),
            Inst("ADDSP", &[Value(-4)]),
            Inst("MOVLR", &[Value(5)]),
            Inst("STSP", &[Value(5), Value(0)]),
            Inst("MOVI", &[Value(2), Value(0x20)]),
            Inst("SB", &[Value(2), Value(0), Value(0)]),
            Inst("LBU", &[Value(3), Value(0), Value(0)]),
            Inst("MOVI", &[Value(2), Value(0x34)]),
            Inst("SH", &[Value(2), Value(2), Value(0)]),
            Inst("LHU", &[Value(4), Value(2), Value(0)]),
            Inst("SW", &[Value(1), Value(4), Value(0)]),
            Inst("LW", &[Value(5), Value(4), Value(0)]),
            Inst("MOVI", &[Value(6), Value(0)]),
            Inst("MOVI", &[Value(2), Value(5)]),
            Label("loop"),
            Inst("ADD", &[Value(6), Value(2)]),
            Inst("ADDI", &[Value(2), Value(-1)]),
            Inst("CMPI", &[Value(2), Value(0)]),
            Inst("BNE", &[To("loop")]),
            Inst("ADD", &[Value(6), Value(3)]),
            Inst("ADD", &[Value(6), Value(4)]),
            Inst("ADD", &[Value(6), Value(5)]),
            Inst("MOV", &[Value(0), Value(6)]),
            Inst("LDSP", &[Value(5), Value(0)]),
            Inst("SETLR", &[Value(5)]),
            Inst("ADDSP", &[Value(4)]),
            Inst("RET", &[]),
            Align(4),
            Label("const_buf"),
            Word32(DATA as u32),
            Label("const_magic"),
            Word32(0x1234_0000),
        ],
    );
    assert_eq!(registers[0], 0x1234_0000 + 15 + 0x20 + 0x34);
    assert_eq!(data, [0x20, 0xa5, 0x34, 0, 0, 0, 0x34, 0x12]);
}

#[test]
fn toymixed_program() {
    let toy = Toy::new(toymixed::machine());
    let (registers, data) = run(
        &toy,
        &[
            Inst("MOVI32", &[Value(18), Value(DATA)]),
            Inst("MOVI32", &[Value(19), Value(0xabcd_1200)]),
            Inst("CALL", &[To("fn_work")]),
            Label("exit"),
            Inst("NOP", &[]), // Gives the function another address.
            Label("fn_work"),
            Inst("ADDI", &[Value(2), Value(2), Value(-4)]),
            Inst("SW", &[Value(1), Value(0), Value(2)]),
            Inst("ADDI", &[Value(0), Value(0), Value(99)]), // r0 stays 0
            Inst("ADDI", &[Value(3), Value(0), Value(0x11)]),
            Inst("SB", &[Value(3), Value(0), Value(18)]),
            Inst("LBU", &[Value(4), Value(0), Value(18)]),
            Inst("ADDI", &[Value(3), Value(0), Value(0x22)]),
            Inst("SH", &[Value(3), Value(2), Value(18)]),
            Inst("LHU", &[Value(5), Value(2), Value(18)]),
            Inst("SW", &[Value(19), Value(4), Value(18)]),
            Inst("LW", &[Value(6), Value(4), Value(18)]),
            Inst("CMV", &[Value(7), Value(0)]),
            Inst("ADDI", &[Value(3), Value(0), Value(4)]),
            Label("loop"),
            Inst("CADD", &[Value(7), Value(3)]),
            Inst("ADDI", &[Value(3), Value(3), Value(-1)]),
            Inst("BNE", &[Value(3), Value(0), To("loop")]),
            Inst("ADDI", &[Value(10), Value(0), Value(5)]),
            Inst("CMV", &[Value(11), Value(0)]),
            Inst("CMOVZ", &[Value(11), Value(7), Value(3)]),
            Inst("CMOVNZ", &[Value(11), Value(10), Value(3)]),
            Inst("CADD", &[Value(11), Value(4)]),
            Inst("CADD", &[Value(11), Value(5)]),
            Inst("CADD", &[Value(11), Value(6)]),
            Inst("CMV", &[Value(18), Value(11)]),
            Inst("LW", &[Value(1), Value(0), Value(2)]),
            Inst("ADDI", &[Value(2), Value(2), Value(4)]),
            Inst("CRET", &[]),
        ],
    );
    assert_eq!(registers[18], 0xabcd_1200 + 10 + 0x11 + 0x22);
    assert_eq!(data, [0x11, 0xa5, 0x22, 0, 0x00, 0x12, 0xcd, 0xab]);
}
