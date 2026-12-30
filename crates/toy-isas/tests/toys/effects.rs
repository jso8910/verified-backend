//! What each instruction does, against arithmetic written separately here.
//!
//! Every check compares the whole state, so an instruction must also leave
//! everything else unchanged.
use std::{cell::RefCell, collections::BTreeSet};

use isa_spec::{
    evaluator::{PcConvention, PreparedInstruction},
    machine::{Endianness, Machine, word_to_bits},
    semantic_matching::BitWord,
};
use toy_isas::{toyflags, toymin, toymixed, toyshort};

use crate::{Toy, set_byte};

/// Address of the instruction, far enough from both ends for every jump.
const HERE: u32 = 0x2000_0100;
/// Address of the loaded or stored data.
const THERE: u32 = 0x3000_0000;

const VALUES: [u32; 10] = [
    0,
    1,
    2,
    31,
    32,
    0x7fff_ffff,
    0x8000_0000,
    0xffff_ffff,
    0x1234_5678,
    0xdead_beef,
];

const OPERATIONS: [(&str, fn(u32, u32) -> u32); 10] = [
    ("ADD", u32::wrapping_add),
    ("SUB", u32::wrapping_sub),
    ("AND", |a, b| a & b),
    ("OR", |a, b| a | b),
    ("XOR", |a, b| a ^ b),
    ("SLL", |a, b| a << (b % 32)),
    ("SRL", |a, b| a >> (b % 32)),
    ("SRA", |a, b| (a as i32 >> (b % 32)) as u32),
    // Flipping the top bit gives signed numbers the order of unsigned ones.
    ("SLT", |a, b| (a ^ 1 << 31 < b ^ 1 << 31).into()),
    ("SLTU", |a, b| (a < b).into()),
];

const COMPARE_BRANCHES: [(&str, fn(u32, u32) -> bool); 6] = [
    ("BEQ", |a, b| a == b),
    ("BNE", |a, b| a != b),
    ("BLT", |a, b| (a as i32) < b as i32),
    ("BGE", |a, b| a as i32 >= b as i32),
    ("BLTU", |a, b| a < b),
    ("BGEU", |a, b| a >= b),
];

/// Conditions on the flags Z, N, C and V.
const FLAG_BRANCHES: [(&str, fn([bool; 4]) -> bool); 10] = [
    ("BEQ", |[z, ..]| z),
    ("BNE", |[z, ..]| !z),
    ("BLT", |[_, n, _, v]| n != v),
    ("BGE", |[_, n, _, v]| n == v),
    ("BCS", |[_, _, c, _]| c),
    ("BCC", |[_, _, c, _]| !c),
    ("BMI", |[_, n, ..]| n),
    ("BPL", |[_, n, ..]| !n),
    ("BVS", |[.., v]| v),
    ("BVC", |[.., v]| !v),
];

/// The flags Z, N, C and V after an operation.
fn flags_after(operation: &str, a: u32, b: u32, result: u32) -> [bool; 4] {
    let (signed, wide) = (a as i32 as i64, b as i32 as i64);
    let (carry, exact) = match operation {
        "ADD" => (u64::from(a) + u64::from(b) > u32::MAX.into(), signed + wide),
        // Set if nothing was borrowed.
        "SUB" => (a >= b, signed - wide),
        _ => (false, (result as i32).into()),
    };
    let overflow = i32::try_from(exact).is_err();
    [result == 0, result >> 31 == 1, carry, overflow]
}

struct Checker {
    toy: Toy,
    /// `rd = rd op b` instead of `rd = ra op b`.
    two_address: bool,
    /// Numbers of the first of the four flags, and whether calculations set
    /// them too, not only comparisons.
    flags: Option<(u8, bool)>,
    pc: u8,
    covered: RefCell<BTreeSet<&'static str>>,
}

type Registers = Vec<(u8, u32)>;

impl Checker {
    fn new(machine: Machine, two_address: bool, flags: Option<(u8, bool)>) -> Self {
        Self {
            pc: machine.isa.pc.identifier,
            toy: Toy::new(machine),
            two_address,
            flags,
            covered: RefCell::default(),
        }
    }

    /// Runs one instruction with registers `before`, and checks that it changes
    /// exactly the registers in `after`. Without a new value, the PC must move
    /// to the next instruction.
    fn check(
        &self,
        form: &'static str,
        operands: &[i64],
        before: &[(u8, u32)],
        after: &[(u8, u32)],
    ) {
        self.check_memory(form, operands, before, after, [[0; 4]; 2]);
    }

    /// Also checks the four bytes at `THERE`, before and after.
    fn check_memory(
        &self,
        form: &'static str,
        operands: &[i64],
        before: &[(u8, u32)],
        after: &[(u8, u32)],
        memory: [[u8; 4]; 2],
    ) {
        self.covered.borrow_mut().insert(form);
        let size = self.toy.size(form);
        let bits = word_to_bits(self.toy.word(form, operands).into(), size * 8);
        let decoded = self.toy.machine.isa.decode(&bits).unwrap();
        let prepared = PreparedInstruction::for_machine(&decoded, self.toy.machine).unwrap();

        let mut state = self.toy.state(HERE);
        let set = |state: &mut isa_spec::semantic_matching::MachineState,
                   registers: &[(u8, u32)],
                   bytes: [u8; 4]| {
            for &(id, value) in registers {
                let register = state.registers.get_mut(&u128::from(id)).unwrap();
                *register = BitWord::new(value.into(), register.width);
            }
            for (address, byte) in (THERE..).zip(bytes) {
                set_byte(state, address, byte);
            }
        };
        set(&mut state, before, memory[0]);
        let mut expected = state.clone();
        set(&mut expected, &[(self.pc, HERE + size as u32)], memory[1]);
        set(&mut expected, after, memory[1]);

        let convention = PcConvention {
            read_offset: self.toy.machine.pc_read_offset,
            instruction_bytes: size as u32,
        };
        convention.step(&prepared, &mut state).unwrap();
        assert_eq!(state, expected, "{form} {operands:?} {before:x?}");
    }

    fn has(&self, form: &str) -> bool {
        self.toy.syntax.forms.iter().any(|f| f.form.name == form)
    }

    fn flag_values(&self, flags: [bool; 4]) -> Registers {
        let first = self.flags.unwrap().0;
        (first..).zip(flags.map(Into::into)).collect()
    }

    /// Calculates register 1 from a register that holds `a` and `last`, which
    /// is an immediate or the number of a register that holds `b`.
    fn check_result(&self, form: &'static str, last: i64, operation: &str, a: u32, b: u32) {
        let result = OPERATIONS.iter().find(|op| op.0 == operation).unwrap().1(a, b);
        let mut after = vec![(1, result)];
        if let Some((_, true)) = self.flags {
            after.extend(self.flag_values(flags_after(operation, a, b, result)));
        }
        let (operands, source) = match self.two_address {
            true => (vec![1, last], 1),
            false => (vec![1, 2, last], 2),
        };
        self.check(form, &operands, &[(3, b), (source, a)], &after);
    }

    fn register_operations(&self) {
        for (form, _) in OPERATIONS.into_iter().filter(|op| self.has(op.0)) {
            for a in VALUES {
                for b in VALUES {
                    self.check_result(form, 3, form, a, b);
                }
                // The same register twice.
                let source = if self.two_address { 1 } else { 2 };
                self.check_result(form, source, form, a, a);
            }
        }
    }

    /// Immediates of `bits` bits. `forms` says which are signed.
    fn immediate_operations(&self, bits: u32, forms: &[(&'static str, bool)]) {
        for &(form, signed) in forms {
            let operation = form.replace('I', "");
            for value in numbers(bits, signed) {
                for a in VALUES {
                    self.check_result(form, value, &operation, a, value as u32);
                }
            }
        }
        for (form, operation) in [("SLLI", "SLL"), ("SRLI", "SRL"), ("SRAI", "SRA")] {
            for amount in 0..32 {
                for a in VALUES {
                    self.check_result(form, amount, operation, a, amount as u32);
                }
            }
        }
    }

    /// Offsets of `bits` bits. If `scaled`, they count in units of the size.
    fn memory(&self, bits: u32, signed: bool, scaled: bool) {
        let order = self.toy.machine.data_endianness;
        // The lowest bytes of `value`, then what is left of `old`.
        let stored = |value: u32, size: usize, old: [u8; 4]| {
            let mut bytes = old;
            match order {
                Endianness::Little => bytes[..size].copy_from_slice(&value.to_le_bytes()[..size]),
                Endianness::Big => bytes[..size].copy_from_slice(&value.to_be_bytes()[4 - size..]),
            }
            bytes
        };
        let old = [0x99, 0xaa, 0xbb, 0xcc];
        type Load = fn(u32) -> u32;
        let loads: [(&str, usize, Load); 5] = [
            ("LB", 1, |v| v as i8 as u32),
            ("LBU", 1, |v| v as u8 as u32),
            ("LH", 2, |v| v as i16 as u32),
            ("LHU", 2, |v| v as u16 as u32),
            ("LW", 4, |v| v),
        ];
        let stores = [("SB", 1), ("SH", 2), ("SW", 4)];
        let base = |offset| THERE.wrapping_sub(offset as u32);
        for value in VALUES {
            for offset in numbers(bits, signed) {
                for (form, size, extend) in loads.into_iter().filter(|load| self.has(load.0)) {
                    let offset = if scaled { offset * size as i64 } else { offset };
                    let bytes = stored(value, size, old);
                    let after = [(1, extend(value))];
                    let operands = [1, offset, 2];
                    self.check_memory(form, &operands, &[(2, base(offset))], &after, [bytes; 2]);
                }
                for (form, size) in stores {
                    let offset = if scaled { offset * size as i64 } else { offset };
                    let before = [(1, value), (2, base(offset))];
                    let memory = [old, stored(value, size, old)];
                    self.check_memory(form, &[1, offset, 2], &before, &[], memory);
                }
            }
        }
    }

    /// `cmp`, and `cmpi` with a signed immediate of `bits` bits.
    fn comparisons(&self, bits: u32) {
        let after = |a: u32, b| self.flag_values(flags_after("SUB", a, b, a.wrapping_sub(b)));
        for a in VALUES {
            for b in VALUES {
                self.check("CMP", &[2, 3], &[(2, a), (3, b)], &after(a, b));
            }
            for value in numbers(bits, true) {
                self.check("CMPI", &[2, value], &[(2, a)], &after(a, value as u32));
            }
        }
    }

    fn compare_branches(&self, distances: &[i64]) {
        for (form, taken) in COMPARE_BRANCHES {
            for a in VALUES {
                for b in VALUES {
                    for &distance in distances {
                        let after = taken(a, b).then(|| (self.pc, target(distance)));
                        let after: Vec<_> = after.into_iter().collect();
                        self.check(form, &[1, 2, distance], &[(1, a), (2, b)], &after);
                    }
                }
            }
        }
    }

    fn flag_branches(&self, distances: &[i64]) {
        for (form, taken) in FLAG_BRANCHES.into_iter().filter(|b| self.has(b.0)) {
            for bits in 0..16 {
                let flags = [1, 2, 4, 8].map(|bit| bits & bit != 0);
                for &distance in distances {
                    let after = taken(flags).then(|| (self.pc, target(distance)));
                    let after: Vec<_> = after.into_iter().collect();
                    self.check(form, &[distance], &self.flag_values(flags), &after);
                }
            }
        }
    }

    /// Calls store the address `link_bytes` after them in register `link`.
    fn jumps(&self, distances: &[i64], link: u8, link_bytes: u32) {
        let link = (link, HERE + link_bytes);
        for &distance in distances {
            let jump = (self.pc, target(distance));
            self.check("J", &[distance], &[], &[jump]);
            self.check("CALL", &[distance], &[], &[jump, link]);
        }
        let jump = (self.pc, THERE);
        self.check("JR", &[5], &[(5, THERE)], &[jump]);
        self.check("CALLR", &[3], &[(3, THERE)], &[jump, link]);
        if self.has("RET") {
            self.check("RET", &[], &[(link.0, THERE)], &[jump]);
        }
        // Reads the target before it writes the return address.
        if self
            .toy
            .syntax
            .instruction("CALLR", &[link.0.into()])
            .is_ok()
        {
            self.check("CALLR", &[link.0.into()], &[(link.0, THERE)], &[jump, link]);
        }
    }

    fn all_forms_are_covered(&self) {
        let forms = self.toy.syntax.forms.iter().map(|f| f.form.name.as_str());
        assert_eq!(*self.covered.borrow(), forms.collect());
    }
}

fn target(distance: i64) -> u32 {
    HERE.wrapping_add(distance as u32)
}

/// Both ends of the range of a number of `bits` bits, and some between.
fn numbers(bits: u32, signed: bool) -> Vec<i64> {
    match signed {
        true => vec![-1 << (bits - 1), -1, 0, 1, 5, (1 << (bits - 1)) - 1],
        false => vec![0, 1, 5, 1 << (bits - 1), (1 << bits) - 1],
    }
}

#[test]
fn toymin_effects() {
    let checker = Checker::new(toymin::machine(), false, None);
    checker.check("NOP", &[], &[], &[]);
    checker.check("MOV", &[1, 2], &[(2, 77)], &[(1, 77)]);
    checker.check("LUI", &[1, 0x8001], &[], &[(1, 0x8001_0000)]);
    checker.register_operations();
    let (signed, unsigned) = (true, false);
    checker.immediate_operations(
        16,
        &[
            ("ADDI", signed),
            ("ANDI", unsigned),
            ("ORI", unsigned),
            ("XORI", signed),
            ("SLTI", signed),
            ("SLTIU", unsigned),
        ],
    );
    checker.memory(16, true, false);
    checker.compare_branches(&[-1 << 17, 16, (1 << 17) - 4]);
    checker.jumps(&[-1 << 25, 16, (1 << 25) - 4], 15, 4);
    checker.all_forms_are_covered();
}

#[test]
fn toyflags_effects() {
    let checker = Checker::new(toyflags::machine(), false, Some((16, true)));
    checker.check("NOP", &[], &[], &[]);
    checker.check("MOV", &[1, 2], &[(2, 77)], &[(1, 77)]);
    checker.check("LUI", &[1, 0x8001], &[], &[(1, 0x8001_0000)]);
    checker.register_operations();
    let (signed, unsigned) = (true, false);
    checker.immediate_operations(
        16,
        &[
            ("ADDI", signed),
            ("SUBI", signed),
            ("ANDI", unsigned),
            ("ORI", unsigned),
            ("XORI", signed),
        ],
    );
    checker.memory(16, true, false);
    checker.comparisons(16);
    let distances = [-1 << 25, 16, (1 << 25) - 4];
    checker.flag_branches(&distances);
    // The return address is after the delay slot.
    checker.jumps(&distances, 15, 8);
    checker.all_forms_are_covered();
}

#[test]
fn toyshort_effects() {
    let checker = Checker::new(toyshort::machine(), true, Some((10, false)));
    let (sp, lr) = (8, 9);
    checker.check("NOP", &[], &[], &[]);
    checker.check("MOV", &[1, 2], &[(2, 77)], &[(1, 77)]);
    checker.check("MOVI", &[1, 255], &[], &[(1, 255)]);
    checker.check("MOVSP", &[1], &[(sp, 77)], &[(1, 77)]);
    checker.check("SETSP", &[1], &[(1, 77)], &[(sp, 77)]);
    checker.check("MOVLR", &[1], &[(lr, 77)], &[(1, 77)]);
    checker.check("SETLR", &[1], &[(1, 77)], &[(lr, 77)]);
    checker.check("ADDSP", &[-512], &[(sp, THERE)], &[(sp, THERE - 512)]);
    checker.check("ADDSP", &[508], &[(sp, THERE)], &[(sp, THERE + 508)]);
    checker.register_operations();
    checker.immediate_operations(8, &[("ADDI", true)]);
    checker.memory(5, false, true);
    let data = [0x78, 0x56, 0x34, 0x12];
    for offset in [0, 8, 1020] {
        let base = (sp, THERE - offset as u32);
        checker.check_memory(
            "LDSP",
            &[1, offset],
            &[base],
            &[(1, 0x1234_5678)],
            [data; 2],
        );
        let before = [base, (1, 0x1234_5678)];
        checker.check_memory("STSP", &[1, offset], &before, &[], [[0; 4], data]);
    }
    checker.comparisons(8);
    // Distances start four bytes after the instruction.
    checker.flag_branches(&[4 - 256, 10, 4 + 254]);
    checker.jumps(&[4 - 2048, 10, 4 + 2046], lr, 2);
    ldpc(&checker);
    checker.all_forms_are_covered();
}

/// Loads near the instruction, not at `THERE`.
fn ldpc(checker: &Checker) {
    checker.covered.borrow_mut().insert("LDPC");
    for distance in [4 - 256, 8, 4 + 252] {
        let toy = &checker.toy;
        let bits = word_to_bits(toy.word("LDPC", &[1, distance]).into(), 16);
        let decoded = toy.machine.isa.decode(&bits).unwrap();
        let prepared = PreparedInstruction::for_machine(&decoded, toy.machine).unwrap();
        let mut state = toy.state(HERE);
        for (address, byte) in (target(distance)..).zip([0x78, 0x56, 0x34, 0x12]) {
            set_byte(&mut state, address, byte);
        }
        let convention = PcConvention {
            read_offset: 4,
            instruction_bytes: 2,
        };
        convention.step(&prepared, &mut state).unwrap();
        assert_eq!(state.registers[&1].value, 0x1234_5678);
    }
}

#[test]
fn toymixed_effects() {
    let checker = Checker::new(toymixed::machine(), false, None);
    let lr = 1;
    checker.check("NOP", &[], &[], &[]);
    checker.check("CRET", &[], &[(lr, THERE)], &[(32, THERE)]);
    checker.check("CJR", &[3], &[(3, THERE)], &[(32, THERE)]);
    checker.check("CMV", &[1, 2], &[(2, 77)], &[(1, 77)]);
    for a in VALUES {
        checker.check("MOVI32", &[1, a.into()], &[], &[(1, a)]);
        for b in VALUES {
            let sum = (1, a.wrapping_add(b));
            checker.check("CADD", &[1, 2], &[(1, a), (2, b)], &[sum]);
            checker.check("ADDI32", &[1, 2, (b as i32).into()], &[(2, a)], &[sum]);
            let before = [(1, 77), (2, a), (3, b)];
            for (form, moves) in [("CMOVZ", b == 0), ("CMOVNZ", b != 0)] {
                let after = [(1, if moves { a } else { 77 })];
                checker.check(form, &[1, 2, 3], &before, &after);
            }
        }
    }
    // Register 0 reads as zero, whatever the state holds, and never changes.
    checker.check("ADD", &[1, 0, 2], &[(2, 77)], &[(1, 77)]);
    checker.check_memory("SW", &[0, 0, 2], &[(2, THERE)], &[], [[9; 4], [0; 4]]);
    checker.check("ADD", &[0, 2, 3], &[(2, 77)], &[]);
    checker.check("CMOVZ", &[0, 2, 0], &[(2, 77)], &[]);
    checker.check("CJR", &[0], &[], &[(32, 0)]);

    checker.register_operations();
    let (signed, unsigned) = (true, false);
    checker.immediate_operations(
        12,
        &[
            ("ADDI", signed),
            ("ANDI", unsigned),
            ("ORI", unsigned),
            ("XORI", signed),
            ("SLTI", signed),
            ("SLTIU", unsigned),
        ],
    );
    checker.memory(12, true, true);
    checker.compare_branches(&[-4096, 10, 4094]);
    checker.jumps(&[-1 << 20, 10, (1 << 20) - 2], lr, 4);
    checker.all_forms_are_covered();
}
