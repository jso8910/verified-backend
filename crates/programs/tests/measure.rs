//! Measuring programs, without LLVM. No benchmark program is used here: the linked program
//! of the simulator's tests, and invented ones made from it.
use std::{fs, path::Path};

use isa_abi::Abi;
use isa_spec::machine::Machine;
use programs::measure::{Cost, Measure, Results, Run};
use sim::Options;

const DATA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../sim/tests/data");

fn rv32im() -> (Machine, Abi) {
    (isa_riscv::machine(), isa_riscv::abi::ilp32())
}

/// `crates/sim/tests/data/program.elf`, which ends with status 42, but here with 0.
fn linked() -> Vec<u8> {
    let mut file = fs::read(Path::new(DATA).join("program.elf")).unwrap();
    // `li a4, 42` becomes `li a4, 0`.
    let place = file
        .chunks(4)
        .position(|word| *word == 0x02a0_0713_u32.to_le_bytes());
    put(&mut file, 4 * place.unwrap(), &[0x0000_0713]);
    file
}

fn put(file: &mut [u8], at: usize, words: &[u32]) {
    for (index, word) in words.iter().enumerate() {
        file[at + 4 * index..][..4].copy_from_slice(&word.to_le_bytes());
    }
}

fn printed() -> Result<Vec<u8>, String> {
    Ok(fs::read(Path::new(DATA).join("program.out")).unwrap())
}

fn ran(steps: u64, cycles: u64) -> Run {
    let was_stored = false;
    let cost = Ok(Cost { steps, cycles });
    Run { was_stored, cost }
}

fn stored(run: &Run) -> Run {
    assert!(run.cost.is_ok());
    let was_stored = true;
    Run {
        was_stored,
        ..run.clone()
    }
}

#[test]
fn only_a_changed_file_runs_again() {
    let (machine, abi) = rv32im();
    let measure = Measure::new(&machine, &abi).unwrap();
    let (file, output) = (linked(), printed());
    let run = |file: &[u8], steps| measure.run(file, Options::steps(steps), Some(&output));
    let first = run(&file, 10_000);
    // The numbers of `a_linked_c_program_runs` in crates/sim.
    assert_eq!(first, ran(395, 644));
    assert_eq!(run(&file, 10_000), stored(&first));
    // Another limit, although it is high enough too.
    assert_eq!(run(&file, 10_001), first);
    // One byte at the end, in the names of the symbols, which no program sees.
    let mut other = file.clone();
    *other.last_mut().unwrap() ^= 1;
    assert_eq!(run(&other, 10_000), first);
    assert_eq!(run(&other, 10_000), stored(&first));
}

#[test]
fn a_result_is_only_for_its_machine_and_abi() {
    let (machine, abi) = rv32im();
    let (file, output) = (linked(), printed());
    let run = |machine: &Machine, abi: &Abi, results: &Results| {
        let measure = Measure::new(machine, abi).unwrap();
        let measure = measure.with_results(results.clone());
        let run = measure.run(&file, Options::steps(10_000), Some(&output));
        (run, measure.results())
    };
    let (first, results) = run(&machine, &abi, &Results::default());
    assert_eq!(first, ran(395, 644));
    assert_eq!(run(&machine, &abi, &results).0, stored(&first));

    // Only the cost of a multiplication, or of a branch that is not taken.
    for name in ["mul", "bne"] {
        let mut other = machine.clone();
        let rows = &mut other.costs[0].rows;
        let row = rows
            .iter_mut()
            .find(|(names, _)| names.iter().any(|n| n == name));
        let cost = &mut row.unwrap().1;
        *cost = match name {
            "mul" => isa_spec::cost::Cost::from(5),
            _ => cost.clone().without_effect(2),
        };
        let (changed, both) = run(&other, &abi, &results);
        assert!(!changed.was_stored);
        let cost = changed.cost.as_ref().unwrap();
        assert!(cost.steps == 395 && cost.cycles > 644, "{name}: {cost:?}");
        // Both results are known now.
        assert_eq!(run(&other, &abi, &both).0, stored(&changed));
        assert_eq!(run(&machine, &abi, &both).0, stored(&first));
    }
    let mut other = abi.clone();
    other.stack_alignment *= 2;
    assert_eq!(run(&machine, &other, &results).0, first);
}

#[test]
fn what_failed_is_not_stored() {
    let (machine, abi) = rv32im();
    let measure = Measure::new(&machine, &abi).unwrap();
    let (file, output) = (linked(), printed());
    let (wrong, unknown) = (Ok(vec![]), Err("reason".to_owned()));
    let run = |steps, expected| measure.run(&file, Options::steps(steps), expected);
    let error = |run: Run| {
        assert!(!run.was_stored);
        run.cost.unwrap_err()
    };
    for _ in 0..2 {
        assert!(error(run(394, Some(&output))).contains("394"));
        assert!(error(run(395, Some(&wrong))).starts_with("wrong output"));
    }
    assert_eq!(run(395, Some(&output)), ran(395, 644));
    // The stored result does not hide that the output is wrong, or not known.
    assert!(error(run(395, Some(&wrong))).starts_with("wrong output"));
    assert_eq!(error(run(395, Some(&unknown))), "reason");
    assert_eq!(run(395, None), stored(&ran(395, 644)));
    let status = fs::read(Path::new(DATA).join("program.elf")).unwrap();
    let run = measure.run(&status, Options::steps(395), None);
    assert_eq!(error(run), "exit status 42");
}
