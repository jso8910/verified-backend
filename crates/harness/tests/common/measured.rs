//! What an optimization with a stand-in for LLVM measures. The linker of the stand-in takes one
//! of a few small programs, depending on the rules that the compiler had, and the simulator
//! really runs them.
use std::{fs, path::Path};

use harness::Measuring;
use model::TargetModel;
use programs::measure::{Arithmetic, Group, List, Program};
use toy_isas::{
    asm::{
        Arg::{To, Value as Number},
        Item::{self, Inst, Label},
        Toy,
    },
    toymin,
};

#[path = "compiler.rs"]
#[allow(dead_code)]
pub mod compiler;
#[path = "../../../sim/tests/sim/elf.rs"]
#[allow(dead_code)]
mod elf;
use compiler::{StandIn, machine_number};
use elf::{CODE, EXIT, Elf, Symbol};

/// How many instructions the program runs, how many follow that never run, and its status.
/// Three more end it.
pub fn program(runs: usize, others: usize, status: i64) -> Vec<u8> {
    marked(runs, others, status, &[])
}

/// The same with these marks, each at the instruction with this index.
pub fn marked(runs: usize, others: usize, status: i64, marks: &[(usize, &str)]) -> Vec<u8> {
    let nop = || Inst("NOP", &[]);
    let zero = [Number(13), Number(13), Number(13)];
    let set = [Number(1), Number(13), Number(status)];
    let exit = [Number(1), Number(EXIT.into()), Number(13)];
    let mut items: Vec<Item> = (0..runs).map(|_| nop()).collect();
    items.extend([Inst("XOR", &zero), Inst("ADDI", &set), Inst("SW", &exit)]);
    items.extend((0..others).map(|_| nop()));
    elf(&items, marks)
}

/// A program with a loop, which runs 2 instructions for each turn and 4 more. So it can run more
/// than there is room for. It has 6 instructions, and as many others as in [`program`].
#[allow(dead_code)] // Only the tests of `vb hidden-half` need it.
pub fn looping(turns: i64, others: usize) -> Vec<u8> {
    let zero = [Number(13), Number(13), Number(13)];
    let start = [Number(2), Number(13), Number(turns)];
    let count = [Number(2), Number(2), Number(-1)];
    let again = [Number(2), Number(13), To("loop")];
    let set = [Number(1), Number(13), Number(0)];
    let exit = [Number(1), Number(EXIT.into()), Number(13)];
    let mut items = vec![
        Inst("XOR", &zero),
        Inst("ADDI", &start),
        Label("loop"),
        Inst("ADDI", &count),
        Inst("BNE", &again),
        Inst("ADDI", &set),
        Inst("SW", &exit),
    ];
    items.extend((0..others).map(|_| Inst("NOP", &[])));
    elf(&items, &[])
}

/// A program that never ends.
#[allow(dead_code)] // Only the tests of `vb hidden-half` need it.
pub fn endless() -> Vec<u8> {
    elf(&[Label("start"), Inst("J", &[To("start")])], &[])
}

/// The file of these instructions, with these marks as in [`marked`]. A mark that starts with a
/// `$` is the whole name of another symbol.
fn elf(items: &[Item], marks: &[(usize, &str)]) -> Vec<u8> {
    let toy = Toy::new(toymin::machine());
    let mut abi = toymin::abi();
    abi.elf.machine = machine_number(abi.elf.machine);
    let mut elf = Elf::new(&toy, &abi, items);
    elf.symbols.extend(marks.iter().map(|(index, mark)| Symbol {
        name: match mark.starts_with('$') {
            true => mark.to_string(),
            false => format!("$rule:{mark}"),
        },
        address: CODE + 4 * *index as u32,
        // `.text` in the files of [`Elf`]. The labels have another number, which nobody reads.
        section: 3,
        global: false,
    }));
    elf.bytes()
}

/// The program with the accepted rules: 10 instructions and 4 that never run.
pub const RUNS: usize = 7;
pub const OTHERS: usize = 4;

/// Three programs, two of them in groups. The stand-in is in this folder too.
pub fn measuring(model: &TargetModel, folder: &Path) -> (StandIn, Measuring) {
    let stand_in = StandIn::new(model, &folder.join("stand-in"));
    stand_in.write("program", program(RUNS, OTHERS, 0));
    stand_in.write("output", "");
    fs::create_dir(stand_in.place.join("with")).unwrap();
    for (rule, runs, others, status) in [
        ("add_sub", RUNS - 5, OTHERS + 5, 0),
        ("sub_add", RUNS + 2, OTHERS, 0),
        ("double", RUNS - 1, OTHERS + 1, 0),
        ("smaller", RUNS, 0, 0),
        ("branch_same", RUNS - 3, OTHERS, 0),
    ] {
        stand_in.write(&format!("with/{rule}"), program(runs, others, status));
    }
    let source = folder.join("program.c");
    fs::write(&source, "int main(void) { return 0; }\n").unwrap();
    let program = |name: &str| Program {
        name: name.into(),
        files: vec![source.clone()],
        clang: vec![],
        linker: vec![],
        expected: Ok(vec![]),
        options: sim::Options::steps(1000),
    };
    let group = |name: &str, arithmetic| Group {
        name: format!("{name} group"),
        arithmetic,
        programs: vec![program(name)],
    };
    let list = List {
        groups: vec![
            group("first", Arithmetic::Integer),
            group("second", Arithmetic::FloatingPoint),
        ],
        others: vec![program("third")],
    };
    let compiler = stand_in.compiler.clone();
    let measuring = Measuring {
        compiler,
        list,
        left_out: vec!["fourth: too large".into()],
    };
    (stand_in, measuring)
}
