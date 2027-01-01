mod elf;

use std::{collections::HashMap, time::Duration};

use isa_abi::{Abi, registers::ReturnAddress};
use isa_spec::{
    evaluator::Fault,
    instruction_semantics::{constant, equal, immediate_field},
    isa_specification::fields_differ,
    machine::{Endianness, Machine},
};
use sim::{Device, Failure, Options, Program, Reason, Simulator};
use toy_isas::{
    asm::{
        Arg::{self, To, Value},
        Item::{self, Inst, Label, Word32},
        Toy,
    },
    toyflags, toymin, toymixed,
};

use elf::{ABSOLUTE, CODE, CONTENTS, DATA, DATA_BYTES, EXIT, Elf, OUTPUT, STACK_TOP, Symbol};

fn load(toy: &Toy, abi: &Abi, program: &[Item]) -> Program<'static> {
    let file = Elf::new(toy, abi, program).bytes();
    Program::load(toy.machine, abi, &file).unwrap()
}

/// Sets r13 to zero, to use addresses as offsets.
const ZERO: Item = Inst("XOR", &[Value(13), Value(13), Value(13)]);

fn at(address: u32) -> i64 {
    address.into()
}

/// Clang and LLD built the program. It gives the same output on this computer.
#[test]
fn a_linked_c_program_runs() {
    let machine = isa_riscv::machine();
    let file = include_bytes!("../data/program.elf");
    let program = Program::load(&machine, &isa_riscv::abi::ilp32(), file).unwrap();
    let exit = program.run(10_000).unwrap();
    let output = String::from_utf8(exit.output).unwrap();
    assert_eq!(output, include_str!("../data/program.out"));
    assert_eq!(exit.status, 42);
    // Added up separately from the text of each instruction that ran and the table
    // in docs/instruction-costs.md.
    assert_eq!((exit.steps, exit.cycles), (395, 644));

    // The program is unchanged by the first run.
    assert_eq!(program.run(exit.steps).unwrap().steps, exit.steps);
    let call = |name, arguments: &[u32]| {
        let address = program.symbol(name).unwrap();
        program.call(address, arguments, 1000).unwrap().results[0]
    };
    assert_eq!(call("factorial", &[5]), 120);
    assert_eq!(call("mix", &[100, 7]), (100 ^ 7) / 3 + 100 % 7);
    assert_eq!(program.symbol("missing"), None);
}

/// Runs both versions of the simulator, which must do the same after every instruction.
#[test]
fn both_versions_run_a_linked_c_program() {
    let machine = isa_riscv::machine();
    let file = include_bytes!("../data/program.elf");
    let program = Program::load(&machine, &isa_riscv::abi::ilp32(), file).unwrap();
    for has_interrupts in [false, true] {
        let options = Options {
            has_interrupts,
            records_executed: true,
            ..Options::steps(10_000)
        };
        let exit = program.run_with(options);
        assert_eq!(program.run_both(options), exit);
        let exit = exit.unwrap();
        let cycles = exit.executed.unwrap().into_values().sum::<u64>();
        assert_eq!(cycles, exit.cycles);
    }
    let stopped = Options::steps(100);
    assert_eq!(program.run_both(stopped), program.run_with(stopped));
}

/// Instructions with a comma between them: names, and their numbers or the label `loop`.
fn instructions(text: &str) -> Vec<(&str, Vec<Arg<'static>>)> {
    let instruction = |text| {
        let mut words = str::split_whitespace(text);
        let name = words.next().unwrap();
        let argument = |word| match word {
            "loop" => To("loop"),
            number => Value(number.parse().unwrap()),
        };
        (name, words.map(argument).collect())
    };
    text.split(',').map(instruction).collect()
}

/// Its instructions in front of the label `loop`, and those behind it.
fn load_loop(machine: Machine, abi: &Abi, before: &str, body: &str) -> Program<'static> {
    let before = (!before.is_empty()).then(|| instructions(before));
    let (before, body) = (before.unwrap_or_default(), instructions(body));
    let [mut items, body] = [&before, &body].map(|instructions| -> Vec<_> {
        let items = instructions.iter();
        items
            .map(|(name, arguments)| Inst(name, arguments))
            .collect()
    });
    items.push(Label("loop"));
    items.extend(body);
    load(&Toy::new(machine), abi, &items)
}

/// A loop with loads, stores and a branch that depends on random values. It never
/// ends, so both versions run it up to the limit. Branches have delay slots on some.
#[test]
fn both_versions_run_a_loop_on_every_isa() {
    let same = "ADD 1 1 2, SW 1 -8 14, XOR 2 2 1, LW 3 -8 14, ADD 2 2 3";
    let (toymin, toyflags, toyshort, toymixed);
    toymin = format!("{same}, BLT 1 2 loop, XOR 1 1 3, J loop");
    toyflags = format!("{same}, CMP 1 2, BLT loop, XOR 1 1 3, J loop, ADD 3 1 2");
    toymixed = "ADD 5 5 6, SW 5 -8 2, XOR 6 6 5, LW 7 -8 2, BLT 5 6 loop, CADD 5 7, J loop";
    toyshort = "ADD 1 2, STSP 1 4, XOR 2 1, LDSP 3 4, ADD 2 3, CMP 1 2, BLT loop, XOR 1 3, J loop";
    let or1k = "ADD 3 3 4, SW -8 1 3, XOR 4 4 3, LWZ 5 -8 1, SFLTS 3 4, BF loop, ADD 4 4 5, \
                J loop, XOR 3 3 5";
    // Its branches have absolute addresses, and the loop starts at 4096.
    let lanai = "ADD_R 9 10 9, ST_RM 9 -8 4, XOR_R 10 9 10, LD_RM -8 4 11, SUBS_R 9 10 12, \
                 BLT 4096, ADD_R 10 11 10, BT 4096, XOR_R 9 11 9";
    let rv32im = "ADD 5 5 6, SW 5 -8 2, XOR 6 6 5, LW 7 -8 2, BLT 5 6 loop, XOR 5 5 7, JAL 0 loop";
    let arm = "ADD_R 1 1 2, STR_I 1 13 -8, EOR_R 2 2 1, LDR_I 3 13 -8, CMP_R 1 2, BLT loop, \
               EOR_R 1 1 3, B loop";
    let mut toys = toy_isas::all().into_iter();
    let mut toy = || toys.next().unwrap();
    let programs = [
        (toy(), &*toymin),
        (toy(), &toyflags),
        (toy(), toyshort),
        (toy(), toymixed),
        ((isa_or1k::machine(), isa_or1k::abi::abi()), or1k),
        ((isa_lanai::machine(), isa_lanai::abi::abi()), lanai),
        ((isa_riscv::machine(), isa_riscv::abi::ilp32()), rv32im),
        ((isa_arm::machine(), isa_arm::abi::aapcs32()), arm),
    ];
    for ((machine, abi), text) in programs {
        // The stores of toyshort are above the stack pointer.
        let before = match &*machine.name {
            "toyshort" => "ADDSP -8",
            _ => "",
        };
        let failure = load_loop(machine, &abi, before, text).run_both(Options::steps(3000));
        let failure = failure.unwrap_err();
        assert_eq!(failure.reason, Reason::StepLimit, "{failure}");
    }
}

/// Delay slots with a store to a device, which isa-spec runs, and with a new stack
/// pointer, after which an interrupt comes. The limit comes after each instruction of the loop.
#[test]
fn both_versions_do_the_same_in_delay_slots() {
    let toyflags = (
        "LUI 4 0, ORI 4 4 12288",
        "ADD 1 1 2, CMP 1 2, BLT loop, SB 1 0 4, SUBI 14 14 8, XOR 2 2 1, J loop, ADDI 14 14 8",
    );
    let or1k = (
        "MOVHI 6 0, ORI 6 6 12288",
        "ADD 3 3 4, SFLTS 3 4, BF loop, SB 0 6 3, ADDI 1 1 -8, XOR 4 4 3, J loop, ADDI 1 1 8",
    );
    // Its branches have absolute addresses. The return address is on the stack.
    let lanai = (
        "ADD_RI_LO 0 12288 13",
        "ADD_R 9 10 9, SUBS_R 9 10 12, BLT 4100, STB_SPLS_ZERO 9 13, SUB_RI_LO 4 4 4, \
         XOR_R 10 9 10, BT 4100, ADD_RI_LO 4 4 4",
    );
    let programs = [
        ((toyflags::machine(), toyflags::abi()), toyflags),
        ((isa_or1k::machine(), isa_or1k::abi::abi()), or1k),
        ((isa_lanai::machine(), isa_lanai::abi::abi()), lanai),
    ];
    for ((machine, abi), (before, body)) in programs {
        let program = load_loop(machine, &abi, before, body);
        for steps in (1..=24).chain([3000]) {
            let options = Options {
                has_interrupts: true,
                ..Options::steps(steps)
            };
            let failure = program.run_both(options).unwrap_err();
            assert_eq!(failure.reason, Reason::StepLimit, "{failure}");
            assert!(steps < 24 || !failure.output.is_empty(), "{failure}");
        }
    }
}

/// Each instruction gets its own cycles, also one in a delay slot. They are counted by hand
/// from the table of the OR1200.
#[test]
fn a_delay_slot_has_its_own_cycles() {
    // It adds 1 up to 3, each time with a multiplication in the delay slot. The store in the
    // last delay slot ends the program.
    let before = "MOVHI 6 0, ORI 6 6 12288, MOVHI 3 0, MOVHI 4 0, ADDI 4 4 3";
    let body = "ADDI 3 3 1, SFLTS 3 4, BF loop, MUL 5 3 3, J loop, SW 4 6 5";
    let program = load_loop(isa_or1k::machine(), &isa_or1k::abi::abi(), before, body);
    let options = Options {
        records_executed: true,
        ..Options::steps(100)
    };
    let exit = program.run_both(options).unwrap();
    assert_eq!((exit.status, exit.cycles), (3 * 3, 25));
    let cycles = [1, 1, 1, 1, 1, 3, 3, 3, 3 * 3, 1, 1];
    let expected = (CODE..).step_by(4).zip(cycles);
    assert_eq!(exit.executed, Some(expected.collect()));
}

/// The cycles are counted by hand from the disassembly and Ibex's table.
#[test]
fn calls_count_cycles() {
    let machine = isa_riscv::machine();
    let file = include_bytes!("../data/program.elf");
    let program = Program::load(&machine, &isa_riscv::abi::ilp32(), file).unwrap();
    let mut caller = program.caller();
    let mut call = |name, arguments: &[u32]| {
        let address = program.symbol(name).unwrap();
        let call = caller.call(address, arguments, 1000).unwrap();
        (call.steps, call.cycles)
    };
    // Three instructions, a branch that is taken, and the return.
    assert_eq!(call("factorial", &[1]), (5, 3 + 3 + 2));
    // Now that branch is not taken. Four times: `mul`, `addi` and a branch, which is
    // not taken the last time.
    let rounds = 4 * (3 + 1) + 3 * 3 + 1;
    assert_eq!(call("factorial", &[5]), (17, 3 + 1 + rounds + 2));
    // Among calculations, `remu` and `mulhu`.
    assert_eq!(call("mix", &[100, 7]), (9, 6 + 38 + 4 + 2));
}

/// The costs that depend on a factor, a condition and a list of registers. The
/// cycles are counted by hand from the table of the ARM7TDMI.
#[test]
fn calls_count_varying_cycles() {
    let toy = Toy::new(isa_arm::machine());
    let [equal, not_equal] = [0, 1];
    let program = [
        // Saves r4, r5 and lr, and r6 to keep the stack pointer aligned.
        Inst("STMDB_WB", &[Value(13), Value(0x4070)]),
        Inst("MUL", &[Value(2), Value(0), Value(1)]),
        Inst("UMLAL", &[Value(4), Value(5), Value(0), Value(1)]),
        Label("loop"),
        Inst("SUBS_I", &[Value(0), Value(0), Value(1)]),
        Inst("MUL_COND", &[Value(3), Value(0), Value(1), Value(equal)]),
        Inst("BNE", &[To("loop")]),
        // Only the second one runs. It restores r4 to r6, and returns.
        Inst(
            "LDM_WB_PC_COND",
            &[Value(13), Value(0x8070), Value(not_equal)],
        ),
        Inst("LDM_WB_PC", &[Value(13), Value(0x8070)]),
    ];
    let program = load(&toy, &isa_arm::abi::aapcs32(), &program);
    let mut caller = program.caller();
    // The sizes of the last factor in bytes, for `mul` and for `umlal`. Only `mul`
    // leaves out leading ones.
    for (factor, signed, unsigned) in [(0xffff_ff00, 1, 4), (0x1234_5678, 4, 4)] {
        let call = caller.call(CODE, &[3, factor], 100).unwrap();
        // Three rounds. The multiplication runs in the last one, without the branch.
        let rounds = 2 * (1 + 1 + 3) + 1 + (1 + signed) + 1;
        let cycles = 5 + (1 + signed) + (3 + unsigned) + rounds + 1 + (6 + 2);
        assert_eq!((call.steps, call.cycles), (14, cycles));
    }
}

/// Output, initialized and zeroed data, and both byte orders.
#[test]
fn toy_programs_run() {
    let toys: [(Machine, Abi); 2] = [
        (toymin::machine(), toymin::abi()),
        (toyflags::machine(), toyflags::abi()),
    ];
    for (machine, abi) in toys {
        let toy = Toy::new(machine);
        let program = [
            ZERO,
            Inst("LBU", &[Value(1), Value(at(DATA + 1)), Value(13)]),
            Inst("SB", &[Value(1), Value(at(OUTPUT)), Value(13)]),
            Inst(
                "LBU",
                &[Value(1), Value(at(DATA + DATA_BYTES - 1)), Value(13)],
            ),
            Inst("SB", &[Value(1), Value(at(OUTPUT)), Value(13)]),
            Inst("LW", &[Value(1), Value(at(DATA)), Value(13)]),
            Inst("SW", &[Value(1), Value(at(DATA + 4)), Value(13)]),
            Inst("LW", &[Value(2), Value(at(DATA + 4)), Value(13)]),
            Inst("SW", &[Value(2), Value(-4), Value(14)]),
            Inst("LW", &[Value(3), Value(-4), Value(14)]),
            Inst("SW", &[Value(3), Value(at(EXIT)), Value(13)]),
        ];
        let exit = load(&toy, &abi, &program).run(11).unwrap();
        let word = CONTENTS[..4].try_into().unwrap();
        let status = match toy.machine.data_endianness {
            Endianness::Little => u32::from_le_bytes(word),
            Endianness::Big => u32::from_be_bytes(word),
        };
        assert_eq!((exit.status, &exit.output[..]), (status, &[2, 0][..]));
        // The toy ISAs have no costs, so each instruction takes one cycle.
        assert_eq!((exit.steps, exit.cycles), (11, 11));
    }
}

/// Whether a program finds its word again that is `below` the stack pointer. It moves
/// the stack pointer `up` for a moment, and then runs `others` before it looks.
fn keeps_a_word(abi: &Abi, below: i64, up: i64, others: usize) -> Result<bool, Failure> {
    let toy = Toy::new(toymin::machine());
    let store = [Value(1), Value(-below), Value(14)];
    let load_again = [Value(2), Value(-below), Value(14)];
    let [move_up, move_back] = [up, -up].map(|bytes| [Value(14), Value(14), Value(bytes)]);
    let exit = [Value(2), Value(at(EXIT)), Value(13)];
    let mut program = vec![
        ZERO,
        Inst("ADDI", &[Value(1), Value(13), Value(77)]),
        Inst("ADDI", &[Value(14), Value(14), Value(-64)]),
        Inst("SW", &store),
        Inst("ADDI", &move_up),
        Inst("ADDI", &move_back),
    ];
    program.extend((0..others).map(|_| Inst("NOP", &[])));
    program.extend([Inst("LW", &load_again), Inst("SW", &exit)]);
    let program = load(&toy, abi, &program);
    // Nothing is wrong without interrupts.
    assert_eq!(program.run(1000).unwrap().status, 77);
    let exit = program.run_with_interrupts(1000)?;
    assert_eq!(program.run_with_interrupts(1000).unwrap(), exit);
    Ok(exit.status == 77)
}

/// The memory below the stack pointer can change after every instruction.
#[test]
fn interrupts() {
    let mut abi = toymin::abi();
    let keeps = |abi: &Abi, below, up, others| keeps_a_word(abi, below, up, others).unwrap();
    // On the stack, and then above the stack pointer for a moment, and 4 bytes above.
    assert!(keeps(&abi, 0, 0, 0));
    assert!(!keeps(&abi, 0, 16, 0));
    assert!(!keeps(&abi, -12, 16, 0));
    assert!(keeps(&abi, -16, 16, 0));
    // An interrupt overwrites 256 bytes.
    assert!(!keeps(&abi, 240, 16, 0));
    assert!(!keeps(&abi, 256, 16, 0));
    assert!(keeps(&abi, 260, 16, 0));
    // Nothing moves the stack pointer here, so only a random one comes, and only if
    // the program takes long enough.
    assert!(keeps(&abi, 4, 0, 0));
    assert!(!keeps(&abi, 4, 0, 200));
    // The ABI can protect an area.
    abi.call.red_zone = 128;
    for (below, is_kept) in [
        (4, true),
        (128, true),
        (132, false),
        (384, false),
        (388, true),
    ] {
        assert_eq!(keeps(&abi, below, 0, 200), is_kept, "{below}");
    }
    // The stack pointer may be at the first address above the stack, but not higher.
    assert!(!keeps(&toymin::abi(), 0, 64, 0));
    let failure = keeps_a_word(&toymin::abi(), 0, 72, 0).unwrap_err();
    assert_eq!(failure.reason, Reason::OutsideStack(STACK_TOP + 8));
    // The stack has 1 MiB.
    let toy = Toy::new(toymin::machine());
    let run = |more: i64| {
        let more = [Value(14), Value(14), Value(-more)];
        let program = [
            ZERO,
            Inst("LUI", &[Value(1), Value(1 << 4)]),
            Inst("SUB", &[Value(14), Value(14), Value(1)]),
            Inst("ADDI", &more),
            Inst("SW", &[Value(13), Value(at(EXIT)), Value(13)]),
        ];
        load(&toy, &toymin::abi(), &program).run_with_interrupts(1000)
    };
    assert_eq!(run(0).unwrap().status, 0);
    let failure = run(8).unwrap_err();
    assert_eq!(
        failure.reason,
        Reason::OutsideStack(STACK_TOP - (1 << 20) - 8)
    );
    assert_eq!((failure.pc, failure.steps), (CODE + 12, 3));
}

#[test]
fn faults_are_reported() {
    let toy = Toy::new(toymin::machine());
    let run = |instruction: Item| {
        let program = load(&toy, &toymin::abi(), &[ZERO, Label("bad"), instruction]);
        program.run(100).unwrap_err()
    };
    let memory = |address, fault| Reason::Memory { address, fault };
    let load_word = |address| run(Inst("LW", &[Value(1), Value(at(address)), Value(13)]));
    let store = |form, address| run(Inst(form, &[Value(1), Value(at(address)), Value(13)]));

    let cases = [
        (load_word(0x6000), memory(0x6000, Fault::Unmapped)),
        (store("SW", 0x6000), memory(0x6000, Fault::Unmapped)),
        // Only half of the word is there.
        (load_word(DATA + 8), memory(DATA + 8, Fault::Unmapped)),
        (load_word(EXIT + 4), memory(EXIT + 4, Fault::Unmapped)),
        (store("SW", CODE), memory(CODE, Fault::ReadOnly)),
        (load_word(DATA + 1), memory(DATA + 1, Fault::Misaligned)),
        (load_word(OUTPUT), Reason::Device(Device::Output)),
        (load_word(EXIT), Reason::Device(Device::Exit)),
        (store("SW", OUTPUT), Reason::Device(Device::Output)),
        (store("SB", EXIT), Reason::Device(Device::Exit)),
        (store("SH", EXIT + 2), Reason::Device(Device::Exit)),
    ];
    for (failure, reason) in cases {
        assert_eq!(failure.reason, reason);
        assert_eq!((failure.pc, failure.steps), (CODE + 4, 1));
        assert_eq!(failure.location, Some(("bad".into(), 0)));
    }

    let failure = run(Inst("J", &[To("bad")]));
    assert_eq!((failure.reason, failure.steps), (Reason::StepLimit, 100));
    let failure = run(Word32(u32::MAX));
    assert!(matches!(failure.reason, Reason::Step(_)));
    assert_eq!(failure.instruction, None);
    // The program continues after its last instruction.
    let failure = run(Inst("NOP", &[]));
    assert_eq!(failure.reason, memory(CODE + 8, Fault::Unmapped));
}

#[test]
fn a_program_that_hangs_stops_in_time() {
    let toy = Toy::new(toymin::machine());
    let program = [Label("start"), Inst("J", &[To("start")])];
    let options = Options {
        max_time: Duration::from_millis(100),
        ..Options::steps(u64::MAX)
    };
    let failure = load(&toy, &toymin::abi(), &program).run_with(options);
    let failure = failure.unwrap_err();
    assert_eq!(failure.reason, Reason::TimeLimit);
    assert!(failure.steps > 0);
}

/// The same word runs if the ISA does not forbid it.
#[test]
fn registers_that_must_differ() {
    let free = Toy::new(toymin::machine());
    let mut machine = toymin::machine();
    let mut instructions = machine.isa.instructions.iter_mut();
    let add = instructions.find(|i| i.name == "add").unwrap();
    add.forms[0].when = fields_differ(["rd", "ra"]);
    let restricted = Toy::new(machine);
    let run = |toy, ra| {
        let word = free.word("ADD", &[1, ra, 2]) as u32;
        let program = load(toy, &toymin::abi(), &[Word32(word)]);
        program.run(1).unwrap_err()
    };
    for (toy, ra) in [(&free, 1), (&restricted, 2)] {
        assert_eq!(run(toy, ra).reason, Reason::StepLimit);
    }
    let failure = run(&restricted, 1);
    assert!(matches!(failure.reason, Reason::Step(_)), "{failure}");
    assert_eq!((failure.instruction, failure.steps), (None, 0));
}

/// The specification calculates something, but the hardware may do anything.
#[test]
fn cases_that_the_manual_does_not_define() {
    let mut machine = toymin::machine();
    let mut instructions = machine.isa.instructions.iter_mut();
    let add = instructions.find(|i| i.name == "addi").unwrap();
    let is_five = equal(immediate_field("imm"), constant(5, 16));
    *add = add.clone().undefined_if(is_five, "it adds 5");
    let toy = Toy::new(machine);
    let program = [
        ZERO,
        Inst("ADDI", &[Value(1), Value(13), Value(4)]),
        Label("bad"),
        Inst("ADDI", &[Value(1), Value(13), Value(5)]),
        Inst("ADDI", &[Value(1), Value(13), Value(6)]),
    ];
    let failure = load(&toy, &toymin::abi(), &program).run(100).unwrap_err();
    let expected = "the manual does not define the instruction if it adds 5
  at 0x1008 <bad>: addi r1, r13, 5
  after 2 steps";
    assert_eq!(failure.to_string(), expected);
}

#[test]
fn failures_say_where_and_what() {
    let toy = Toy::new(toymin::machine());
    let program = [
        Label("main"),
        ZERO,
        Inst("ADDI", &[Value(1), Value(13), Value(b'!'.into())]),
        Inst("SB", &[Value(1), Value(at(OUTPUT)), Value(13)]),
        Inst("LW", &[Value(1), Value(at(DATA + 1)), Value(13)]),
    ];
    let abi = toymin::abi();
    let expected = "memory at 0x2001: misaligned
  at 0x100c <main+0xc>: lw r1, 8193(r13)
  after 3 steps
  output: \"!\"";
    let failure = load(&toy, &abi, &program).run(100).unwrap_err();
    assert_eq!(failure.to_string(), expected);
    // The syntax from the caller gives the same message.
    let simulator = Simulator::new(toy.machine, &abi).unwrap();
    let simulator = simulator.with_syntax(&toy.syntax);
    let program = simulator.load(&Elf::new(&toy, &abi, &program).bytes());
    let failure = program.unwrap().run(100).unwrap_err();
    assert_eq!(failure.to_string(), expected);
}

/// A program changes its registers and memory, which must not reach the next run or
/// another program.
#[test]
fn every_run_starts_the_same() {
    let toy = Toy::new(toymin::machine());
    let abi = toymin::abi();
    // Ends with the first word below the stack pointer plus r5, which nothing has
    // set, and changes both and the data.
    let program = [
        ZERO,
        Inst("LW", &[Value(3), Value(-4), Value(14)]),
        Inst("LW", &[Value(2), Value(at(DATA)), Value(13)]),
        Inst("ADD", &[Value(3), Value(3), Value(5)]),
        Inst("ADD", &[Value(3), Value(3), Value(2)]),
        Inst("ADDI", &[Value(5), Value(13), Value(1)]),
        Inst("SW", &[Value(5), Value(-4), Value(14)]),
        Inst("SW", &[Value(5), Value(at(DATA)), Value(13)]),
        Inst("SW", &[Value(3), Value(at(EXIT)), Value(13)]),
    ];
    let simulator = Simulator::new(toy.machine, &abi).unwrap();
    let file = Elf::new(&toy, &abi, &program).bytes();
    let [first, second] = [(); 2].map(|_| simulator.load(&file).unwrap());
    let exit = first.run(100).unwrap();
    // From the simulator before it kept its first state, so that a change of the
    // random values is noticed.
    assert_eq!(exit.status, 579_825_167);
    for program in [&first, &second, &load(&toy, &abi, &program)] {
        assert_eq!(program.run(100).as_ref(), Ok(&exit));
    }
}

/// How often a condition holds in 64 rounds, right after an instruction of Lanai that sets
/// the flags and whose own condition is false. Before it, `eq` and `uge` hold.
fn rounds_that_hold(form: &str, condition: u32) -> u32 {
    let (machine, abi) = (isa_lanai::machine(), isa_lanai::abi::abi());
    // Its branches have absolute addresses, and each has a delay slot.
    let text = format!(
        "SLI 0 9, SLI 64 10, SUBS_R 0 0 0, {form} 0 1 0 6, SCC 11 {condition}, ADD_R 9 11 9, \
         SUBS_RI_LO 10 1 10, BNE 4104, ADD_R 0 0 0, SLI {EXIT} 12, ST_RM_ZERO 9 12"
    );
    let items = instructions(&text);
    let items = items.iter().map(|(name, arguments)| Inst(name, arguments));
    let program = load(&Toy::new(machine), &abi, &items.collect::<Vec<_>>());
    let options = Options::steps(1000);
    let exit = program.run_with(options);
    assert_eq!(program.run_both(options), exit);
    assert_eq!(program.run_with(options), exit);
    exit.unwrap().status
}

/// Only the flags that the instruction would write are unknown (Q562, 2a).
#[test]
fn logical_operations_of_lanai_keep_the_carry_flag() {
    for form in ["ANDS_R_COND", "ORS_R_COND", "XORS_R_COND"] {
        assert_eq!(rounds_that_hold(form, 5), 64, "{form}");
    }
}

/// An unknown flag is not always the old one or always the new one, and it is the same in
/// both versions of the simulator and in each run.
#[test]
#[ignore = "needs the effect for unknown values, Q563"]
fn unknown_flags_change_from_round_to_round() {
    for (form, condition) in [("SUBS_R_COND", 7), ("SUBS_R_COND", 5), ("ANDS_R_COND", 7)] {
        let count = rounds_that_hold(form, condition);
        assert!((1..64).contains(&count), "{form} {condition}: {count}");
    }
}

/// The same as above, for calls. The function returns the first word below its stack
/// pointer plus r5, which nothing has set, and changes both.
#[test]
fn every_call_starts_the_same() {
    let toy = Toy::new(toymin::machine());
    let program = [
        Inst("LW", &[Value(0), Value(-4), Value(14)]),
        Inst("ADD", &[Value(0), Value(0), Value(5)]),
        Inst("SW", &[Value(14), Value(-4), Value(14)]),
        Inst("ADDI", &[Value(5), Value(14), Value(1)]),
        Inst("JR", &[Value(15)]),
    ];
    let program = load(&toy, &toymin::abi(), &program);
    let mut caller = program.caller();
    let first = caller.call(CODE, &[], 100).unwrap();
    assert_eq!(caller.call(CODE, &[], 100).as_ref(), Ok(&first));
    assert_eq!(program.call(CODE, &[], 100), Ok(first));
}

#[test]
fn wrong_machines_are_refused() {
    let toy = Toy::new(toymin::machine());
    let mut machine = toy.machine.clone();
    machine.instruction_alignment = 3;
    let refused = Simulator::new(&machine, &toymin::abi()).map(drop);
    let expected = "instruction alignment 3 is not a power of two";
    assert_eq!(refused, Err(expected.into()));
    let mut abi = toymin::abi();
    abi.stack_alignment = 3;
    assert!(Simulator::new(toy.machine, &abi).is_err());
}

#[test]
fn symbols_and_the_entry_point_come_from_the_file() {
    let toy = Toy::new(toyflags::machine());
    let abi = toyflags::abi();
    let program = [
        Label("first"),
        Inst("NOP", &[]),
        Label("main"),
        Inst("J", &[To("first")]),
        Inst("J", &[To("main")]),
    ];
    let mut elf = Elf::new(&toy, &abi, &program);
    elf.entry = CODE + 4;
    let mut add = |name: &str, address, section, global| {
        elf.symbols.push(Symbol {
            name: name.into(),
            address,
            section,
            global,
        });
    };
    // A static function of another file, which must not replace the global one.
    add("main", CODE, 1, false);
    // None of these names a place in the code.
    add("$x", CODE + 8, 1, false);
    add("", CODE + 8, 1, false);
    add("number", CODE + 8, ABSOLUTE, true);
    let program = Program::load(toy.machine, &abi, &elf.bytes()).unwrap();
    assert_eq!(program.symbol("main"), Some(CODE + 4));
    // A jump cannot be in a delay slot.
    let failure = program.run(10).unwrap_err();
    assert_eq!((failure.pc, failure.steps), (CODE + 8, 1));
    assert_eq!(failure.location, Some(("main".into(), 4)));
    let text = failure.instruction.unwrap();
    assert!(text.ends_with(" 0x1004 <main>"), "{text}");
}

/// Registers and the stack start with the same arbitrary values in every run.
#[test]
fn uninitialized_state_is_not_zero() {
    let toy = Toy::new(toymin::machine());
    for load_stack in [
        Inst("NOP", &[]),
        Inst("LW", &[Value(5), Value(-64), Value(14)]),
    ] {
        let store = Inst("SW", &[Value(5), Value(at(EXIT)), Value(13)]);
        let program = load(&toy, &toymin::abi(), &[ZERO, load_stack, store]);
        let exit = program.run(3).unwrap();
        assert_ne!(exit.status, 0);
        assert_eq!(program.run(3), Ok(exit));
    }
}

/// After every instruction, also between two that together keep the alignment.
#[test]
fn the_stack_pointer_stays_aligned() {
    let toy = Toy::new(toymin::machine());
    let mut abi = toymin::abi();
    assert_eq!(abi.stack_alignment, 8);
    let run = |abi: &Abi, first: i64, second: i64| {
        let moves = [first, second].map(|bytes| [Value(14), Value(14), Value(bytes)]);
        let mut program = vec![ZERO];
        program.extend(moves.iter().map(|operands| Inst("ADDI", operands)));
        let exit = [Value(13), Value(at(EXIT)), Value(13)];
        program.push(Inst("SW", &exit));
        let program = load(&toy, abi, &program);
        let results = [program.run(100), program.run_with_interrupts(100)];
        let [plain, interrupted] = results.map(|result| result.map(|exit| exit.status));
        assert_eq!(plain, interrupted);
        plain.map_err(|failure| (failure.reason, failure.pc))
    };
    let unaligned = |below, pc| Err((Reason::UnalignedStack(STACK_TOP - below), pc));
    let [first, second] = [CODE + 4, CODE + 8];
    assert_eq!(run(&abi, -16, 8), Ok(0));
    assert_eq!(run(&abi, -12, -4), unaligned(12, first));
    assert_eq!(run(&abi, -8, -1), unaligned(9, second));

    // A call pushes 4 bytes, so the program starts 4 bytes below an aligned address.
    abi.registers.return_address = ReturnAddress::Stack { offset: 0 };
    assert_eq!(run(&abi, 0, 0), Ok(0));
    // A frame, and the next call. Then the end of a function and the next call.
    assert_eq!(run(&abi, -12, -4), Ok(0));
    assert_eq!(run(&abi, 4, -4), Ok(0));
    // From one unaligned value to another: a frame of a wrong size.
    assert_eq!(run(&abi, -8, 0), unaligned(12, first));
    assert_eq!(run(&abi, -12, -1), unaligned(17, second));
}

/// On the toy with a delay slot, so that a call ends after the slot.
#[test]
fn calls_must_follow_the_abi() {
    let toy = Toy::new(toyflags::machine());
    let program = [
        Label("sum"),
        Inst("ADDI", &[Value(14), Value(14), Value(-8)]),
        Inst("SW", &[Value(7), Value(0), Value(14)]),
        Inst("ADD", &[Value(7), Value(0), Value(1)]),
        Inst("MOV", &[Value(0), Value(7)]),
        Inst("LW", &[Value(7), Value(0), Value(14)]),
        Inst("JR", &[Value(15)]),
        Inst("ADDI", &[Value(14), Value(14), Value(8)]),
        Label("saved_register"),
        Inst("JR", &[Value(15)]),
        Inst("ADDI", &[Value(7), Value(7), Value(1)]),
        Label("stack_pointer"),
        Inst("JR", &[Value(15)]),
        Inst("ADDI", &[Value(14), Value(14), Value(-8)]),
        Label("callers_stack"),
        Inst("LBU", &[Value(1), Value(5), Value(14)]),
        Inst("ADDI", &[Value(1), Value(1), Value(1)]),
        Inst("JR", &[Value(15)]),
        Inst("SB", &[Value(1), Value(5), Value(14)]),
        Label("keeps_stack"),
        Inst("LBU", &[Value(1), Value(5), Value(14)]),
        Inst("JR", &[Value(15)]),
        Inst("SB", &[Value(1), Value(5), Value(14)]),
        Label("exits"),
        ZERO,
        Inst("SW", &[Value(0), Value(at(EXIT)), Value(13)]),
    ];
    let program = load(&toy, &toyflags::abi(), &program);
    let call = |name, arguments: &[u32]| {
        let address = program.symbol(name).unwrap();
        program.call(address, arguments, 100)
    };
    let sum = call("sum", &[40, 2]).unwrap();
    assert_eq!((sum.results[0], sum.steps), (42, 7));

    // Also a load and a store of the same byte.
    let place = STACK_TOP - 256 + 5;
    assert_eq!(
        call("keeps_stack", &[]).unwrap().accesses,
        [(place, 1), (place, 1)]
    );
    // It saves a register and restores it.
    assert_eq!(sum.accesses, [(STACK_TOP - 264, 4); 2]);

    let reason = |name| call(name, &[9]).unwrap_err().reason;
    assert_eq!(reason("saved_register"), Reason::Register("r7".into()));
    assert_eq!(reason("stack_pointer"), Reason::Register("r14".into()));
    assert_eq!(reason("callers_stack"), Reason::Stack(place));
    assert_eq!(reason("exits"), Reason::Exited(9));
}

/// A call that pushes the return address, as on Lanai, and one that stores it
/// below the stack pointer.
#[test]
fn return_addresses_can_be_on_the_stack() {
    let toy = Toy::new(toymin::machine());
    let call = |offset, pop| -> Result<u32, Failure> {
        let mut abi = toymin::abi();
        abi.registers.return_address = ReturnAddress::Stack { offset };
        let program = [
            Inst("LW", &[Value(15), Value(offset.into()), Value(14)]),
            Inst("ADDI", &[Value(14), Value(14), Value(pop)]),
            Inst("JR", &[Value(15)]),
        ];
        let call = load(&toy, &abi, &program).call(CODE, &[42], 100)?;
        Ok(call.results[0])
    };
    assert_eq!(call(0, 4), Ok(42));
    assert_eq!(call(-4, 0), Ok(42));
    for (offset, pop) in [(0, 0), (-4, 8)] {
        let failure = call(offset, pop).unwrap_err();
        assert_eq!(failure.reason, Reason::Register("r14".into()));
    }
}

/// The entry point can be a compiled function, which expects the stack pointer
/// that a call leaves.
#[test]
fn a_program_starts_as_after_a_call() {
    let toy = Toy::new(toymin::machine());
    let exit = |return_address, records_executed| {
        let mut abi = toymin::abi();
        abi.registers.return_address = return_address;
        let store = Inst("SW", &[Value(14), Value(at(EXIT)), Value(13)]);
        let program = [ZERO, store, Inst("NOP", &[])];
        let options = Options {
            records_executed,
            ..Options::steps(3)
        };
        load(&toy, &abi, &program).run_with(options).unwrap()
    };
    let pushed = exit(ReturnAddress::Stack { offset: 0 }, false);
    assert_eq!((pushed.status, pushed.executed), (STACK_TOP - 4, None));
    let below = exit(ReturnAddress::Stack { offset: -4 }, true);
    assert_eq!(below.status, STACK_TOP);
    assert_eq!(
        below.executed,
        Some(HashMap::from([(CODE, 1), (CODE + 4, 1)]))
    );
}

#[test]
fn wrong_files_are_refused() {
    let toy = Toy::new(toymin::machine());
    let abi = toymin::abi();
    let load = |change: &dyn Fn(&mut Elf)| {
        let mut elf = Elf::new(&toy, &abi, &[Inst("NOP", &[])]);
        change(&mut elf);
        Program::load(toy.machine, &abi, &elf.bytes()).map(drop)
    };
    assert_eq!(load(&|_| ()), Ok(()));
    let machine = abi.elf.machine;
    let wrong_machine = format!("the file is for ELF machine 40, not {machine}");
    let device = |elf: &mut Elf, name: &str, address| {
        let mut symbols = elf.symbols.iter_mut();
        symbols.find(|symbol| symbol.name == name).unwrap().address = address;
    };
    let cases: [(&str, &dyn Fn(&mut Elf)); 9] = [
        ("the file is Big endian", &|e| {
            e.endianness = Endianness::Big
        }),
        (&wrong_machine, &|e| e.machine = 40),
        ("the file is not a linked executable", &|e| e.kind = 1),
        ("the program has no symbol `vb_exit`", &|e| {
            e.symbols.retain(|symbol| symbol.name != "vb_exit");
        }),
        ("a segment is larger in the file than in memory", &|e| {
            e.segments[1].3 = 5;
        }),
        ("the stack would start below address 0", &|e| {
            device(e, "vb_stack_top", 0x8_0000);
        }),
        (
            "addresses 0x2000..0x200a and 0x2009..0x200a overlap",
            &|e| {
                device(e, "vb_output", DATA + 9);
            },
        ),
        (
            "addresses 0x1000..0x1004 and 0x1002..0x100c overlap",
            &|e| {
                e.segments[1].0 = CODE + 2;
            },
        ),
        ("the program does not fit in 32-bit addresses", &|e| {
            device(e, "vb_exit", u32::MAX);
        }),
    ];
    for (expected, change) in cases {
        assert_eq!(load(change), Err(expected.into()));
    }
    let refused = |file: &[u8]| {
        Program::load(toy.machine, &abi, file)
            .map(drop)
            .unwrap_err()
    };
    assert!(refused(b"text").starts_with("invalid ELF file: "));
    let mut wide = Elf::new(&toy, &abi, &[]).bytes();
    wide[4] = 2;
    assert_eq!(refused(&wide), "expected a 32-bit ELF file, not Elf64");
}

/// Instructions of 2, 4 and 6 bytes.
#[test]
fn the_size_of_an_instruction_is_known() {
    let toy = Toy::new(toymixed::machine());
    let long = [Value(5), Value(0)];
    let cut_off = toy.encode("MOVI32", &[5, 0])[..4].try_into().unwrap();
    let items = [
        Inst("CADD", &[Value(5), Value(6)]),
        Inst("ADD", &[Value(5), Value(5), Value(6)]),
        Inst("MOVI32", &long),
        Word32(u32::from_le_bytes(cut_off)),
    ];
    let size = |items, offset| {
        let program = load(&toy, &toymixed::abi(), items);
        program.instruction_size(CODE.wrapping_add_signed(offset))
    };
    let sizes = [0, 2, 6, 12].map(|offset| size(&items, offset));
    assert_eq!(sizes, [Some(2), Some(4), Some(6), None]);
    assert_eq!(size(&items[..3], 6), Some(6));
    // Not aligned, and not in memory.
    assert_eq!([1, -2, 16].map(|offset| size(&items, offset)), [None; 3]);
}
