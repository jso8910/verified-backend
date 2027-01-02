//! Which marks the cycles belong to. The marks are written here, so this needs no compiler. Those
//! of the generated compiler are tested in crates/cli/tests/mc/marks.rs.
use std::{
    collections::{BTreeMap, HashMap},
    sync::{
        OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
};

use programs::measure::{Finished, Mark, Purpose, Time, Timed};
use sim::{Exit, Simulator};
use toy_isas::{asm::Toy, toymixed};

use super::*;

/// Where the code of [`linked`] is in memory and in the file.
pub const CODE: u32 = 0x10000;
const CODE_IN_FILE: usize = 0x1000;
/// The numbers of its sections.
pub const TEXT: u16 = 1;
const DATA_SECTION: u16 = 3;

/// The file with these local symbols, each with its section.
pub fn with_symbols(mut file: Vec<u8>, symbols: &[(u32, u16, &str)]) -> Vec<u8> {
    const SECTIONS: usize = 0x2220;
    const SYMBOLS: usize = SECTIONS + 40 * 5;
    const NAMES: usize = SECTIONS + 40 * 7;
    // Copies a section to the end of the file, with more behind it.
    let mut extend = |header: usize, more: &[u8]| {
        let number = |at: usize| u32::from_le_bytes(file[at..][..4].try_into().unwrap());
        let (from, size) = (number(header + 16) as usize, number(header + 20));
        file.resize(file.len().next_multiple_of(4), 0);
        let to = file.len() as u32;
        file.extend_from_within(from..from + size as usize);
        file.extend(more);
        put(&mut file, header + 16, &[to, size + more.len() as u32]);
        size
    };
    let names: String = symbols
        .iter()
        .map(|(.., name)| format!("{name}\0"))
        .collect();
    let mut name = extend(NAMES, names.as_bytes());
    let mut entries = vec![];
    for (address, section, text) in symbols {
        for word in [name, *address, 0, u32::from(*section) << 16] {
            entries.extend(word.to_le_bytes());
        }
        name += text.len() as u32 + 1;
    }
    extend(SYMBOLS, &entries);
    file
}

/// With marks in the code, at these distances from its start.
fn marked(file: Vec<u8>, marks: &[(u32, &str)]) -> Vec<u8> {
    let names: Vec<_> = marks
        .iter()
        .map(|(_, name)| format!("$rule:{name}"))
        .collect();
    let symbols = marks.iter().zip(&names);
    let symbols: Vec<_> = symbols
        .map(|((offset, _), name)| (CODE + offset, TEXT, &**name))
        .collect();
    with_symbols(file, &symbols)
}

/// Counts from 3 down to 0, and calculates a square each time.
pub fn squares() -> Vec<u8> {
    let mut file = linked();
    let code = [
        0x0030_0293, // li t0, 3
        0xfff2_8293, // addi t0, t0, -1
        0x0252_8333, // mul t1, t0, t0
        0xfe02_9ce3, // bnez t0, -8
        0x1000_07b7, // lui a5, 0x10000
        0x0007_a223, // sw zero, 4(a5)
        0x0000_0013, // nop
        0,           // no instruction
    ];
    put(&mut file, CODE_IN_FILE, &code);
    file
}

pub fn recording() -> Options {
    Options {
        records_executed: true,
        ..Options::steps(1000)
    }
}

/// Runs a file for RV32IM.
pub fn time_of(file: &[u8], options: Options) -> Result<Time, String> {
    let (machine, abi) = rv32im();
    let program = Simulator::new(&machine, &abi).unwrap().load(file).unwrap();
    Time::of(&program, file, &program.run_with(options).unwrap())
}

pub fn time(marks: &[(&str, u64)], unmarked: u64) -> Time {
    let marked: BTreeMap<_, _> = marks
        .iter()
        .map(|(n, c)| (n.parse().unwrap(), *c))
        .collect();
    Time {
        cycles: marked.values().sum::<u64>() + unmarked,
        marked,
        unmarked,
        uses: BTreeMap::new(),
        functions: BTreeMap::new(),
    }
}

/// The costs are those in docs/instruction-costs.md.
#[test]
fn each_mark_gets_the_cycles_of_its_instructions() {
    let marks = [
        (0, "constant"),
        (8, "mul"),
        (12, "branch"),
        (16, "constant"),
        (24, "never"),
    ];
    let found = time_of(&marked(squares(), &marks), recording()).unwrap();
    // The branch is taken twice. `addi` and `sw` have no mark.
    let marks = [
        ("constant", 1 + 1),
        ("mul", 3 * 3),
        ("branch", 3 + 3 + 1),
        ("never", 0),
    ];
    assert_eq!(found, time(&marks, 3 + 2));
    assert_eq!(found.cycles, 23);

    assert_eq!(time_of(&squares(), recording()), Ok(time(&[], 23)));
    // Other symbols are no marks.
    let other = with_symbols(squares(), &[(CODE, TEXT, "$x"), (CODE, TEXT, "rule:a")]);
    assert_eq!(time_of(&other, recording()), Ok(time(&[], 23)));
}

#[test]
fn a_mark_has_a_rule_purposes_and_rewrites() {
    let mark: Mark = "add:spill$twice$outer:copy$twice".parse().unwrap();
    assert_eq!(mark.rule, "add");
    assert_eq!(
        Vec::from_iter(&mark.purposes),
        [&Purpose::Copy, &Purpose::Spill]
    );
    assert_eq!(Vec::from_iter(&mark.rewrites), ["outer", "twice"]);
    for text in [
        "add",
        "add:copy:tied_copy:spill:saved_register:stack_pointer:long_jump$a$b",
    ] {
        assert_eq!(text.parse::<Mark>().unwrap().to_string(), text);
    }
    // Names can have dots, and can end like a purpose.
    let dotted: Mark = "add.copy:spill$mul.2.copy".parse().unwrap();
    assert_eq!(dotted.rule, "add.copy");
    assert_eq!(Vec::from_iter(&dotted.purposes), [&Purpose::Spill]);
    assert_eq!(Vec::from_iter(&dotted.rewrites), ["mul.2.copy"]);
    assert_eq!(dotted.to_string(), "add.copy:spill$mul.2.copy");
    for (text, error) in [
        ("", "the mark \"\" has an empty name"),
        ("$a", "the mark \"$a\" has an empty name"),
        ("add$", "the mark \"add$\" has an empty name"),
        ("add:$a", "the mark add:$a has an unknown part"),
        ("add:spil", "the mark add:spil has an unknown part"),
    ] {
        assert_eq!(text.parse::<Mark>().unwrap_err(), error);
    }
}

/// Also if it is there twice, and with another one around it.
#[test]
fn a_rewrite_gets_the_cycles_of_an_instruction_once() {
    let marks = [
        (0, "constant$inner"),
        (4, "add:copy"),
        (8, "mul$inner$outer$inner"),
        (12, "add"),
        (16, "constant$never"),
    ];
    let mut file = marked(squares(), &marks);
    // `bnez` goes to the next instruction, so everything runs once.
    put(&mut file, CODE_IN_FILE + 12, &[0x0002_9263]);
    let found = time_of(&file, recording()).unwrap();
    let sums = [("add", 1 + 3), ("constant", 1 + 1), ("mul", 3)];
    assert_eq!(found.rules(), BTreeMap::from(sums));
    assert_eq!(
        found.rules().values().sum::<u64>() + found.unmarked,
        found.cycles
    );
    let sums = [("inner", 1 + 3), ("never", 1), ("outer", 3)];
    assert_eq!(found.rewrites(), BTreeMap::from(sums));
}

#[test]
fn wrong_marks_are_errors() {
    let error = |file: &[u8]| time_of(file, recording()).unwrap_err();
    for (marks, expected) in [
        (
            vec![(4, "a"), (4, "b")],
            "the marks a and b are both at 0x10004",
        ),
        (
            vec![(4, "a"), (4, "a")],
            "the marks a and a are both at 0x10004",
        ),
        // Inside an instruction.
        (
            vec![(6, "a")],
            "the mark a at 0x10006: no instruction starts there",
        ),
        (
            vec![(28, "a")],
            "the mark a at 0x1001c: no instruction starts there",
        ),
        (
            vec![(0x9000, "a")],
            "the mark a at 0x19000: no instruction starts there",
        ),
        (vec![(4, "a:b")], "the mark a:b has an unknown part"),
    ] {
        assert_eq!(error(&marked(squares(), &marks)), expected);
    }
    // A number that is also an instruction, and a symbol without a section.
    for (address, section) in [(0x11000, DATA_SECTION), (CODE, 0)] {
        let mut file = squares();
        put(&mut file, 0x2000, &[0x0000_0013]);
        let file = with_symbols(file, &[(address, section, "$rule:a")]);
        assert_eq!(
            error(&file),
            format!("the mark a at {address:#x} is not in code")
        );
    }
    let unrecorded = time_of(&squares(), Options::steps(1000));
    assert_eq!(
        unrecorded.unwrap_err(),
        "the run did not record its instructions"
    );
}

/// The functions of a file are linked together, and each has its own numbers. These count
/// places, so it does not matter that the code at two of them never runs.
#[test]
fn uses_are_added_up_over_the_functions() {
    let file = with_symbols(
        marked(squares(), &[(8, "mul")]),
        &[
            (CODE, TEXT, "$uses:add:2"),
            (CODE, TEXT, "$uses:mul.2.copy:1"),
            (CODE + 24, TEXT, "$uses:add:3"),
            // The same function again, from another file.
            (CODE + 28, TEXT, "$uses:add:3"),
        ],
    );
    let found = time_of(&file, recording()).unwrap();
    let uses = [("add", 8), ("mul.2.copy", 1)];
    let uses = uses.map(|(name, count)| (name.to_owned(), count));
    assert_eq!(found.uses, BTreeMap::from(uses));
    // They are no marks.
    let without = time(&[("mul", 9)], 14);
    assert_eq!(
        found,
        Time {
            uses: found.uses.clone(),
            ..without
        }
    );
}

#[test]
fn wrong_numbers_of_uses_are_errors() {
    for text in [
        "",
        "add",
        "add:",
        ":1",
        "add:0",
        "add:-1",
        "add:+1",
        "add:01",
        "add:1:2",
        "add:x",
        "add:4294967296",
    ] {
        let name = format!("$uses:{text}");
        let file = with_symbols(squares(), &[(CODE, TEXT, &name)]);
        let error = format!("the number of uses {text:?} is wrong");
        assert_eq!(time_of(&file, recording()), Err(error));
    }
    let file = with_symbols(squares(), &[(CODE, 0, "$uses:add:1")]);
    let error = "the mark add:1 at 0x10000 is not in code";
    assert_eq!(time_of(&file, recording()), Err(error.into()));
}

/// The last four bytes of `movi32` can look like another instruction.
#[test]
fn a_mark_inside_a_long_instruction_is_an_error() {
    let (toy, abi) = (Toy::new(toymixed::machine()), toymixed::abi());
    let inner = toy.encode("CADD", &[5, 6]);
    assert_eq!(inner.len(), 2);
    let number = u16::from_le_bytes([inner[0], inner[1]]);
    let code = toy.encode("MOVI32", &[5, number.into()]);
    assert_eq!((code.len(), &code[2..4]), (6, &*inner));
    let mut file = squares();
    file[CODE_IN_FILE..][..6].copy_from_slice(&code);
    file[CODE_IN_FILE + 6..][..2].copy_from_slice(&inner);
    // The ELF machine.
    file[18..20].copy_from_slice(&abi.elf.machine.to_le_bytes());

    let simulator = Simulator::new(toy.machine, &abi).unwrap();
    let time_of = |marks: &[_], ran: &[u32]| {
        let file = marked(file.clone(), marks);
        let executed = ran.iter().map(|offset| (CODE + offset, 1));
        let exit = Exit {
            status: 0,
            output: vec![],
            steps: 2,
            cycles: 2,
            executed: Some(executed.collect::<HashMap<_, _>>()),
        };
        Time::of(&simulator.load(&file).unwrap(), &file, &exit)
    };
    assert_eq!(time_of(&[(6, "a")], &[0, 6]), Ok(time(&[("a", 1)], 1)));
    let inside = |other| {
        Err(format!(
            "the mark a at 0x10002 is inside {other} at 0x10000"
        ))
    };
    assert_eq!(time_of(&[(2, "a")], &[0, 6]), inside("the instruction"));
    assert_eq!(time_of(&[(0, "b"), (2, "a")], &[]), inside("the mark b"));
}

/// Two sets of rules that make these files at `-O2`. The second one is the one with marks.
fn sets(place: &Place, files: &[(&str, Vec<u8>, Vec<u8>)]) -> [Rules; 2] {
    ["normal", "marked"].map(|name| {
        let rules = place.rules(name, &[], (10, 100));
        let folder = place.0.join(name).join("made").join(LEVELS[0]);
        fs::create_dir_all(&folder).unwrap();
        for (program, normal, marked) in files {
            let file = if name == "normal" { normal } else { marked };
            fs::write(folder.join(program), file).unwrap();
        }
        rules
    })
}

/// In the order of the list, each with its group.
#[test]
fn each_program_has_its_time() {
    let place = Place::new("times");
    let list = List {
        groups: vec![
            group("first", Arithmetic::Integer, &["a", "wrong"]),
            group("second", Arithmetic::FloatingPoint, &["b"]),
        ],
        others: vec![
            program("c"),
            program("missing"),
            Program {
                expected: Ok(b"text".to_vec()),
                ..program("output")
            },
            Program {
                options: Options {
                    max_time: Duration::ZERO,
                    ..Options::steps(1000)
                },
                ..program("slow")
            },
        ],
    };
    let mut wrong = squares();
    // `sw a5, 4(a5)`, so the exit status is not 0.
    put(&mut wrong, CODE_IN_FILE + 20, &[0x00f7_a223]);
    let short = || invented((10, 100));
    let [rules, with_marks] = sets(
        &place,
        &[
            ("a", squares(), marked(squares(), &[(8, "mul")])),
            ("wrong", wrong.clone(), marked(wrong, &[(8, "mul")])),
            ("b", short(), marked(short(), &[(0, "nop"), (4, "nop")])),
            ("c", short(), short()),
            ("output", short(), short()),
            ("slow", short(), short()),
        ],
    );
    let (machine, abi) = rv32im();
    let measure = Measure::new(&machine, &abi).unwrap();
    let results = place.0.join("results.txt");
    let (measure, _) = measure.with_file(&results).unwrap();
    let measure = measure.saving_every(Duration::ZERO);
    let mut times = measure
        .times(&list, &rules, &with_marks, &Finished::default(), || false)
        .unwrap()
        .unwrap()
        .into_iter();
    let mut next = || times.next().unwrap();
    let good = |group, time| Timed {
        group,
        time: Ok(time),
    };
    let failed = |timed: Timed, group, problem, text: &str| {
        let failure = timed.time.unwrap_err();
        assert_eq!((timed.group, failure.problem), (group, problem));
        assert!(failure.text.starts_with(text), "{}", failure.text);
    };
    assert_eq!(next(), good(Some(0), time(&[("mul", 9)], 14)));
    failed(
        next(),
        Some(0),
        Problem::WrongResult,
        "wrong at -O2: exit status ",
    );
    assert_eq!(next(), good(Some(1), time(&[("nop", 2)], 8)));
    assert_eq!(next(), good(None, time(&[], 10)));
    failed(next(), None, Problem::NotBuilt, "missing at -O2: Clang: ");
    let problem = Problem::WrongResult;
    failed(next(), None, problem, "output at -O2: wrong output: ");
    failed(
        next(),
        None,
        problem,
        "slow at -O2: the program needs too much time",
    );
    assert!(times.next().is_none());

    assert_eq!(measure.results(), Results::default());
    assert!(!results.exists());

    let twice = List {
        groups: vec![list.groups[0].clone(), list.groups[0].clone()],
        others: vec![],
    };
    let times = measure.times(&twice, &rules, &with_marks, &Finished::default(), || false);
    assert!(times.is_err());

    // Whoever stops it gets no part of the numbers, also if only the last program is missing.
    let asked = AtomicUsize::new(0);
    for enough in [0, 1, 5] {
        asked.store(0, Ordering::Relaxed);
        let is_stopped = || asked.fetch_add(1, Ordering::Relaxed) >= enough;
        let times = measure.times(&list, &rules, &with_marks, &Finished::default(), is_stopped);
        assert_eq!(times, Ok(None));
    }
}

/// The times of two programs that are the same. They fail if their files are made `wrong`.
fn twins(
    (place, finished): (&Place, &Finished),
    are_wrong: [bool; 2],
    is_stopped: impl Fn() -> bool + Sync,
) -> Option<[bool; 2]> {
    let list = List {
        groups: vec![group("first", Arithmetic::Integer, &["a", "b"])],
        others: vec![],
    };
    let made = |is_wrong| {
        let mut file = squares();
        if is_wrong {
            // `sw a5, 4(a5)`, so the exit status is not 0.
            put(&mut file, CODE_IN_FILE + 20, &[0x00f7_a223]);
        }
        (file.clone(), marked(file, &[(8, "mul")]))
    };
    let [a, b] = are_wrong.map(made);
    let [rules, with_marks] = sets(place, &[("a", a.0, a.1), ("b", b.0, b.1)]);
    let times = with(|measure| measure.times(&list, &rules, &with_marks, finished, is_stopped));
    times.unwrap().map(|times| {
        let works = times.iter().map(|timed| match &timed.time {
            Ok(found) => *found == time(&[("mul", 9)], 14),
            Err(_) => false,
        });
        works.collect::<Vec<_>>().try_into().unwrap()
    })
}

#[test]
fn only_programs_that_did_not_work_run_again() {
    let place = Place::new("again");
    let finished = Finished::default();
    let all = (&place, &finished);
    assert_eq!(twins(all, [false, true], || false), Some([true, false]));
    // The new file of `a` does not run.
    assert_eq!(twins(all, [true, false], || false), Some([true, true]));
    // Nothing is missing, so there is nothing to stop.
    assert_eq!(twins(all, [true, true], || true), Some([true, true]));
    let none = Finished::default();
    assert_eq!(twins((&place, &none), [true, false], || true), None);
    assert_eq!(
        twins((&place, &none), [true, false], || false),
        Some([false, true])
    );
}

#[test]
fn a_stop_keeps_the_programs_that_have_finished() {
    let place = Place::new("kept");
    let finished = Finished::default();
    // The first thread that asks waits until another one has asked, and only that one stops.
    let (first, others) = (OnceLock::new(), AtomicUsize::new(0));
    let is_stopped = || {
        let this = thread::current().id();
        if *first.get_or_init(|| this) != this {
            others.fetch_add(1, Ordering::Relaxed);
            return true;
        }
        while others.load(Ordering::Relaxed) == 0 {
            thread::yield_now();
        }
        false
    };
    let all = (&place, &finished);
    assert_eq!(twins(all, [false, false], is_stopped), None);
    let mut kept = twins(all, [true, true], || false).unwrap();
    kept.sort();
    assert_eq!(kept, [false, true]);
}

/// Everything that is loaded counts, also if this run does not need it.
#[test]
fn marks_that_change_the_program_are_errors() {
    /// The third program header: `.data` and `.bss`.
    const SEGMENT: usize = 52 + 2 * 32;
    let changes: [(&str, usize, u32); 6] = [
        ("code", CODE_IN_FILE + 24, 0x0010_0013),
        ("data", 0x2000, 1),
        ("address", SEGMENT + 8, 0x12000),
        ("size", SEGMENT + 20, 0x18),
        ("flags", SEGMENT + 24, 4),
        ("entry", 24, CODE + 4),
    ];
    let place = Place::new("changed");
    let list = List {
        groups: vec![],
        others: vec![program("p")],
    };
    let times = |file: Vec<u8>, marks: &[_]| {
        let [rules, with_marks] = sets(&place, &[("p", squares(), marked(file, marks))]);
        with(|measure| measure.times(&list, &rules, &with_marks, &Finished::default(), || false))
    };
    let good = times(squares(), &[(0, "a")]).unwrap().unwrap();
    assert!(good[0].time.is_ok());
    for (what, at, word) in changes {
        let mut file = squares();
        assert_ne!(file[at..][..4], word.to_le_bytes(), "{what}");
        put(&mut file, at, &[word]);
        let error = times(file, &[(0, "a")]).unwrap_err();
        assert_eq!(error, "p at -O2: the marks change the program", "{what}");
    }
    let error = times(squares(), &[(2, "a")]).unwrap_err();
    assert_eq!(
        error,
        "p at -O2: the mark a at 0x10002: no instruction starts there"
    );
}
