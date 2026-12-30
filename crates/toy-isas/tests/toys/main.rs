//! Tests of the toy ISAs through the public interfaces only.
mod effects;
mod encodings;
mod programs;

use isa_abi::Abi;
use isa_spec::{
    machine::Machine,
    semantic_matching::{BitWord, MachineState},
};
use toy_isas::{all, asm::Toy, rejected, toymin, toytiny};

fn set_byte(state: &mut MachineState, address: u32, byte: u8) {
    let byte = BitWord::new(byte.into(), 8);
    state.memory.insert((address.into(), 8), byte);
}

#[test]
fn toys_are_valid() {
    let tiny = [
        (toytiny::machine(), toytiny::abi()),
        (toytiny::machine_with_zero(), toytiny::abi_with_zero()),
    ];
    for (machine, abi) in all().into_iter().chain(tiny) {
        let name = &machine.name;
        machine.validate().unwrap_or_else(|e| panic!("{name}: {e}"));
        abi.validate(&machine.isa)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
    }
}

/// The generator's tests check that these are refused, and why. This checks
/// that each is `toymin` with a change.
#[test]
fn rejected_isas_differ_from_toymin() {
    let (machine, abi) = (toymin::machine(), toymin::abi());
    let describe = |machine: &Machine, abi: &Abi| format!("{machine:?} {abi:?}");
    let mut seen = vec![describe(&machine, &abi)];
    for case in rejected::all() {
        let description = describe(&case.machine, &case.abi);
        assert!(!seen.contains(&description), "{}", case.name);
        seen.push(description);
    }
}
