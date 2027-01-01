//! What each ISA can add, compare and use as an address. The expected ranges are from the
//! encodings that the ISAs' manuals and the comments of the toy ISAs describe.
use std::cell::Cell;

use isa_abi::Abi;
use isa_spec::{
    instruction_semantics::{
        Effect, Expr, RegisterValue, and_expr, bool_const, constant, derived_value, equal, extract,
        read_register_field, register_field,
    },
    isa_specification::{Instruction, InstructionField, field_in},
    machine::Machine,
};
use model::{
    TargetModel,
    processor::{Addresses, Numbers, Processor, Range},
};

fn derive((machine, abi): (Machine, Abi)) -> Processor {
    let model = TargetModel::derive(&machine, &abi).unwrap();
    Processor::derive(&model).unwrap()
}

fn toy(name: &str) -> Processor {
    changed(name, &[], |_| {})
}

/// A toy ISA in which some instructions are different.
fn changed(name: &str, instructions: &[&str], change: impl Fn(&mut Instruction)) -> Processor {
    let mut toys = toy_isas::all().into_iter();
    let found = toys.find(|(machine, _)| machine.name == name);
    let (mut machine, abi) = found.unwrap();
    for name in instructions {
        let mut all = machine.isa.instructions.iter_mut();
        change(all.find(|i| i.name.eq_ignore_ascii_case(name)).unwrap());
    }
    derive((machine, abi))
}

/// The effects that `is_changed` accepts happen only if a register has an odd value.
fn only_if_odd(instruction: &mut Instruction, register: &str, is_changed: fn(&Effect) -> bool) {
    let is_odd = extract(read_register_field(register, 32), 0, 0);
    for effect in instruction.effects.iter_mut().filter(|e| is_changed(e)) {
        let (Effect::WriteRegister { guard, .. } | Effect::WriteMemory { guard, .. }) = effect;
        let old = std::mem::replace(guard, bool_const(true));
        *guard = and_expr(old, is_odd.clone());
    }
}

fn numbers(ranges: &[(i32, i32, u32)]) -> Numbers {
    let ranges = ranges.iter();
    Numbers(
        ranges
            .map(|&(first, last, step)| Range { first, last, step })
            .collect(),
    )
}

/// The largest offset for everything, which GlobalMerge uses. Only loads and stores of bytes
/// have less than the others on toyshort, and only those of halfwords on ARM, where additions
/// reach 256 too, but not 257.
#[test]
fn common_offsets() {
    let of = |processor: Processor| processor.common_offset();
    let toys = ["toymin", "toyflags", "toymixed", "toyshort"];
    assert_eq!(toys.map(|name| of(toy(name))), [0x7fff, 0x7fff, 2047, 31]);
    let riscv = derive((isa_riscv::machine(), isa_riscv::abi::ilp32()));
    assert_eq!(of(riscv.clone()), 2047);
    assert_eq!(
        of(derive((isa_or1k::machine(), isa_or1k::abi::abi()))),
        0x7fff
    );
    assert_eq!(
        of(derive((isa_lanai::machine(), isa_lanai::abi::abi()))),
        511
    );
    assert_eq!(
        of(derive((isa_arm::machine(), isa_arm::abi::aapcs32()))),
        255
    );

    let changed = |change: fn(&mut Processor)| {
        let mut processor = riscv.clone();
        change(&mut processor);
        processor.common_offset()
    };
    // Each access and the addition count.
    assert_eq!(changed(|p| p.loads[0].offsets = numbers(&[(0, 99, 1)])), 99);
    assert_eq!(
        changed(|p| p.stores[2].offsets = numbers(&[(0, 96, 4)])),
        99
    );
    assert_eq!(changed(|p| p.added = numbers(&[(-5, 50, 1)])), 50);
    // No offset at all, an offset that is never 0, and one that leaves out halfwords.
    assert_eq!(changed(|p| p.loads[0].offsets = numbers(&[(0, 0, 1)])), 0);
    assert_eq!(changed(|p| p.added = numbers(&[(1, 50, 1)])), 0);
    assert_eq!(changed(|p| p.loads[1].offsets = numbers(&[(0, 96, 4)])), 1);
    // Ranges that only together have all numbers.
    let parts = |p: &mut Processor| p.added = numbers(&[(0, 9, 1), (8, 20, 4), (10, 15, 1)]);
    assert_eq!(changed(parts), 16);
}

/// Checks an ISA whose loads and stores add only constants.
fn check(
    processor: &Processor,
    offsets: [(i32, i32, u32); 3],
    absolute: bool,
    added: &[(i32, i32, u32)],
    compared: &[(i32, i32, u32)],
    registers: usize,
) {
    let addresses = offsets.map(|range| Addresses {
        offsets: numbers(&[range]),
        absolute,
        shifts: 0,
        subtracted_shifts: 0,
    });
    let expected = Processor {
        loads: addresses.clone(),
        stores: addresses,
        added: numbers(added),
        compared: numbers(compared),
        registers,
        register_bits: 32,
    };
    assert_eq!(*processor, expected);
}

const SIGNED_16: (i32, i32, u32) = (-0x8000, 0x7fff, 1);
const ALL: (i32, i32, u32) = (i32::MIN, i32::MAX, 1);

/// It has no register that is always 0, so a branch cannot use a difference.
#[test]
fn toymin() {
    check(&toy("toymin"), [SIGNED_16; 3], false, &[SIGNED_16], &[], 15);
}

/// It subtracts signed constants too, so it can add 0x8000.
#[test]
fn toyflags() {
    let added = [(-0x8000, 0x8000, 1)];
    check(&toy("toyflags"), [SIGNED_16; 3], false, &added, &added, 15);
}

/// Its offsets have 5 bits and count accesses. Its operands cannot name one of the
/// allocatable registers.
#[test]
fn toyshort() {
    let offsets = [(0, 31, 1), (0, 62, 2), (0, 124, 4)];
    let signed = [(-128, 127, 1)];
    check(&toy("toyshort"), offsets, false, &signed, &signed, 9);
}

#[test]
fn toymixed() {
    let offsets = [(-2048, 2047, 1), (-4096, 4094, 2), (-8192, 8188, 4)];
    check(&toy("toymixed"), offsets, true, &[ALL], &[ALL], 30);
}

/// XORI and ADDI give 0 for exactly one value of the register. ADDI adds the opposite, so
/// 2048 is possible too.
#[test]
fn rv32im() {
    let processor = derive((isa_riscv::machine(), isa_riscv::abi::ilp32()));
    let signed = (-2048, 2047, 1);
    let compared = [(-2048, 2048, 1)];
    check(&processor, [signed; 3], true, &[signed], &compared, 28);
}

#[test]
fn or1k() {
    let processor = derive((isa_or1k::machine(), isa_or1k::abi::abi()));
    check(
        &processor,
        [SIGNED_16; 3],
        false,
        &[SIGNED_16],
        &[SIGNED_16],
        29,
    );
}

/// It adds and subtracts 16 bits in the lower or the upper half. Only accesses to words
/// have an offset of 16 bits.
#[test]
fn lanai() {
    let processor = derive((isa_lanai::machine(), isa_lanai::abi::abi()));
    let halves = numbers(&[
        (i32::MIN, -0x1_0000, 0x1_0000),
        (-0xffff, 0x1_0000, 1),
        (0x2_0000, 0x7fff_0000, 0x1_0000),
    ]);
    let addresses = [(-512, 511, 1), (-512, 511, 1), SIGNED_16].map(|range| Addresses {
        offsets: numbers(&[range]),
        absolute: true,
        // These instructions can also add the carry flag. With other operators, they add or
        // subtract only the two registers.
        shifts: 1,
        subtracted_shifts: 1,
    });
    let expected = Processor {
        loads: addresses.clone(),
        stores: addresses,
        added: halves.clone(),
        compared: halves,
        registers: 25,
        register_bits: 32,
    };
    assert_eq!(processor, expected);
}

#[test]
fn arm7tdmi() {
    let processor = derive((isa_arm::machine(), isa_arm::abi::aapcs32()));
    let addresses = |limit: i32, shifts| Addresses {
        offsets: numbers(&[(-limit, limit, 1)]),
        absolute: false,
        shifts,
        subtracted_shifts: shifts,
    };
    let expected = [
        addresses(4095, u32::MAX),
        addresses(255, 1),
        addresses(4095, u32::MAX),
    ];
    assert_eq!(processor.loads, expected);
    assert_eq!(processor.stores, expected);
    assert_eq!((processor.registers, processor.register_bits), (14, 32));
    assert_eq!(processor.added, processor.compared);
    // 8 bits, rotated right by an even number.
    let is_rotated = |value: i32| {
        let mut rotations = (0..32).step_by(2);
        rotations.any(|by| (value as u32).rotate_left(by) <= 0xff)
    };
    let around = |bit: u32| (-600i32..600).map(move |near| near.wrapping_add(1 << bit));
    for value in (0..32).flat_map(around) {
        let expected = is_rotated(value) || is_rotated(value.wrapping_neg());
        assert_eq!(processor.added.contains(value), expected, "{value}");
    }
}

const STORES: [&str; 3] = ["sb", "sh", "sw"];

/// An address without a register needs a load with every offset, because LLVM does not ask
/// which load it will be. Here `lb` cannot name the register that is always 0.
#[test]
fn only_some_loads_have_absolute_addresses() {
    let usual = toy("toymixed");
    let processor = changed("toymixed", &["lb"], |load| {
        let other = (0..5).map(|n| format!("{}1{}", "0".repeat(n), "x".repeat(4 - n)));
        load.forms[0].when = field_in("rs1", other);
    });
    assert!(usual.loads[0].absolute);
    assert!(!processor.loads[0].absolute);
    assert_eq!(processor.loads[0].offsets, usual.loads[0].offsets);
    assert_eq!(processor.loads[1..], usual.loads[1..]);
    assert_eq!(processor.stores, usual.stores);
}

/// After a comparison that does not happen, a branch would read old flags.
#[test]
fn flags_that_are_not_always_written() {
    let names = ["addi", "subi", "cmpi", "xori"];
    let processor = changed("toyflags", &names, |compare| {
        only_if_odd(
            compare,
            "ra",
            |effect| matches!(effect, Effect::WriteRegister { value, .. } if value.width() == Some(1)),
        );
    });
    assert_eq!(processor.compared, Numbers::default());
    assert_eq!(processor.added, toy("toyflags").added);
}

#[test]
fn a_result_that_is_not_always_written() {
    let processor = changed("toymin", &["addi"], |add| only_if_odd(add, "ra", |_| true));
    assert_eq!(processor.added, Numbers::default());
}

/// The values of this width that the instructions write are known only under this condition.
fn known_if(name: &str, instructions: &[&str], width: u16, condition: &Expr) -> Processor {
    let count = Cell::new(0);
    let processor = changed(name, instructions, |instruction| {
        for effect in &mut instruction.effects {
            if let Effect::WriteRegister { value, .. } = effect
                && value.width() == Some(width)
            {
                *value = RegisterValue::KnownIf {
                    condition: condition.clone(),
                    value: value.known().unwrap().clone(),
                };
                count.set(count.get() + 1);
            }
        }
    });
    assert!(count.get() > 0);
    processor
}

/// Sometimes true, true for one value, and never true.
fn conditions() -> [Expr; 3] {
    let ra = || read_register_field("ra", 32);
    [
        extract(ra(), 0, 0),
        equal(ra(), constant(0, 32)),
        bool_const(false),
    ]
}

#[test]
fn unknown_flags_compare_nothing() {
    let usual = toy("toyflags");
    assert_ne!(usual.compared, Numbers::default());
    for condition in conditions() {
        let names = ["addi", "subi", "cmpi", "xori"];
        let changed = known_if("toyflags", &names, 1, &condition);
        assert_eq!(changed.compared, Numbers::default());
        assert_eq!(changed.added, usual.added);
    }
}

#[test]
fn unknown_results_add_nothing() {
    assert_ne!(toy("toymin").added, Numbers::default());
    for condition in conditions() {
        let changed = known_if("toymin", &["addi"], 32, &condition);
        assert_eq!(changed.added, Numbers::default());
    }
}

#[test]
fn stores_that_do_not_always_happen() {
    let usual = toy("toymin");
    let processor = changed("toymin", &STORES, |store| {
        only_if_odd(store, "ra", |_| true);
    });
    assert_eq!(processor.stores, <[Addresses; 3]>::default());
    assert_eq!(processor.loads, usual.loads);
}

/// A program that uses the base again would find another value in it.
#[test]
fn stores_that_sometimes_change_their_base() {
    let processor = changed("toymin", &STORES, |store| {
        let moved = Effect::write_register(register_field("ra"), derived_value("addr"));
        store.effects.push(moved);
        only_if_odd(store, "ra", |effect| !effect.is_memory());
        let mut fields = store.forms[0].fields.iter_mut();
        let base = fields.find(|f| f.name.as_deref() == Some("ra")).unwrap();
        *base = InstructionField::variable("ra", 4)
            .merge_mode_uses()
            .register_read()
            .register_write();
    });
    assert_eq!(processor.stores, <[Addresses; 3]>::default());
    assert_eq!(processor.loads, toy("toymin").loads);
}

/// The base must be r8 to r15, which are fewer than half of the allocatable registers.
#[test]
fn bases_that_most_registers_cannot_be() {
    let processor = changed("toymin", &STORES, |store| {
        store.forms[0].when = field_in("ra", ["1xxx"]);
    });
    assert_eq!(processor.stores, <[Addresses; 3]>::default());
    assert_eq!(processor.loads, toy("toymin").loads);
}
