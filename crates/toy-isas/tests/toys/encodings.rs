//! Encodings against the tables in the modules' documentation, relocations
//! against the operands they fill, and round trips.
use std::collections::HashMap;

use isa_abi::{
    Abi,
    elf::{ByteOrder, Formula},
};
use isa_spec::{
    bit::{Bit, BitPattern},
    machine::{Endianness, Machine},
    syntax::{Operand, OperandKind, OperandNames},
};
use rand::{RngExt, SeedableRng, rngs::StdRng};
use toy_isas::{all, random, toyflags, toymin, toymixed, toyshort};

use crate::Toy;

/// Written by hand from the tables, one for each layout.
#[test]
fn encodings_match_the_documentation() {
    for (machine, encodings) in [
        (
            toymin::machine(),
            &[
                (
                    "SLTU",
                    &[1, 2, 3][..],
                    "001011 0001 0010 0011 00000000000000",
                ),
                ("ADDI", &[1, 2, -2], "010000 0001 0010 00 1111111111111110"),
                ("SRAI", &[1, 2, 3], "011001 0001 0010 00011 0000000000000"),
                ("LUI", &[1, 5], "011010 0001 000000 0000000000000101"),
                ("LW", &[1, 4, 2], "011101 0001 0010 00 0000000000000100"),
                ("SW", &[1, 4, 2], "100000 0001 0010 00 0000000000000100"),
                ("BGEU", &[1, 2, 12], "100110 0001 0010 00 0000000000000011"),
                ("J", &[-4], "100111 00 111111111111111111111111"),
                ("CALLR", &[3], "101010 0011 0000000000000000000000"),
            ][..],
        ),
        (
            toyflags::machine(),
            &[
                ("CMP", &[2, 3], "001011 0000 0010 0011 00000000000000"),
                ("CMPI", &[2, -1], "010101 0000 0010 00 1111111111111111"),
                ("SRAI", &[1, 2, 3], "011000 0001 0010 00011 0000000000000"),
                ("LW", &[1, 4, 2], "011110 0001 0010 00 0000000000000100"),
                ("SW", &[1, 4, 2], "100001 0001 0010 00 0000000000000100"),
                ("BVC", &[8], "101011 00 000000000000000000000010"),
                ("CALLR", &[3], "101111 0011 0000000000000000000000"),
            ],
        ),
        (
            toyshort::machine(),
            &[
                ("CALL", &[6], "00001 00000000001"),
                ("LDPC", &[1, 2], "00101 001 11111111"),
                ("STSP", &[1, 8], "00111 001 00000010"),
                ("LW", &[1, 8, 2], "01100 001 010 00010"),
                ("SH", &[1, 8, 2], "01110 001 010 00100"),
                ("SRAI", &[1, 3], "10010 000 001 00011"),
                ("ADDSP", &[-4], "10011 000 11111111"),
                ("BCC", &[4], "10100 101 00000000"),
                ("CMP", &[1, 2], "10101 01001 001 010"),
                ("SETLR", &[3], "10110 00000101 011"),
                ("RET", &[], "10111 00000000001"),
            ],
        ),
        (
            toymixed::machine(),
            &[
                ("CADD", &[3, 4], "0011 00011 00100 00"),
                (
                    "CMOVNZ",
                    &[1, 2, 3],
                    "011 0000000 00011 00010 00001 00001 01",
                ),
                ("SLTIU", &[1, 2, 3], "000000000011 00010 101 00001 00010 01"),
                ("SRAI", &[1, 2, 3], "0000000 00011 00010 010 00001 00011 01"),
                ("LW", &[1, 0x48, 2], "000000010010 00010 100 00001 00100 01"),
                // The offset in words is 0x123.
                (
                    "SW",
                    &[1, 0x48c, 2],
                    "0001 00001 0010 00010 0011 010 00101 01",
                ),
                // Bits 11, 6 and 1 of the distance.
                (
                    "BGEU",
                    &[1, 2, 0x842],
                    "0000 1 00010 00001 00001 1 0 101 00110 01",
                ),
                // Bits 20, 12 and 1 of the distance.
                (
                    "CALL",
                    &[0x1002 - (1 << 20)],
                    "0000000001 1 00000001 0 00001 00111 01",
                ),
                ("CALLR", &[3], "000000000000 00011 001 00000 01000 01"),
                (
                    "ADDI32",
                    &[1, 2, -1],
                    "11111111111111111111111111111111 0001 00001 00010 10",
                ),
            ],
        ),
    ] {
        let toy = Toy::new(machine);
        for (form, operands, bits) in encodings {
            let bits = bits.replace(' ', "");
            assert_eq!(bits.len(), toy.size(form) * 8, "{form}");
            let expected = u64::from_str_radix(&bits, 2).unwrap();
            let word = toy.word(form, operands);
            assert_eq!(word, expected, "{}: {form}", toy.machine.name);
        }
    }
}

#[test]
fn instructions_are_stored_in_the_documented_byte_order() {
    for (machine, form, bytes) in [
        (toymin::machine(), "LUI", &[0x05, 0x80, 0x40, 0x68][..]),
        (toyflags::machine(), "LUI", &[0x64, 0x40, 0x80, 0x05]),
        (toyshort::machine(), "MOVI", &[0x05, 0x11]),
        // The bits that give the size are in the first byte.
        (
            toymixed::machine(),
            "MOVI32",
            &[0x82, 0x00, 0x05, 0x80, 0, 0],
        ),
    ] {
        let value = if form == "MOVI" { 5 } else { 0x8005 };
        assert_eq!(Toy::new(machine).encode(form, &[1, value]), bytes);
    }
}

/// Applying a relocation to an instruction gives the same bytes as encoding it
/// with the value.
#[test]
fn relocations_fill_the_operands() {
    // The form, its operands for a value, and the relocation's place.
    type Case = (
        &'static str,
        &'static str,
        fn(i64) -> Vec<i64>,
        &'static [i64],
    );
    let word = &[0, 1, 0x1234_abcd, 0x7fff_ffff, 0xffff_ffff];
    let halves: [Case; 2] = [
        ("HI16", "LUI", |v| vec![1, v >> 16], word),
        ("LO16", "ORI", |v| vec![1, 2, v & 0xffff], word),
    ];
    let toymin: [Case; 2] = [
        (
            "BR16",
            "BEQ",
            |v| vec![1, 2, v],
            &[-1 << 17, -4, 0, 0x1a5a4, (1 << 17) - 4],
        ),
        (
            "JMP24",
            "CALL",
            |v| vec![v],
            &[-1 << 25, -4, 0, 0x1a5_a5a4, (1 << 25) - 4],
        ),
    ];
    let toyflags: [Case; 1] = [(
        "BR24",
        "BNE",
        |v| vec![v],
        &[-1 << 25, -4, 0, 0x1a5_a5a4, (1 << 25) - 4],
    )];
    // The addend is -4, since distances start at the next instruction but one.
    let toyshort: [Case; 3] = [
        ("PC8", "BNE", |v| vec![v + 4], &[-256, -2, 0, 0xa6, 254]),
        ("PC8", "LDPC", |v| vec![1, v + 4], &[-256, -2, 0, 0xa6, 254]),
        (
            "PC11",
            "CALL",
            |v| vec![v + 4],
            &[-2048, -2, 0, 0x5a6, 2046],
        ),
    ];
    let toymixed: [Case; 4] = [
        (
            "BR12",
            "BEQ",
            |v| vec![1, 2, v],
            &[-4096, -2, 0, 0xa5a, 0x5a4, 4094],
        ),
        (
            "JMP20",
            "CALL",
            |v| vec![v],
            &[-1 << 20, -2, 0, 0xa5a5a, (1 << 20) - 2],
        ),
        ("IMM32", "MOVI32", |v| vec![1, v], word),
        ("IMM32", "ADDI32", |v| vec![1, 2, i64::from(v as i32)], word),
    ];
    for (machine, abi, cases) in [
        (
            toymin::machine(),
            toymin::abi(),
            [&halves[..], &toymin].concat(),
        ),
        (
            toyflags::machine(),
            toyflags::abi(),
            [&halves[..], &toyflags].concat(),
        ),
        (toyshort::machine(), toyshort::abi(), toyshort.to_vec()),
        (toymixed::machine(), toymixed::abi(), toymixed.to_vec()),
    ] {
        let toy = Toy::new(machine);
        for (name, form, operands, values) in &cases {
            check_relocation(&toy, &abi, name, form, operands, values);
        }
        let mut relocations = abi.elf.relocations.iter();
        let untested = relocations.find(|r| {
            r.byte_order == ByteOrder::Instruction
                && !cases
                    .iter()
                    .any(|case| r.name.ends_with(&format!("_{}", case.0)))
        });
        assert_eq!(untested, None);
    }
}

fn check_relocation(
    toy: &Toy,
    abi: &Abi,
    name: &str,
    form: &str,
    operands: &dyn Fn(i64) -> Vec<i64>,
    values: &[i64],
) {
    let name = format!("R_{}_{name}", toy.machine.name.to_uppercase());
    let mut relocations = abi.elf.relocations.iter();
    let relocation = relocations.find(|r| r.name == name).expect(&name);
    let order = toy.machine.instruction_endianness;
    let mut place = toy.encode(form, &operands(0));
    for &value in values {
        // Overwrites the previous value, not only zeros.
        relocation.apply(value, order, &mut place).expect(&name);
        assert_eq!(place, toy.encode(form, &operands(value)), "{name} {value}");
    }
    // The next value on each side. `IMM32` and the halves accept any.
    if relocation.formula == Formula::PcRelative {
        let step = i64::from(relocation.alignment);
        for value in [values[0] - step, values[values.len() - 1] + step, step / 2] {
            assert!(
                relocation.apply(value, order, &mut place).is_err(),
                "{name} {value}"
            );
        }
    }
}

fn round_trip(toy: &Toy, rng: &mut StdRng) {
    let names = OperandNames {
        register: &|number| Some(format!("r{number}")),
        target: &|distance| distance.to_string(),
    };
    let mut printed = HashMap::new();
    for (index, form) in toy.syntax.forms.iter().enumerate() {
        for _ in 0..8 {
            let pattern = &form.encodings[rng.random_range(0..form.encodings.len())];
            let bits = pattern.bits.iter().map(|bit| match bit.is_concrete() {
                true => *bit,
                false => [Bit::Low, Bit::High][rng.random_range(0..2)],
            });
            let word = BitPattern::new(bits.collect()).to_int() as u64;
            let context = format!("{} {} {word:#x}", toy.machine.name, form.form.name);
            let decoded = toy.syntax.decode(word, form.instruction.width);
            let decoded = decoded.unwrap_or_else(|e| panic!("{context}: {e}"));
            assert_eq!(decoded.form, index, "{context}");
            assert_eq!(toy.syntax.encode(&decoded), Ok(word), "{context}");
            let text = toy.syntax.format(&decoded, &names).expect(&context);
            // Different instructions must not look the same.
            let previous = printed.insert(text, word);
            assert!(previous.is_none_or(|other| other == word), "{context}");
        }
    }
}

#[test]
fn toys_round_trip() {
    let mut rng = StdRng::seed_from_u64(1);
    for (machine, _) in all() {
        round_trip(&Toy::new(machine), &mut rng);
    }
}

#[test]
fn random_isas_round_trip() {
    let mut rng = StdRng::seed_from_u64(2);
    for seed in 0..200 {
        let machine = random::machine(seed);
        machine
            .validate()
            .unwrap_or_else(|e| panic!("seed {seed}: {e}"));
        let again = format!("{:?}", random::machine(seed));
        assert_eq!(format!("{machine:?}"), again, "seed {seed}");
        round_trip(&Toy::new(machine), &mut rng);
    }
}

/// Every feature that the generator can choose appears, so that later tests
/// which use these ISAs cover it.
#[test]
fn random_isas_vary() {
    let machines: Vec<_> = (0..200).map(random::machine).collect();
    let count = |feature: &dyn Fn(&Machine) -> bool| {
        machines.iter().filter(|machine| feature(machine)).count()
    };
    for order in [Endianness::Little, Endianness::Big] {
        assert!(count(&|m| m.instruction_endianness == order) > 50);
        assert!(count(&|m| m.data_endianness == order) > 50);
    }
    for width in [16, 32, 48, 64] {
        assert!(count(&|m| m.isa.instructions.iter().any(|i| i.width == width)) > 50);
    }
    assert!(count(&|m| m.instruction_alignment > 2) > 10);
    for slots in 0..=2 {
        assert!(count(&|m| m.delay_slots == slots) > 30);
    }
    let features: [fn(&Operand) -> bool; 5] = [
        |o| o.fields.len() == 3,
        |o| o.low_zeros == 2,
        |o| o.kind == OperandKind::Immediate { signed: true },
        |o| o.kind == OperandKind::Immediate { signed: false },
        |o| matches!(o.kind, OperandKind::Names(_)),
    ];
    for feature in features {
        assert!(
            count(&|m| m
                .syntax
                .forms
                .iter()
                .any(|f| f.operands.iter().any(feature)))
                > 50
        );
    }
    assert!(count(&|m| m.syntax.forms.iter().any(|f| !f.fixed.is_empty())) > 50);
}
