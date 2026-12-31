//! Compares the fast version of the simulator with isa-spec, one instruction at a time.
use std::collections::HashMap;

use isa_abi::Abi;
use isa_spec::{
    bit::Bit,
    evaluator::Runner,
    instruction_semantics::{Effect, read_register_field, register_field},
    machine::Machine,
};
use rand::{prelude::*, rngs::StdRng};

use crate::{
    Program,
    fast::Fast,
    load::Region,
    state::{State, first_values},
};

const CODE: u32 = 0x1_0000;
const DATA: u32 = 0x4_0000;
const DATA_BYTES: usize = 256;

/// For each form, how many instructions there are, and how often each one runs.
const INSTRUCTIONS: usize = 6;
const ROUNDS: usize = 8;

fn machines() -> Vec<(Machine, Abi)> {
    let mut machines = toy_isas::all();
    machines.extend([
        (isa_riscv::machine(), isa_riscv::abi::ilp32()),
        (isa_arm::machine(), isa_arm::abi::aapcs32()),
        (isa_or1k::machine(), isa_or1k::abi::abi()),
        (isa_lanai::machine(), isa_lanai::abi::abi()),
    ]);
    machines
}

/// Random instructions of all forms, one after the other, and their addresses.
fn random_code(machine: &Machine, rng: &mut StdRng) -> (Vec<u8>, Vec<u32>) {
    let decoder = machine.decoder().unwrap();
    let (mut code, mut addresses) = (vec![], vec![]);
    for form in machine.isa.instructions.iter().flat_map(|i| &i.forms) {
        let mut candidate = || {
            // Many forms want zeros or ones in some field.
            let bits = form.fields.iter().flat_map(|field| {
                let numbers = [0, u128::MAX, rng.random(), rng.random()];
                let number: u128 = *numbers.choose(rng).unwrap();
                let bits = field.pattern.bits.iter().enumerate();
                bits.map(move |(index, bit)| match number >> index & 1 {
                    _ if bit.is_concrete() => *bit,
                    0 => Bit::Low,
                    _ => Bit::High,
                })
            });
            let bits: Vec<_> = bits.collect();
            let order = machine.instruction_endianness;
            let bytes = order.bytes_from_bits(&bits).unwrap();
            let decoded = decoder.decode(&bytes);
            let is_form = decoded.is_ok_and(|d| d.form.name == form.name);
            is_form.then_some(bytes)
        };
        let found = (0..5000).filter_map(|_| candidate()).take(INSTRUCTIONS);
        let found: Vec<_> = found.collect();
        assert!(!found.is_empty(), "{}: no {}", machine.name, form.name);
        for bytes in found {
            addresses.push(CODE + code.len() as u32);
            code.extend(bytes);
        }
    }
    // Otherwise the last instruction is always left to isa-spec.
    code.extend(vec![0; decoder.max_bytes()]);
    (code, addresses)
}

fn program<'a>(machine: &'a Machine, abi: Abi, code: Vec<u8>, rng: &mut StdRng) -> Program<'a> {
    let mut data = vec![0; DATA_BYTES];
    rng.fill(&mut data[..]);
    let registers = first_values(&machine.isa, &mut data);
    let region = |start: u32, writable, data| Region {
        start: start.into(),
        writable,
        data,
    };
    Program {
        machine,
        abi,
        runner: Runner::new(machine).unwrap(),
        decoder: machine.decoder().unwrap(),
        syntax: None,
        entry: CODE,
        registers,
        regions: vec![region(CODE, false, code), region(DATA, true, data)],
        symbols: HashMap::new(),
        places: vec![],
        devices: vec![],
        stack_top: DATA + DATA_BYTES as u32,
    }
}

/// Often an address in the data or a special number.
fn random_value(round: usize, rng: &mut StdRng) -> u32 {
    let special = [
        0,
        1,
        2,
        31,
        32,
        33,
        0x7fff_ffff,
        0x8000_0000,
        u32::MAX,
        CODE,
    ];
    match rng.random_range(0..4) {
        0 => rng.random(),
        1 => *special.choose(rng).unwrap(),
        _ if round.is_multiple_of(2) => DATA + 4 * rng.random_range(0..64),
        _ => DATA + rng.random_range(0..256),
    }
}

/// The fast version must give the same as isa-spec, or leave the instruction to it. It
/// may only leave what isa-spec refuses too.
fn compare_instructions(machine: &Machine, abi: Abi) {
    let mut rng = StdRng::seed_from_u64(2);
    let (code, addresses) = random_code(machine, &mut rng);
    let program = program(machine, abi, code, &mut rng);
    let mut runner = program.runner.clone();
    let mut fast = Fast::new(&program);
    let states = || {
        [(); 2].map(|()| {
            let mut state = State::new(&program);
            state.accesses = Some(Default::default());
            state
        })
    };
    let [mut slow_state, mut fast_state] = states();
    fast.prepare(&mut fast_state);
    let (mut worked, mut refused) = (0, 0);
    for round in 0..ROUNDS {
        for &address in &addresses {
            let mut text = format!("{} at {address:#x}:", machine.name);
            for &register in &machine.isa.registers {
                let value = random_value(round, &mut rng);
                text += &format!(" {}={value:#x}", register.identifier);
                slow_state.set(register, value);
                fast_state.set(register, value);
            }
            slow_state.set(machine.isa.pc, address);
            fast_state.set(machine.isa.pc, address);
            let (name, expected) = match runner.step(&mut slow_state) {
                Ok(step) => {
                    let cycles = step.undefined.is_none().then_some(step.cycles);
                    (step.instruction.name.clone(), cycles)
                }
                Err(error) => (format!("{error:?}"), None),
            };
            let found = fast.step(&mut fast_state);
            assert_eq!(expected, found, "cycles of {name}, {text}");
            if found.is_some() {
                worked += 1;
                let slots = [runner.in_delay_slot(), fast.in_delay_slot()];
                assert_eq!(slots[0], slots[1], "{name}, {text}");
                let difference = slow_state.difference(&fast_state, true);
                assert_eq!(difference, None, "{name}, {text}");
            } else {
                refused += 1;
                // isa-spec may have changed its state.
                [slow_state, fast_state] = states();
                fast.prepare(&mut fast_state);
            }
            // The next instruction is not in a delay slot of this one.
            if runner.in_delay_slot() {
                runner = program.runner.clone();
                fast.forget_transfer();
            }
        }
    }
    assert!(worked > refused, "{}: {worked}, {refused}", machine.name);
}

#[test]
fn single_instructions_do_the_same() {
    for (machine, abi) in machines() {
        compare_instructions(&machine, abi);
    }
}

/// None of our ISAs has an instruction that writes a register and then uses its old
/// value directly, so this makes one.
#[test]
fn registers_are_written_together() {
    let (mut machine, abi) = machines().remove(0);
    let mut instructions = machine.isa.instructions.iter_mut();
    let add = instructions.find(|i| i.name == "add").unwrap();
    let write =
        |to, from| Effect::write_register(register_field(to), read_register_field(from, 32));
    add.effects = vec![write("ra", "rb"), write("rb", "ra")];
    compare_instructions(&machine, abi);
}

/// A program could change it, so it is read again at every step.
#[test]
fn code_in_writable_memory_is_left_to_isa_spec() {
    let (machine, abi) = machines().remove(0);
    let mut rng = StdRng::seed_from_u64(4);
    let (code, _) = random_code(&machine, &mut rng);
    let mut program = program(&machine, abi, code, &mut rng);
    for is_writable in [false, true] {
        program.regions[0].writable = is_writable;
        let mut fast = Fast::new(&program);
        let mut state = State::new(&program);
        fast.prepare(&mut state);
        state.set(machine.isa.pc, CODE);
        assert_eq!(fast.step(&mut state).is_none(), is_writable);
    }
}

#[test]
fn a_difference_is_found() {
    let (machine, abi) = machines().remove(0);
    let program = program(&machine, abi, vec![0; 8], &mut StdRng::seed_from_u64(3));
    let difference = |change: &dyn Fn(&mut State), all_memory| {
        let states = [(); 2].map(|()| {
            let mut state = State::new(&program);
            state.accesses = Some(Default::default());
            assert!(state.can_store(DATA.into(), 4));
            state
        });
        let [state, mut other] = states;
        change(&mut other);
        state.difference(&other, all_memory).is_some()
    };
    let store = |address: u32| move |state: &mut State| state.store(address.into(), &[1, 2, 3, 4]);
    assert!(!difference(&|_| (), true));
    assert!(difference(&|state| state.values[3] ^= 1, false));
    assert!(difference(&|state| state.cycles += 1, false));
    assert!(difference(&|state| state.output.push(1), false));
    assert!(difference(&|state| state.executed = Some([1].into()), true));
    assert!(difference(
        &|state| assert!(state.can_store(DATA.into(), 1)),
        false
    ));
    assert!(difference(&store(DATA), false));
    assert!(!difference(&store(DATA + 4), false));
    assert!(difference(&store(DATA + 4), true));
}
