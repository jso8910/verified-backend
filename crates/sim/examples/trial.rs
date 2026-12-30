//! TRIAL: runs one program with one variant.
//!   trial ISA FILE MODE [MAX_STEPS]
use std::time::Instant;

use sim::{
    Options, Program,
    trial::{Evaluator, Variant},
};

fn main() {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let [isa, file, mode, rest @ ..] = &arguments[..] else {
        panic!("trial ISA FILE MODE [MAX_STEPS]");
    };
    let max_steps = rest.first().map_or(8_000_000_000, |n| n.parse().unwrap());
    let (machine, abi) = match &**isa {
        "rv32im" => (isa_riscv::machine(), isa_riscv::abi::ilp32()),
        "arm7tdmi" => (isa_arm::machine(), isa_arm::abi::aapcs32()),
        "or1k" => (isa_or1k::machine(), isa_or1k::abi::abi()),
        "lanai" => (isa_lanai::machine(), isa_lanai::abi::abi()),
        "toymin" => (toy_isas::toymin::machine(), toy_isas::toymin::abi()),
        "toyflags" => (toy_isas::toyflags::machine(), toy_isas::toyflags::abi()),
        "toymixed" => (toy_isas::toymixed::machine(), toy_isas::toymixed::abi()),
        "toyshort" => (toy_isas::toyshort::machine(), toy_isas::toyshort::abi()),
        name => panic!("unknown ISA {name}"),
    };
    if mode == "nothing" {
        return;
    }
    if mode == "operations" {
        println!("same: {} operations", sim::trial::compare_operations());
        return;
    }
    if mode == "instructions" {
        let variant = Variant {
            by_address: file == "address",
            reuse: true,
            evaluator: Evaluator::Steps,
        };
        let count = rest.first().map_or(20, |n| n.parse().unwrap());
        let (worked, refused) = sim::trial::compare_instructions(&machine, &abi, count, variant);
        println!("same: {worked} worked, {refused} refused by both");
        return;
    }
    let mut bytes = std::fs::read(file).unwrap();
    let number = match machine.data_endianness {
        isa_spec::machine::Endianness::Little => abi.elf.machine.to_le_bytes(),
        isa_spec::machine::Endianness::Big => abi.elf.machine.to_be_bytes(),
    };
    bytes[18..20].copy_from_slice(&number);
    let program = Program::load(&machine, &abi, &bytes).unwrap();
    if mode == "load" {
        return;
    }
    let start = Instant::now();
    let options = Options::steps(max_steps);
    let (mode, interrupts) = match mode.strip_suffix("+interrupts") {
        Some(mode) => (mode, true),
        None => (&**mode, false),
    };
    let options = Options { interrupts, ..options };
    // Calls a function N times: calls:NAME, and N instead of MAX_STEPS.
    if let Some(name) = mode.strip_prefix("calls:") {
        let mut caller = program.caller();
        let address = program.symbol(name).expect("is in the program");
        let mut steps = 0;
        for number in 0..max_steps as u32 {
            steps += caller.call(address, &[number, 3], 1_000_000).unwrap().steps;
        }
        println!("{steps} steps in {max_steps} calls");
        return;
    }
    let compared = mode.strip_prefix("compare-");
    let variant = |name: &str| {
        let evaluator = match name.rsplit('-').next().unwrap() {
            "isa" => Evaluator::Isa,
            "narrow" => Evaluator::Narrow,
            "steps" => Evaluator::Steps,
            _ => panic!("unknown variant {name}"),
        };
        Variant {
            by_address: name.contains("address-"),
            reuse: name.contains("reuse-"),
            evaluator,
        }
    };
    if let Some(name) = compared {
        match program.compare(max_steps, variant(name)) {
            Ok((steps, counts)) => println!("same {steps} {counts:?}"),
            Err(failure) => println!("{failure}"),
        }
        return;
    }
    let reference = match mode {
        "main" => Some(true),
        "reference" => Some(false),
        _ => None,
    };
    let (exit, counts) = match reference {
        Some(records_executed) => {
            let options = Options { records_executed, ..options };
            match program.run_with(options) {
                Ok(exit) => (exit, None),
                Err(failure) => {
                    println!("{failure}");
                    return;
                }
            }
        }
        None => {
            let run = program.run_trial(options, variant(mode));
            let Some((exit, counts)) = run else {
                println!("stopped");
                return;
            };
            (exit, Some(counts))
        }
    };
    let hash = exit.output.iter().fold(7u64, |h, b| h.wrapping_mul(31).wrapping_add((*b).into()));
    let seconds = start.elapsed().as_secs_f64();
    println!(
        "{mode} status {} output {} {hash:x} steps {} cycles {} in {seconds:.2} s {counts:?}",
        exit.status, exit.output.len(), exit.steps, exit.cycles
    );
}
