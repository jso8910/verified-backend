//! Compares the fast version of the simulator with isa-spec, one instruction at a time.
use std::collections::{BTreeSet, HashMap};

use isa_abi::Abi;
use isa_spec::{
    bit::Bit,
    evaluator::{PreparedInstruction, Runner, Transfer},
    instruction_semantics::{Effect, read_register_field, register_field},
    machine::Machine,
    semantic_matching::BitWord,
};
use rand::{prelude::*, rngs::StdRng};

use crate::{
    Device, Options, Program, Reason,
    fast::Fast,
    load::Region,
    state::{State, first_values},
};

const CODE: u32 = 0x1_0000;
const DATA: u32 = 0x4_0000;
const DATA_BYTES: usize = 256;

/// For each form, how many instructions there are, and how often each one runs at least.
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

/// Which versions ran an instruction that isa-spec accepts.
enum Ran {
    Both,
    OnlySlow,
}

/// Both versions of the simulator, for single instructions.
struct Versions<'a> {
    program: &'a Program<'a>,
    runner: Runner<'a>,
    fast: Fast<'a>,
    slow_state: State<'a>,
    fast_state: State<'a>,
}

impl<'a> Versions<'a> {
    fn new(program: &'a Program<'a>) -> Self {
        let mut state = State::new(program);
        state.accesses = Some(Default::default());
        Self {
            program,
            runner: program.runner.clone(),
            fast: Fast::new(program),
            slow_state: state.clone(),
            fast_state: state,
        }
    }

    /// Runs the instruction at `address` with these numbers in the registers. The fast
    /// version must give the same as isa-spec, or leave the instruction to it with an
    /// unchanged state. It must leave what isa-spec refuses, and then this returns why.
    /// It must also leave an instruction that gives a register an unknown value. This is
    /// [`Ran::OnlySlow`]. It may leave nothing else.
    fn step(&mut self, address: u32, values: &[u32]) -> Result<Ran, Reason> {
        let machine = self.program.machine;
        let mut text = format!("{} at {address:#x}:", machine.name);
        self.fast.prepare(&mut self.fast_state);
        for state in [&mut self.slow_state, &mut self.fast_state] {
            for (register, value) in machine.isa.registers.iter().zip(values) {
                state.set(*register, *value);
            }
            state.set(machine.isa.pc, address);
        }
        for (register, value) in machine.isa.registers.iter().zip(values) {
            text += &format!(" {}={value:#x}", register.identifier);
        }
        let before = self.fast_state.clone();

        let unknown_values = self.slow_state.unknown_values.get();
        // The next instruction is not in a delay slot of this one.
        self.runner.set_transfer(Transfer::default());
        let mut target = None;
        let expected = match self.runner.step(&mut self.slow_state) {
            Ok(step) => {
                text = format!("{}, {text}", step.instruction.name);
                target = step.target;
                match step.undefined {
                    None => Ok(step.cycles),
                    Some(case) => Err(Reason::Undefined(case)),
                }
            }
            Err(error) => Err(self.program.reason(error)),
        };
        let found = self.fast.step(&mut self.fast_state);
        let has_unknown = self.slow_state.unknown_values.get() > unknown_values;
        let wanted = expected.as_ref().ok().filter(|_| !has_unknown);
        assert_eq!(wanted, found.as_ref(), "cycles of {text}");
        let waiting = self.fast.take_transfer();
        if wanted.is_none() {
            // Loads may be recorded already.
            self.fast_state.accesses = before.accesses.clone();
            let difference = before.difference(&self.fast_state, true);
            assert_eq!(difference, None, "before isa-spec takes over: {text}");
            assert_eq!(waiting, None, "{text}");
            // isa-spec may have changed its state.
            self.slow_state = before.clone();
            self.fast_state = before;
            for state in [&mut self.slow_state, &mut self.fast_state] {
                state.accesses = Some(Default::default());
            }
            return expected.map(|_| Ran::OnlySlow);
        }
        let slots = self.runner.transfer().slots;
        let expected = (slots > 0).then_some(Transfer { slots, target });
        assert_eq!(waiting, expected, "{text}");
        let difference = self.slow_state.difference(&self.fast_state, true);
        assert_eq!(difference, None, "{text}");
        Ok(Ran::Both)
    }
}

/// Compares random instructions of all forms in random states.
fn compare_instructions(machine: &Machine, abi: Abi) {
    let mut rng = StdRng::seed_from_u64(2);
    let (code, addresses) = random_code(machine, &mut rng);
    let forms = addresses.iter().map(|address| {
        let bytes = &code[(address - CODE) as usize..];
        let decoded = machine.decoder().unwrap().decode(bytes).unwrap();
        (*address, format!("{} {}", decoded.name, decoded.form.name))
    });
    let forms: Vec<_> = forms.collect();
    let end = CODE + code.len() as u32;
    let mut program = program(machine, abi, code, &mut rng);
    let values = |round: usize, rng: &mut StdRng| -> Vec<_> {
        let registers = machine.isa.registers.iter();
        registers.map(|_| random_value(round, rng)).collect()
    };
    let mut missing: BTreeSet<_> = forms.iter().map(|(_, form)| form.clone()).collect();
    let mut left = 0;
    let mut versions = Versions::new(&program);
    for round in 0..ROUNDS {
        for (address, form) in &forms {
            match versions.step(*address, &values(round, &mut rng)) {
                Ok(Ran::Both) => drop(missing.remove(form)),
                Ok(Ran::OnlySlow) => left += 1,
                Err(_) => {}
            }
        }
    }
    // Some loads and stores never found the data. Now it is where they look for it.
    for (round, (address, form)) in (0..50).flat_map(|round| forms.iter().map(move |f| (round, f)))
    {
        if !missing.contains(form) {
            continue;
        }
        let values = values(round, &mut rng);
        let result = Versions::new(&program).step(*address, &values);
        if let Err(Reason::Memory { address: data, .. }) = &result
            && let Some(start) = (data & !3).checked_sub(DATA_BYTES as u32 / 2)
            && (start >= end || start + (DATA_BYTES as u32) < CODE)
            && start < u32::MAX - DATA_BYTES as u32
        {
            program.regions[1].start = start.into();
            if matches!(
                Versions::new(&program).step(*address, &values),
                Ok(Ran::Both)
            ) {
                missing.remove(form);
            }
            program.regions[1].start = DATA.into();
        } else if matches!(result, Ok(Ran::Both)) {
            missing.remove(form);
        }
    }
    let name = &machine.name;
    assert!(
        missing.is_empty(),
        "{name}: these never worked: {missing:?}"
    );
    // The only ISA whose manual leaves values open.
    assert_eq!(left > 0, name == "lanai", "{name}: {left}");
}

#[test]
fn single_instructions_do_the_same() {
    for (machine, abi) in machines() {
        compare_instructions(&machine, abi);
    }
}

/// Runs pairs or triples of a random jump and random instructions in its delay slots, in
/// random states. Stops after 1 to 4 instructions, so also in the delay slots.
#[test]
fn delay_slots_do_the_same() {
    let has_slots = |(machine, _): &(Machine, Abi)| {
        machine.delay_slots > 0 || !machine.delay_slot_exceptions.is_empty()
    };
    let machines: Vec<_> = machines().into_iter().filter(has_slots).collect();
    assert_eq!(machines.len(), 3);
    for (machine, abi) in machines {
        let mut rng = StdRng::seed_from_u64(5);
        let (code, addresses) = random_code(&machine, &mut rng);
        let decoder = machine.decoder().unwrap();
        let size = decoder.max_bytes();
        let instructions = addresses.iter().map(|address| {
            let start = (address - CODE) as usize;
            &code[start..start + size]
        });
        let instructions: Vec<_> = instructions.collect();
        let jumps = instructions.iter().filter(|bytes| {
            let decoded = decoder.decode(bytes).unwrap();
            let prepared = PreparedInstruction::for_machine(&decoded, &machine).unwrap();
            prepared.delay_slots() > 0
        });
        let jumps: Vec<_> = jumps.collect();

        // Each jump has two instructions behind it.
        let mut program_code = vec![];
        for _ in 0..ROUNDS {
            for slot in &instructions {
                let jump = jumps.choose(&mut rng).unwrap();
                let second = instructions.choose(&mut rng).unwrap();
                program_code.extend([**jump, slot, second].concat());
            }
        }
        let starts = (CODE..).step_by(3 * size).take(ROUNDS * instructions.len());
        program_code.extend(vec![0; size]);
        let mut program = program(&machine, abi, program_code, &mut rng);
        // Otherwise each failure would make it again.
        let syntax = machine.syntax.resolve(&machine.isa).unwrap();
        program.syntax = Some(&syntax);
        const OUTPUT: u32 = DATA + 0x1000;
        const EXIT: u32 = OUTPUT + 4;
        program.devices = vec![(OUTPUT, Device::Output), (EXIT, Device::Exit)];

        let mut seen = HashMap::new();
        for (round, start) in starts.enumerate() {
            program.entry = start;
            for register in &machine.isa.registers {
                let value = match rng.random_range(0..4) {
                    0 => *[OUTPUT, EXIT].choose(&mut rng).unwrap(),
                    _ => random_value(round, &mut rng),
                };
                let value = BitWord::new(value.into(), register.width.into());
                program.registers[usize::from(register.identifier)] = Some(value);
            }
            let options = Options::steps(rng.random_range(1..=4));
            let (end, steps) = match program.run_both(options) {
                Ok(exit) => ("exit", exit.steps),
                Err(failure) => {
                    let end = match &failure.reason {
                        Reason::Versions(text) => panic!("{}: {text}, {failure}", machine.name),
                        Reason::Undefined(_) => "undefined",
                        Reason::StepLimit => "limit",
                        _ => "error",
                    };
                    (end, failure.steps)
                }
            };
            *seen.entry((end, steps)).or_insert(0) += 1;
        }
        // After the jump, 1 instruction has run. The manual of toyflags defines everything.
        let ends: &[_] = match &*machine.name {
            "toyflags" => &["error", "limit"],
            _ => &["error", "limit", "undefined"],
        };
        for end in ends {
            assert!(
                seen.contains_key(&(end, 1)),
                "{}: {end}, {seen:?}",
                machine.name
            );
        }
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
    assert!(difference(
        &|state| state.executed = Some([(1, 1)].into()),
        true
    ));
    assert!(difference(
        &|state| assert!(state.can_store(DATA.into(), 1)),
        false
    ));
    assert!(difference(&store(DATA), false));
    assert!(!difference(&store(DATA + 4), false));
    assert!(difference(&store(DATA + 4), true));
}
