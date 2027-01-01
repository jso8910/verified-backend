//! ISAs that must be refused, each with an error that names the problem.
mod common;

use common::{
    Checker,
    toys::{self, *},
};
use isa_abi::registers::{Preservation, ReturnAddress};
use isa_spec::{
    instruction_semantics::*,
    isa_specification::{StackDirection, field_in},
    syntax::{Operand, OperandKind},
};
use model::{IdiomOperand, TargetModel};

/// The plain ISA with more instructions, or with one replaced.
fn plain_with(changes: Vec<Toy>) -> Target {
    let mut toys = plain();
    for change in changes {
        toys.retain(|toy| toy.0.name != change.0.name);
        toys.push(change);
    }
    toys::target("plain", toys, vec![])
}

/// Sets `%rd`, unless that is this register.
fn set_except(register: u8, value: Expr) -> Effect {
    let is_it = equal(immediate_field("rd"), constant(register.into(), 4));
    Effect::write_register_if(not_expr(is_it), register_field("rd"), value)
}

/// The plain ISA with another instruction, where this register is always 0.
fn plain_with_constant(register: u8, change: Toy) -> Target {
    let sum = vec![set_except(register, add(field("ra"), field("rb")))];
    let sum = toy("add", "0000 %rd:4 %ra:4 %rb:4 0000000000000000", sum);
    let mut target = plain_with(vec![change, sum]);
    let registers = &mut target.abi.registers;
    registers.constants = vec![(gpr(register), 0)];
    registers.roles[usize::from(register)].preservation = Preservation::Reserved;
    target
}

fn without(name: &str) -> Target {
    let mut toys = plain();
    toys.retain(|toy| toy.0.name != name);
    toys::target("plain", toys, vec![])
}

fn error(target: &Target) -> String {
    match TargetModel::derive(&target.machine, &target.abi) {
        Ok(model) => panic!("accepted:\n{model}"),
        Err(error) => error,
    }
}

#[track_caller]
fn refuse(target: &Target, expected: &[&str]) {
    let error = error(target);
    for part in expected {
        assert!(error.contains(part), "no `{part}` in: {error}");
    }
}

#[track_caller]
fn accept(target: &Target) {
    let model = TargetModel::derive(&target.machine, &target.abi);
    let model = model.unwrap_or_else(|error| panic!("{error}"));
    Checker::new(&model).check_all(300);
}

/// Bit N of a list is register N, because the assembler and the disassembler write it like
/// that. The effects can say something else.
#[test]
fn lists_of_other_registers() {
    // `register_of` gives the register that is loaded for each bit.
    let load = |bits: std::ops::Range<u8>, register_of: fn(u8) -> u8| {
        let effects = bits.map(|bit| {
            let listed = extract(immediate_field("list"), bit.into(), bit.into());
            set_fixed_if(listed, register_of(bit), read_memory(field("ra"), 32))
        });
        let list = toy("load", "1000 list:15 %ra:4 000000000", effects.collect());
        plain_with(vec![list.with(Operand::new(
            "list",
            OperandKind::RegisterList,
            ["list"],
        ))])
    };
    accept(&load(0..15, |bit| bit));
    let swapped = |bit| match bit {
        8 => LINK,
        LINK => 8,
        _ => bit,
    };
    for wrong in [
        load(0..15, swapped),
        // Two bits for no register, or most of them.
        load(0..14, |bit| if bit == 8 { LINK } else { bit }),
        load(0..8, |bit| bit),
    ] {
        refuse(
            &wrong,
            &["operand `list`", "bit 8", "register 8", "no use of"],
        );
    }

    // An access that never happens does not count.
    let mut never = load(0..15, |bit| bit);
    let form = never.machine.isa.instructions.iter_mut();
    let list = form.filter(|instruction| instruction.name == "load").last();
    let effect = &mut list.unwrap().effects[8];
    let listed = extract(immediate_field("list"), 8, 8);
    let impossible = and_expr(listed.clone(), not_expr(listed));
    *effect = set_fixed_if(impossible, 8, read_memory(field("ra"), 32));
    refuse(&never, &["operand `list`", "bit 8", "register 8"]);

    // The effects do not show a register that always reads the same value.
    let store = |register_of: fn(u8) -> u8| {
        let effects = (0..15).map(|bit| {
            let listed = extract(immediate_field("list"), bit.into(), bit.into());
            let address = add(field("ra"), c32(4 * i32::from(bit)));
            Effect::write_memory_if(listed, address, fixed(register_of(bit)), 32)
        });
        let list = toy("store", "1000 list:15 %ra:4 000000000", effects.collect());
        let list = list.with(Operand::new("list", OperandKind::RegisterList, ["list"]));
        plain_with_constant(6, list)
    };
    let right = store(|bit| bit);
    assert!(TargetModel::derive(&right.machine, &right.abi).is_ok());
    let wrong = store(|bit| if bit == 6 { 8 } else { bit });
    refuse(
        &wrong,
        &["operand `list`", "bit 6", "register 6", "use another"],
    );
}

/// Calculates with registers that match the patterns only.
fn add_among(name: &str, opcode: &str, patterns: [&str; 1]) -> Toy {
    let mut toy = toy(
        name,
        &format!("1000 %rd:4 %ra:4 %rb:4 {opcode} 000000000000"),
        vec![set("rd", add(field("ra"), field("rb")))],
    );
    let names = ["rd", "ra", "rb"];
    toy.0.forms[0].when =
        isa_spec::isa_specification::and(names.map(|name| field_in(name, patterns)));
    toy
}

#[test]
fn plain_is_accepted() {
    accept(&plain_with(vec![]));
}

#[test]
fn shared_cases() {
    for case in toy_isas::rejected::all() {
        let toy_isas::rejected::Rejected {
            name,
            machine,
            abi,
            reason,
        } = case;
        let error = error(&Target { machine, abi });
        assert!(error.contains(reason), "{name}: no `{reason}` in: {error}");
    }
}

#[test]
fn names() {
    for name in ["toy-min", "Toy", "1toy", "", "toy_min", "töy"] {
        let mut target = plain_with(vec![]);
        target.machine.name = name.into();
        refuse(&target, &["name"]);
    }
    let mut target = plain_with(vec![]);
    target.machine.name = "a1b2".into();
    let model = TargetModel::derive(&target.machine, &target.abi).unwrap();
    assert_eq!(
        (&*model.names.id, &*model.names.triple),
        ("VBA1b2", "vba1b2")
    );
}

#[test]
fn register_banks() {
    let mut toys = plain();
    toys.retain(|toy| toy.0.name != "add");
    toys.push(add_among("add_data", "0000", ["0xxx"]));
    toys.push(add_among("add_address", "0001", ["1xxx"]));
    let banks = toys::target("plain", toys, vec![]);
    refuse(&banks, &["two register banks", "ADD_DATA", "ADD_ADDRESS"]);

    // Instructions that reach only some of the registers are not a bank. Nor
    // is one that names only reserved registers.
    accept(&plain_with(vec![
        add_among("add_low", "0000", ["0xxx"]),
        add_among("add_special", "0001", ["11x1"]),
    ]));
    // Nor are flags, even if an operand chooses one.
    let set_flag = Effect::write_register(register_field("flag"), equal(field("ra"), c32(0)));
    let mut flags = toy(
        "compare",
        "1001 %flag:5 %ra:4 0000000000000000000",
        vec![set_flag],
    );
    flags.0.forms[0].when = field_in("flag", ["1000x"]);
    accept(&plain_with(vec![flags]));
}

#[test]
fn stack_direction() {
    let mut target = plain_with(vec![]);
    target.machine.isa.sp.direction = StackDirection::Upwards;
    refuse(&target, &["stack grows upwards"]);
}

#[test]
fn overlapping_encodings() {
    let target = plain_with(vec![toy("other", "0001 imm:28", vec![])]);
    refuse(&target, &["overlap", "nothing", "other", "both match"]);
}

#[test]
fn accumulators() {
    let accumulate = |name: &str, opcode: &str, value: Expr| {
        let fields = format!("{opcode} %ra:4 000000000000000000000000");
        toy(name, &fields, vec![set_fixed(0, value)])
    };
    let update = || accumulate("accumulate", "1000", add(fixed(0), field("ra")));
    let mut toys = plain();
    toys.retain(|toy| toy.0.name != "add");
    toys.push(update());
    refuse(
        &toys::target("plain", toys, vec![]),
        &["accumulator", "ACCUMULATE", "r0"],
    );
    // A multiply-accumulate beside `add` does not make one.
    accept(&plain_with(vec![update()]));

    // Nor does an instruction that moves two values, or sets a flag.
    let exchange = toy(
        "exchange",
        "1001 %ra:4 000000000000000000000000",
        vec![set_fixed(0, field("ra")), set("ra", fixed(0))],
    );
    let flag = register_field("flag");
    let compare = Effect::write_register(flag, equal(field("ra"), field("rb")));
    let mut compare = toy(
        "compare",
        "1010 %flag:5 %ra:4 %rb:4 000000000000000",
        vec![compare],
    );
    compare.0.forms[0].when = field_in("flag", ["1000x"]);
    // The stack pointer is not a value to combine with.
    let sum = vec![set("rd", add(fixed(SP), field("ra")))];
    let frame = toy("frame", "1011 %rd:4 %ra:4 00000000000000000000", sum);
    for other in [exchange, compare, frame] {
        let mut toys = plain();
        toys.retain(|toy| toy.0.name != "add");
        toys.extend([update(), other]);
        refuse(&toys::target("plain", toys, vec![]), &["accumulator"]);
    }

    // Four registers are enough for `add` and an address, but not for this.
    let few = |toys| {
        let mut target = plain_with(toys);
        for role in &mut target.abi.registers.roles {
            if ![0, 1, 11, LINK].contains(&role.register.identifier) {
                role.preservation = Preservation::Reserved;
            }
        }
        target.abi.call.arguments.truncate(2);
        target
    };
    accept(&few(vec![]));
    let sum = add(add(field("ra"), field("rb")), field("rc"));
    let sum = toy(
        "sum",
        "1000 %rd:4 %ra:4 %rb:4 %rc:4 000000000000",
        vec![set("rd", sum)],
    );
    refuse(
        &few(vec![sum]),
        &["accumulator", "4 allocatable registers", "SUM needs 4"],
    );
}

#[test]
fn register_windows() {
    let slide = |pairs: &[(u8, u8)]| {
        let copies = pairs.iter().map(|&(to, from)| set_fixed(to, fixed(from)));
        toy(
            "save",
            "1000 0000000000000000000000000000",
            copies.collect(),
        )
    };
    refuse(
        &plain_with(vec![slide(&[(4, 0), (5, 1)])]),
        &["register windows", "SAVE"],
    );
    accept(&plain_with(vec![slide(&[(4, 0)])]));
    accept(&plain_with(vec![slide(&[(4, 0), (0, 4)])]));

    // In half of the cases, they are not copied, or nobody knows what they get.
    type Write = fn(Expr, Expr, Expr) -> Effect;
    let ways: [Write; 2] = [Effect::write_register_if, |is_known, register, value| {
        Effect::write_register_known_if(bool_const(true), is_known, register, value)
    }];
    for write in ways {
        let copy = |to, from| {
            let is_odd = equal(extract(field("ra"), 0, 0), constant(1, 1));
            write(is_odd, fixed_register(Register(to), 4), fixed(from))
        };
        let fields = "1000 %ra:4 000000000000000000000000";
        let save = |copies| plain_with(vec![toy("save", fields, copies)]);
        refuse(
            &save(vec![copy(4, 0), copy(5, 1)]),
            &["register windows", "SAVE"],
        );
        accept(&save(vec![copy(4, 0)]));
    }

    // The number of the register depends on a window pointer.
    let number = extract(add(fixed(5), zero_extend(immediate_field("ra"), 32)), 3, 0);
    let fields = "1000 %ra:4 000000000000000000000000";
    let window = toy(
        "window",
        fields,
        vec![Effect::write_register(number, c32(0))],
    );
    refuse(&plain_with(vec![window]), &["register windows", "WINDOW"]);
}

#[test]
fn widths() {
    let mut target = plain_with(vec![]);
    for register in &mut target.machine.isa.registers {
        register.width = if register.width == 32 { 64 } else { 1 };
    }
    refuse(&target, &["32-bit registers", "64 bits"]);
    // One 16-bit register among others is enough.
    let mut target = plain_with(vec![]);
    target.machine.isa.registers[4].width = 16;
    target.abi.registers.roles[4].register.width = 16;
    refuse(&target, &["32-bit registers", "r4", "16 bits"]);

    let mut target = plain_with(vec![toy("odd", "11111111 1111", vec![])]);
    refuse(&target, &["odd", "12 bits", "whole number of bytes"]);
    target.machine.isa.instructions.pop();
    let long = format!("1111 {}", "0".repeat(68));
    let target = plain_with(vec![toy("long", &long, vec![])]);
    refuse(&target, &["long", "72 bits", "at most 64 bits"]);
}

#[test]
fn delay_slots() {
    let mut target = plain_with(vec![]);
    target.machine.delay_slots = 3;
    refuse(&target, &["3 delay slots"]);
}

#[test]
fn operands_that_are_not_one_register() {
    // Names a register and the one after it.
    let next = add(immediate_field("ra"), constant(1, 4));
    let pair = |effects| toy("pair", "1000 %ra:4 %rb:4 00000000000000000000", effects);
    let load = || read_memory(fixed(0), 32);
    let both = vec![
        set("ra", load()),
        Effect::write_register(next, read_memory(fixed(1), 32)),
    ];
    refuse(
        &plain_with(vec![pair(both)]),
        &["PAIR", "`ra`", "several registers"],
    );

    let mixed = or_expr(immediate_field("ra"), immediate_field("rb"));
    let mixed = vec![Effect::write_register(mixed, load())];
    refuse(
        &plain_with(vec![pair(mixed)]),
        &["PAIR", "several operands"],
    );

    let number = toy(
        "number",
        "1000 imm:4 000000000000000000000000",
        vec![set("imm", load())],
    );
    refuse(
        &plain_with(vec![number]),
        &["NUMBER", "`imm`", "not a register operand"],
    );

    let mut target = plain_with(vec![]);
    target.machine.isa.registers.retain(|r| r.identifier != 12);
    target
        .abi
        .registers
        .roles
        .retain(|r| r.register.identifier != 12);
    refuse(&target, &["ADD", "12 is not a register"]);
}

/// As in RISC-V's compressed instructions.
#[test]
fn short_register_operands() {
    let number = concat([constant(1, 1), immediate_field("ra")]);
    let clear = vec![Effect::write_register(number, c32(0))];
    let fields = "1000 %ra:3 0000000000000000000000000";
    accept(&plain_with(vec![toy("clear", fields, clear)]));
}

#[test]
fn hard_wired_register() {
    let mut target = plain_with(vec![]);
    target.abi.registers.constants = vec![(gpr(5), 0)];
    target.abi.registers.roles[5].preservation = Preservation::Reserved;
    refuse(&target, &["ADD", "hard-wired"]);
}

#[test]
fn mistakes_in_the_syntax_table() {
    // Says that the distance starts at the next instruction.
    let jump = |offset, zeros| {
        toy(
            "jump",
            "0010 target:28",
            vec![set_fixed(PC, add(fixed(PC), signed("target", 2)))],
        )
        .with(label("target", offset, zeros))
    };
    refuse(
        &plain_with(vec![jump(4, 2)]),
        &["JUMP", "`target`", "-4 less than the distance"],
    );
    // With the wrong scale, it is not a label, so nothing jumps to one.
    refuse(&plain_with(vec![jump(0, 1)]), &["jumps to a label"]);
    let unsigned = jump(0, 2).with(
        Operand::new(
            "target",
            OperandKind::Immediate { signed: false },
            ["target"],
        )
        .low_zeros(2),
    );
    refuse(&plain_with(vec![unsigned]), &["jumps to a label"]);
}

#[test]
fn missing_idioms() {
    // Without the no-operation, only the addition is idle, and it is not idle
    // for any operands.
    refuse(&without("nothing"), &["does nothing"]);
    refuse(&without("call"), &["calls a label"]);
    refuse(
        &without("jump_register"),
        &["jumps to the address in a register"],
    );
    // A call without the ABI's link register.
    let call = |link: u8, distance: i32| {
        toy(
            "call",
            "0011 target:28",
            vec![
                set_fixed(link, add(fixed(PC), c32(distance))),
                set_fixed(PC, add(fixed(PC), signed("target", 2))),
            ],
        )
        .with(label("target", 0, 2))
    };
    accept(&plain_with(vec![call(LINK, 4)]));
    refuse(&plain_with(vec![call(12, 4)]), &["calls a label"]);
    refuse(&plain_with(vec![call(LINK, 8)]), &["calls a label"]);
    // Hidden effects make a form unusable.
    let mut hidden = plain_with(vec![]);
    for form in &mut hidden.machine.syntax.forms {
        form.side_effects = (form.name == "NOTHING").then(|| "does something else".into());
    }
    refuse(&hidden, &["does nothing"]);
    // So does a case that the manual leaves undefined, for every role.
    for (name, message) in [
        ("nothing", "does nothing"),
        ("jump", "jumps to a label"),
        ("call", "calls a label"),
        ("jump_register", "jumps to the address in a register"),
    ] {
        let mut target = plain_with(vec![]);
        for instruction in &mut target.machine.isa.instructions {
            if instruction.name == name {
                let undefined = equal(fixed(LINK), c32(1));
                *instruction = instruction.clone().undefined_if(undefined, "the link is 1");
            }
        }
        refuse(&target, &[message]);
    }
}

/// With `rd` = 5, the specification says that this jump does nothing else. But a
/// processor may still load.
#[test]
fn a_jump_that_loads() {
    let set_rd = |value| set_except(5, value);
    let jump = |value| {
        let go = set_fixed(PC, add(fixed(PC), signed("target", 2)));
        let jump = toy("jump", "0010 %rd:4 target:24", vec![set_rd(value), go]);
        plain_with_constant(5, jump.with(label("target", 0, 2)))
    };
    let harmless = jump(fixed(LINK));
    assert!(TargetModel::derive(&harmless.machine, &harmless.abi).is_ok());
    refuse(&jump(read_memory(fixed(LINK), 32)), &["jumps to a label"]);
}

#[test]
fn calls_through_the_stack() {
    // The return address is stored `slot` bytes above a stack pointer that
    // moved by `moved`.
    let with_call = |name: &str, moved: i32, slot: i32| {
        let mut target = stack16();
        let instructions = target.machine.isa.instructions.iter_mut();
        for instruction in instructions.filter(|i| i.name == name) {
            for effect in &mut instruction.effects {
                match effect {
                    Effect::WriteMemory { address, .. } => {
                        *address = add(fixed(SP), c32(moved + slot));
                    }
                    Effect::WriteRegister {
                        register, value, ..
                    } if *register == fixed_register(Register(SP), 4) => {
                        *value = add(fixed(SP), c32(moved)).into();
                    }
                    Effect::WriteRegister { .. } => {}
                }
            }
        }
        target
    };
    accept(&with_call("call", -4, 0));
    // Overwrites the caller's frame.
    refuse(&with_call("call", 0, 0), &["calls a label"]);
    refuse(&with_call("call", 4, 0), &["calls a label"]);
    // Not where the ABI says.
    refuse(&with_call("call", -4, 4), &["calls a label"]);
    // The value is wrong, or is not always stored.
    let with_store = |change: fn(&mut Expr, &mut Expr)| {
        let mut target = stack16();
        let mut instructions = target.machine.isa.instructions.iter_mut();
        let call = instructions.find(|i| i.name == "call").unwrap();
        for effect in &mut call.effects {
            if let Effect::WriteMemory { guard, value, .. } = effect {
                change(guard, value);
            }
        }
        target
    };
    accept(&with_store(|_, _| {}));
    let wrong = with_store(|_, value| *value = fixed(PC));
    refuse(&wrong, &["calls a label"]);
    let conditional = with_store(|guard, _| *guard = read_flag(Z));
    refuse(&conditional, &["calls a label"]);
    // Pushes more than the ABI says.
    refuse(&with_call("call", -8, 0), &["calls a label"]);

    // The call stores below the stack pointer without moving it, and the return
    // is a load with operands for the base and the offset.
    let with_load = |load: Toy, expected: &[i64]| {
        let mut target = with_call("call", 0, -4);
        target.abi.registers.return_address = ReturnAddress::Stack { offset: -4 };
        target.replace(&["ret", "call_register"], [load]);
        let model = TargetModel::derive(&target.machine, &target.abi);
        let model = model.unwrap_or_else(|error| panic!("{error}"));
        Checker::new(&model).check_all(300);
        let expected = expected.iter().map(|value| IdiomOperand::Value(*value));
        assert_eq!(model.idioms.ret.operands, Vec::from_iter(expected));
    };
    let near = || read_memory(add(field("ra"), signed("offset", 0)), 32);
    let (pc, sp) = (i64::from(PC), i64::from(SP));
    let effects = vec![set_fixed(PC, near())];
    with_load(toy("return", "%ra:4 offset:8 1111", effects), &[sp, -4]);
    // Any register can be loaded, so also the PC.
    let effects = vec![set("rd", near())];
    let fields = "%rd:4 %ra:4 offset:4 1111";
    with_load(toy("return", fields, effects), &[pc, sp, -4]);
    let top = || read_memory(sub(fixed(SP), c32(4)), 32);
    let effects = (0..16).map(|r| {
        let listed = extract(immediate_field("list"), r.into(), r.into());
        set_fixed_if(listed, r, top())
    });
    let list = toy("return", "list:16 000000000000 1111", effects.collect());
    let mut list = list.with(Operand::new("list", OperandKind::RegisterList, ["list"]));
    // All but the stack pointer.
    list.0.forms[0].when = field_in("list", ["xx0xxxxxxxxxxxxx"]);
    with_load(list, &[1 << pc]);

    // A call through a register must push as much as the other call.
    let target = with_call("call_register", -8, 0);
    let model = TargetModel::derive(&target.machine, &target.abi).unwrap();
    assert_eq!(model.idioms.call_register, None);
}

/// Nobody knows where execution would go on.
#[test]
fn a_jump_to_an_unknown_address() {
    let leave = |fields: &str, register: Expr| {
        let value = field("ra");
        let effect =
            Effect::write_register_known_if(bool_const(true), read_flag(C), register, value);
        plain_with(vec![toy("leave", fields, vec![effect])])
    };
    let fixed = |register| {
        let fields = "1000 0000 %ra:4 00000000000000000000";
        leave(fields, fixed_register(Register(register), 4))
    };
    accept(&fixed(5));
    // `isa-spec` notices both, because the first samples of a form have the PC too.
    let reason = "no value for the PC, which the instruction leaves unknown";
    refuse(&fixed(PC), &["LEAVE", reason]);
    let fields = "1000 %rd:4 %ra:4 00000000000000000000";
    refuse(&leave(fields, register_field("rd")), &["LEAVE", reason]);

    // Here the address is unknown for only one number in a field, which no sample has.
    let target = rare_unknown("0000", fixed_register(Register(PC), 4));
    refuse(&target, &["LEAVE", "it can jump to an unknown address"]);
}
