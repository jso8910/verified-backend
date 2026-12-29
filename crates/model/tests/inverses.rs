//! Branch pairs that are inverses, and pairs that only look like it.
mod common;

use common::{
    Checker, form,
    toys::{self, *},
};
use isa_spec::{
    instruction_semantics::*,
    isa_specification::{field_in, fields_differ},
};
use model::{Destination, TargetModel};

fn target_address() -> Expr {
    add(fixed(PC), signed("target", 2))
}

fn branch(name: &str, opcode: &str, fields: &str, effects: Vec<Effect>) -> Toy {
    let toy = toy(name, &format!("10{opcode} {fields} target:16"), effects);
    toy.with(label("target", 0, 2))
}

fn when(taken: Expr) -> Vec<Effect> {
    vec![set_fixed_if(taken, PC, target_address())]
}

/// Whether both forms are the inverse of the other. They must agree.
fn are_inverse(ours: Toy, theirs: Toy) -> bool {
    let mut toys = plain();
    toys.extend([ours, theirs]);
    let target = toys::target("pair", toys, vec![]);
    let model = TargetModel::derive(&target.machine, &target.abi).unwrap();
    let found = ["ONE", "OTHER"].map(|name| {
        let transfer = form(&model, name).transfer.as_ref().unwrap();
        assert!(transfer.conditional);
        transfer.inverse.is_some()
    });
    assert_eq!(found[0], found[1]);
    found[0]
}

const FIELDS: &str = "%ra:4 %rb:4 0000";

fn equal_registers() -> Expr {
    equal(field("ra"), field("rb"))
}

fn is_inverse_of_equal(effects: Vec<Effect>) -> bool {
    are_inverse(
        branch("one", "00", FIELDS, when(equal_registers())),
        branch("other", "01", FIELDS, effects),
    )
}

#[test]
fn conditions() {
    let (a, b) = (|| field("ra"), || field("rb"));
    let different = || not_expr(equal_registers());
    assert!(is_inverse_of_equal(when(different())));
    // Written in another way.
    let either = or_expr(unsigned_less_than(a(), b()), unsigned_less_than(b(), a()));
    assert!(is_inverse_of_equal(when(either)));
    assert!(!is_inverse_of_equal(when(unsigned_less_than(a(), b()))));
    assert!(!is_inverse_of_equal(when(equal_registers())));

    // Wrong for one value in 2^32, which no sampling finds.
    let rare = || equal(a(), c32(0x1234_5678));
    let missed = and_expr(different(), not_expr(rare()));
    assert!(!is_inverse_of_equal(when(missed)));
    // Asking twice does not change the answer.
    let mut toys = plain();
    toys.push(branch("one", "00", FIELDS, when(equal_registers())));
    for (name, opcode) in [("other", "01"), ("another", "10")] {
        let missed = and_expr(different(), not_expr(rare()));
        toys.push(branch(name, opcode, FIELDS, when(missed)));
    }
    let target = toys::target("three", toys, vec![]);
    let model = TargetModel::derive(&target.machine, &target.abi).unwrap();
    assert_eq!(form(&model, "ONE").transfer.as_ref().unwrap().inverse, None);
    // Wrong for one operand value.
    let r9 = equal(immediate_field("ra"), constant(9, 4));
    let except = and_expr(different(), not_expr(r9));
    assert!(!is_inverse_of_equal(when(except)));

    // Overflow counts for a signed comparison by subtraction.
    let less = when(signed_less_than(a(), b()));
    let by_sign = |bit: Expr| when(equal(bit, constant(0, 1)));
    let sign = extract(sub(a(), b()), 31, 31);
    assert!(!are_inverse(
        branch("one", "00", FIELDS, less),
        branch("other", "01", FIELDS, by_sign(sign)),
    ));
}

/// Some specifications write the PC in either case.
#[test]
fn the_next_address_is_not_a_jump() {
    let always = |value| vec![set_fixed(PC, value)];
    let next = |bytes| add(fixed(PC), c32(bytes));
    let otherwise = |bytes| select(equal_registers(), next(bytes), target_address());
    assert!(is_inverse_of_equal(always(otherwise(4))));
    let distance = select(equal_registers(), c32(4), signed("target", 2));
    assert!(is_inverse_of_equal(always(add(fixed(PC), distance))));
    let checked = |other: Expr| {
        let mut toys = plain();
        toys.push(branch("one", "00", FIELDS, when(equal_registers())));
        toys.push(branch("other", "01", FIELDS, always(other)));
        let target = toys::target("pair", toys, vec![]);
        let model = TargetModel::derive(&target.machine, &target.abi).unwrap();
        Checker::new(&model).check_all(500);
        form(&model, "OTHER").transfer.clone().unwrap()
    };
    assert!(checked(otherwise(4)).conditional);
    // This one skips an instruction.
    let skip = checked(otherwise(8));
    assert_eq!(
        (skip.target, skip.conditional, skip.inverse),
        (Destination::Other, false, None)
    );
}

#[test]
fn everything_else_must_match() {
    let different = || not_expr(equal_registers());
    let far = add(target_address(), c32(4));
    let elsewhere = vec![set_fixed_if(different(), PC, far)];
    // The operand would be 4 less than the distance.
    let mut toys = plain();
    toys.push(branch("other", "01", FIELDS, elsewhere));
    let wrong = toys::target("pair", toys, vec![]);
    let error = TargetModel::derive(&wrong.machine, &wrong.abi).err();
    assert!(error.unwrap().contains("4 less than the distance"));

    // One of them also changes a flag, or a different register.
    let mut also = when(different());
    also.push(set_flag(Z, bool_const(true)));
    assert!(!is_inverse_of_equal(also.clone()));
    let mut both = when(equal_registers());
    both.push(set_flag(Z, bool_const(true)));
    assert!(are_inverse(
        branch("one", "00", FIELDS, both.clone()),
        branch("other", "01", FIELDS, also.clone()),
    ));
    *also.last_mut().unwrap() = set_flag(C, bool_const(true));
    assert!(!are_inverse(
        branch("one", "00", FIELDS, both),
        branch("other", "01", FIELDS, also),
    ));

    let one = || branch("one", "00", FIELDS, when(equal_registers()));
    let other = || branch("other", "01", FIELDS, when(different()));
    // The operands are in another order.
    let mut swapped = other().1.operands;
    swapped.swap(0, 1);
    assert!(are_inverse(one(), other().operands(swapped)));
    let less = |name, opcode, a, b| {
        branch(
            name,
            opcode,
            FIELDS,
            when(signed_less_than(field(a), field(b))),
        )
    };
    assert!(!are_inverse(
        less("one", "00", "ra", "rb"),
        less("other", "01", "rb", "ra")
    ));
    // A label with a shorter range.
    let near = toy(
        "other",
        "1001 %ra:4 %rb:4 000000000000 target:8",
        when(different()),
    );
    assert!(!are_inverse(one(), near.with(label("target", 0, 2))));
    // Fewer registers.
    let mut fewer = other();
    fewer.0.forms[0].when = field_in("ra", ["0xxx"]);
    assert!(!are_inverse(one(), fewer));
    // Fewer immediates.
    let test = |name: &str, opcode: &str, taken: fn(Expr, Expr) -> Expr| {
        let bits = zero_extend(immediate_field("bits"), 32);
        let fields = "%ra:4 bits:4 0000";
        branch(name, opcode, fields, when(taken(field("ra"), bits)))
    };
    let different = |a, b| not_expr(equal(a, b));
    let mut other_test = test("other", "01", different);
    assert!(are_inverse(
        test("one", "00", equal),
        test("other", "01", different)
    ));
    other_test.0.forms[0].when = field_in("bits", ["0xxx"]);
    assert!(!are_inverse(test("one", "00", equal), other_test));
    // An effect that the ISA does not describe.
    let mut hidden = other();
    hidden.1.side_effects = Some("does something else".into());
    assert!(!are_inverse(one(), hidden));
    // A case that the manual leaves undefined, even if both have it.
    let undefined = |mut toy: Toy| {
        toy.0 = toy.0.undefined_if(equal_registers(), "ra and rb are equal");
        toy
    };
    assert!(!are_inverse(one(), undefined(other())));
    assert!(!are_inverse(undefined(one()), other()));
    assert!(!are_inverse(undefined(one()), undefined(other())));
}

#[test]
fn delay_slots_must_match() {
    let one = branch("one", "00", FIELDS, when(equal_registers()));
    let other = branch("other", "01", FIELDS, when(not_expr(equal_registers())));
    // Writes the address after its two slots if it does not jump.
    let next = add(fixed(PC), c32(12));
    let next = select(equal_registers(), next, target_address());
    let either_way = branch("either_way", "10", FIELDS, vec![set_fixed(PC, next)]);
    let mut toys = plain();
    // The call stores the address after its two slots.
    toys.retain(|toy| toy.0.name != "call");
    let effects = vec![
        set_fixed(LINK, add(fixed(PC), c32(12))),
        set_fixed(PC, add(fixed(PC), signed("target", 2))),
    ];
    toys.push(toy("call", "0011 target:28", effects).with(label("target", 0, 2)));
    toys.extend([either_way, one, other]);
    let mut target = toys::target("pair", toys, vec![]);
    target.machine.delay_slots = 2;
    let conditional = |target: &Target| {
        let model = TargetModel::derive(&target.machine, &target.abi).unwrap();
        let transfer = form(&model, "EITHER_WAY").transfer.clone().unwrap();
        transfer.conditional
    };
    assert!(conditional(&target));
    // If sizes differ, that address may be inside the last slot.
    let mut mixed = toys::target("mixed", vec![toy("long", &"1".repeat(64), vec![])], vec![]);
    let (isa, syntax) = (&mut target.machine.isa, &mut target.machine.syntax);
    isa.instructions.append(&mut mixed.machine.isa.instructions);
    syntax.forms.append(&mut mixed.machine.syntax.forms);
    assert!(!conditional(&target));
    for (slots, expected) in [(2, true), (1, false)] {
        target.machine.delay_slot_exceptions = vec![("other".into(), slots)];
        if slots == 2 {
            target.machine.delay_slot_exceptions.clear();
        }
        let model = TargetModel::derive(&target.machine, &target.abi).unwrap();
        let transfer = form(&model, "ONE").transfer.as_ref().unwrap();
        assert_eq!(transfer.inverse.is_some(), expected);
    }
}

/// What branches do for equal registers has no part if there is no such
/// instruction.
#[test]
fn registers_that_must_differ() {
    let number = immediate_field;
    let are_inverse = |restricted: [bool; 2]| {
        let less = || unsigned_less_than(field("ra"), field("rb"));
        let same_register = equal(number("ra"), number("rb"));
        let neither = and_expr(not_expr(less()), not_expr(same_register));
        let mut toys = [
            branch("one", "00", FIELDS, when(less())),
            branch("other", "01", FIELDS, when(neither)),
        ];
        for (toy, restricted) in toys.iter_mut().zip(restricted) {
            if restricted {
                toy.0.forms[0].when = fields_differ(["ra", "rb"]);
            }
        }
        let [ours, theirs] = toys;
        are_inverse(ours, theirs)
    };
    assert!(are_inverse([true, true]));
    assert!(!are_inverse([false, false]));
    // The inverse of a valid instruction must be valid too.
    assert!(!are_inverse([true, false]));
}
