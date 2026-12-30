//! How large the last factor of ARM's multiplications is in real programs.
//!
//! ```sh
//! cargo run --release -p sim --example arm_factors -- PROGRAM.elf...
//! ```
//!
//! For each program and each of the six multiplications, it prints how often the
//! multiplication ran and the average m, which is what the size of the factor adds
//! to the cost. ARM's table of costs needs the average of the programs that count.
//! `docs/instruction-costs.md` says how to get the programs, and which ones count.
use std::{env, error::Error, fs, thread};

use isa_spec::{
    cost::{Cost, CostTable, cycles},
    instruction_semantics::{Expr, and_expr, bool_const, field_is, select},
};
use sim::Program;

const LIMIT: u64 = 500_000_000;

/// The name, the row in the table of costs, and the fields that tell it from the
/// others in the row.
const MULTIPLICATIONS: [(&str, &str, &[(&str, u128)]); 6] = [
    ("mul", "multiply_ops_mul", &[("do_mul_accum", 0)]),
    ("mla", "multiply_ops_mul", &[("do_mul_accum", 1)]),
    (
        "umull",
        "multiply_ops_mull",
        &[("is_unsigned_mul", 0), ("do_mul_accum", 0)],
    ),
    (
        "umlal",
        "multiply_ops_mull",
        &[("is_unsigned_mul", 0), ("do_mul_accum", 1)],
    ),
    (
        "smull",
        "multiply_ops_mull",
        &[("is_unsigned_mul", 1), ("do_mul_accum", 0)],
    ),
    (
        "smlal",
        "multiply_ops_mull",
        &[("is_unsigned_mul", 1), ("do_mul_accum", 1)],
    ),
];

/// The table in which only one multiplication costs something, and only if its
/// condition is true: 1, or its m.
fn only(table: &CostTable, row: &str, fields: &[(&str, u128)], counts_m: bool) -> CostTable {
    let is_it = || {
        let fields = fields.iter().map(|(name, value)| field_is(name, *value, 1));
        fields.fold(bool_const(true), and_expr)
    };
    let if_it = |then: Expr| select(is_it(), then, cycles(0));
    let rows = table.rows.iter().map(|(names, cost)| {
        let cost = match (names.iter().any(|name| name == row), &cost.varying) {
            (false, _) => cycles(0).into(),
            (true, None) => panic!("the cost of {row} does not depend on a factor"),
            (true, Some(varying)) if counts_m => {
                Cost::from(cycles(0)).varying(if_it(varying.cycles.clone()), cycles(0))
            }
            (true, Some(_)) => if_it(cycles(1)).into(),
        };
        (names.clone(), cost.without_effect(0))
    });
    CostTable {
        processor: table.processor.clone(),
        rows: rows.collect(),
    }
}

/// How often each multiplication ran in a program, and the sum of its m.
fn measure(path: &str) -> Result<Vec<(u64, u64)>, String> {
    let file = fs::read(path).map_err(|error| error.to_string())?;
    let mut abi = isa_arm::abi::aapcs32();
    // The generated target has a number of its own.
    let number = file.get(18..20).ok_or("no ELF file")?;
    abi.elf.machine = u16::from_le_bytes([number[0], number[1]]);
    let run = |row: &str, fields: &[(&str, u128)], counts_m| {
        let mut machine = isa_arm::machine();
        machine.costs = vec![only(&machine.costs[0], row, fields, counts_m)];
        let exit = Program::load(&machine, &abi, &file)?.run(LIMIT);
        let exit = exit.map_err(|failure| failure.to_string())?;
        match exit.status {
            0 => Ok(exit.cycles),
            status => Err(format!("exit status {status}")),
        }
    };
    let measured = MULTIPLICATIONS.iter().map(|(_, row, fields)| {
        Ok(match run(row, fields, false)? {
            0 => (0, 0),
            count => (count, run(row, fields, true)?),
        })
    });
    measured.collect()
}

fn text((count, sum): (u64, u64)) -> String {
    match count {
        0 => "-".into(),
        _ => format!("{:.3} ({count})", sum as f64 / count as f64),
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let paths = Vec::from_iter(env::args().skip(1));
    if paths.is_empty() {
        return Err("which programs?".into());
    }
    let names = MULTIPLICATIONS.map(|(name, ..)| name);
    println!("program\t{}", names.join("\t"));
    let mut programs = vec![];
    for paths in paths.chunks(4) {
        let found = thread::scope(|scope| {
            let threads = paths.iter().map(|path| scope.spawn(|| measure(path)));
            let threads = Vec::from_iter(threads);
            Vec::from_iter(
                threads
                    .into_iter()
                    .map(|thread| thread.join().expect("no panic")),
            )
        });
        for (path, found) in paths.iter().zip(found) {
            let found = found.map_err(|error| format!("{path}: {error}"))?;
            println!(
                "{path}\t{}",
                found
                    .iter()
                    .copied()
                    .map(text)
                    .collect::<Vec<_>>()
                    .join("\t")
            );
            programs.push(found);
        }
    }
    let each = |average: &dyn Fn(Vec<(u64, u64)>) -> String| {
        let columns = (0..names.len()).map(|index| {
            average(
                programs
                    .iter()
                    .map(|program| program[index])
                    .filter(|(n, _)| *n > 0)
                    .collect(),
            )
        });
        Vec::from_iter(columns).join("\t")
    };
    let together = |all: Vec<(u64, u64)>| {
        text(
            all.iter()
                .fold((0, 0), |(n, m), one| (n + one.0, m + one.1)),
        )
    };
    let equally = |all: Vec<(u64, u64)>| match all.len() {
        0 => "-".into(),
        programs => {
            let averages = all.iter().map(|(count, sum)| *sum as f64 / *count as f64);
            format!(
                "{:.3} ({programs} programs)",
                averages.sum::<f64>() / programs as f64
            )
        }
    };
    println!("every multiplication counts the same\t{}", each(&together));
    println!("every program counts the same\t{}", each(&equally));
    Ok(())
}
