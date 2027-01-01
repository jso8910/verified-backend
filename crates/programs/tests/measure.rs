//! Measuring programs, without LLVM. No benchmark program is used here: the linked program
//! of the simulator's tests, and invented ones made from it.
use std::{
    fs,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    time::Duration,
};

use isa_abi::Abi;
use isa_spec::machine::Machine;
use programs::{
    Arithmetic, Tools,
    measure::{
        Changed, Comparison, Cost, Group, LEVELS, List, Measure, Problem, Program, Ratios, Results,
        Rules, Run, SAVE_EVERY, Totals,
    },
    unseen,
};
use sim::Options;

#[path = "measure/time.rs"]
mod time;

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
    // A run without interrupts must not hide a mistake that only shows with them, and one
    // that records nothing cannot say which instructions ran.
    let usual = Options::steps(10_000);
    for options in [
        Options {
            has_interrupts: true,
            ..usual
        },
        Options {
            records_executed: true,
            ..usual
        },
    ] {
        let run = || measure.run(&file, options, Some(&output));
        let first = run();
        assert!(!first.was_stored, "{options:?}");
        assert_eq!(run(), stored(&first));
    }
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
        run.cost.unwrap_err().text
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

/// Cycles and bytes of a program at each level.
type Numbers = [(u64, u32); 2];

/// A linked program with exactly these cycles and bytes: nothing, again and again, and then
/// the end.
fn invented((cycles, bytes): (u64, u32)) -> Vec<u8> {
    /// Where the code is in the file, and the size of the section `.text`.
    const CODE: usize = 0x1000;
    const SIZE: usize = 8736 + 40 + 20;
    let mut file = linked();
    assert_eq!(file[SIZE..][..4], 0x250_u32.to_le_bytes());
    assert!(bytes <= 0x250);
    // `lui a5, 0x10000` needs a cycle and `sw zero, 4(a5)` two.
    let mut code = vec![0x0000_0013; usize::try_from(cycles).unwrap() - 3];
    code.extend([0x1000_07b7, 0x0007_a223]);
    assert!(4 * code.len() <= 0x250);
    put(&mut file, CODE, &code);
    put(&mut file, SIZE, &[bytes]);
    file
}

/// A folder with stand-ins for LLVM.
struct Place(PathBuf);

impl Place {
    fn new(name: &str) -> Self {
        let place = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        let _ = fs::remove_dir_all(&place);
        fs::create_dir_all(place.join("bin")).unwrap();
        for tool in ["clang", "ld.lld"] {
            let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/stand-ins/measure.sh");
            symlink(script, place.join("bin").join(tool)).unwrap();
        }
        Self(place)
    }

    /// A set of rules, with what it makes of each C file. `library` is what it makes of the
    /// only function that programs can call.
    fn rules(&self, name: &str, made: &[(&str, Numbers)], library: (u64, u32)) -> Rules {
        let folder = self.0.join(name);
        for (program, numbers) in made {
            for (level, numbers) in LEVELS.iter().zip(numbers) {
                let folder = folder.join("made").join(level);
                fs::create_dir_all(&folder).unwrap();
                fs::write(folder.join(program), invented(*numbers)).unwrap();
            }
        }
        let files = folder.join("files");
        let tools = Tools::new(self.0.join("bin"), "none".to_owned(), files).unwrap();
        let object = tools.path("function.o");
        fs::write(&object, invented(library)).unwrap();
        Rules {
            tools,
            options: vec![format!("-rules={}", folder.join("made").display())],
            library: vec![object],
        }
    }
}

/// It prints nothing.
fn program(name: &str) -> Program {
    Program {
        name: name.to_owned(),
        files: vec![format!("{name}.c").into()],
        clang: vec![],
        linker: vec![],
        expected: Ok(vec![]),
        options: Options::steps(1000),
    }
}

fn group(name: &str, arithmetic: Arithmetic, programs: &[&str]) -> Group {
    Group {
        name: name.to_owned(),
        arithmetic,
        programs: programs.iter().map(|name| program(name)).collect(),
    }
}

/// Groups of different sizes, and a program without a group.
fn list() -> List {
    List {
        groups: vec![
            group("float", Arithmetic::FloatingPoint, &["f1", "f2", "f3"]),
            group("pair", Arithmetic::Integer, &["p1", "p2"]),
            group("single", Arithmetic::Integer, &["s"]),
        ],
        others: vec![program("other")],
    }
}

const OLD: [(&str, Numbers); 7] = [
    ("f1", [(10, 100), (10, 100)]),
    ("f2", [(10, 100), (10, 100)]),
    ("f3", [(10, 100), (11, 100)]),
    ("p1", [(10, 100), (10, 100)]),
    ("p2", [(20, 100), (20, 100)]),
    ("s", [(80, 100), (80, 400)]),
    ("other", [(10, 100), (10, 100)]),
];
const NEW: [(&str, Numbers); 7] = [
    ("f1", [(10, 100), (10, 100)]),
    ("f2", [(10, 100), (10, 100)]),
    ("f3", [(80, 100), (11, 100)]),
    ("p1", [(40, 100), (10, 200)]),
    ("p2", [(20, 200), (20, 50)]),
    ("s", [(10, 100), (80, 100)]),
    ("other", [(100, 100), (10, 100)]),
];

fn with<R>(use_it: impl FnOnce(&Measure) -> R) -> R {
    let (machine, abi) = rv32im();
    use_it(&Measure::new(&machine, &abi).unwrap())
}

fn compare(list: &List, old: &Rules, new: &Rules) -> Comparison {
    with(|measure| measure.compare(list, old, new, vec![]).unwrap())
}

fn is_near(found: Option<Ratios>, cycles: f64, size: f64) {
    let found = found.unwrap();
    let is_near = |a: f64, b: f64| (a - b).abs() < 1e-12;
    let both = is_near(found.cycles, cycles) && is_near(found.size, size);
    assert!(both, "{found:?} instead of {cycles} and {size}");
}

#[test]
fn a_changed_library_function_runs_again() {
    let place = Place::new("library");
    let made = [("p", [(10, 100), (10, 100)])];
    let rules =
        [("old", 20), ("new", 30)].map(|(name, cycles)| place.rules(name, &made, (cycles, 100)));
    let mut list = List::default();
    list.others = vec![program("p")];
    assert_eq!(
        compare(&list, &rules[0], &rules[1]).changed_together.files,
        0
    );
    list.others[0].linker = vec!["--from-library".to_owned()];
    let compared = compare(&list, &rules[0], &rules[1]);
    let program = &compared.programs[0];
    for level in [0, 1] {
        is_near(program.ratios(level), 1.5, 1.0);
        assert!(
            program.new[level]
                .as_ref()
                .unwrap()
                .run
                .cost
                .as_ref()
                .unwrap()
                .cycles
                == 30
        );
        assert_eq!(
            compared.changed[level],
            Changed {
                files: 1,
                compared: 1,
                groups: 0
            }
        );
    }
    // The program's own objects are the same.
    let object = |rules: &Rules| fs::read(rules.tools.path("0-O2-0-p.o")).unwrap();
    assert_eq!(object(&rules[0]), object(&rules[1]));
}

/// All numbers are calculated by hand.
#[test]
fn groups_count_once_in_the_means() {
    let place = Place::new("means");
    let (old, new) = (
        place.rules("old", &OLD, (10, 100)),
        place.rules("new", &NEW, (10, 100)),
    );
    let compared = compare(&list(), &old, &new);
    assert_eq!(compared.failures, [] as [String; 0]);
    let [float, pair, single] = &compared.groups[..] else {
        panic!("{:?}", compared.groups)
    };
    // The cube root of 1 * 1 * 8. An arithmetic mean would be 10 / 3.
    is_near(float.levels[0], 2.0, 1.0);
    is_near(float.levels[1], 1.0, 1.0);
    // The square roots of 4 * 1, of 1 * 2, and of 2 * 1/2.
    is_near(pair.levels[0], 2.0, 2_f64.sqrt());
    is_near(pair.levels[1], 1.0, 1.0);
    is_near(single.levels[0], 0.125, 1.0);
    is_near(single.levels[1], 1.0, 0.25);
    // Over the programs, all would be the sixth root of 4 for the cycles. `other` is ten
    // times as slow, and does not count.
    let [speed, size] = compared
        .totals
        .each_ref()
        .map(|totals| totals.as_ref().unwrap());
    is_near(speed.integer, 0.5, 2_f64.powf(0.25));
    is_near(speed.floating_point, 2.0, 1.0);
    is_near(speed.all, 0.5_f64.cbrt(), 2_f64.powf(1.0 / 6.0));
    is_near(size.integer, 1.0, 0.5);
    is_near(size.floating_point, 1.0, 1.0);
    is_near(size.all, 1.0, 0.25_f64.cbrt());
    is_near(compared.programs[6].ratios(0), 10.0, 1.0);

    // How many files change.
    assert_eq!(
        compared.changed[0],
        Changed {
            files: 5,
            compared: 7,
            groups: 3
        }
    );
    assert_eq!(
        compared.changed[1],
        Changed {
            files: 3,
            compared: 7,
            groups: 2
        }
    );
    assert_eq!(
        compared.changed_together,
        Changed {
            files: 8,
            compared: 14,
            groups: 3
        }
    );
    assert_eq!(compared.ran + compared.stored, 28);

    let report = compared.to_string();
    let lines: Vec<_> = report.lines().collect();
    let columns = |line: usize| lines[line].split_whitespace().collect::<Vec<_>>();
    assert_eq!(columns(2)[..4], ["0.5000", "0.5000", "1.0000", "1.1892"]);
    assert!(lines[2].contains("integer") && lines[3].contains("floating"));
    assert_eq!(columns(4)[..4], ["0.7937", "0.6300", "1.0000", "1.1225"]);
    for program in &compared.programs {
        assert!(report.contains(&format!(" {}", program.name)), "{report}");
    }
    assert!(report.contains("10.0000"), "{report}");
    assert!(report.contains("-O2: 5 of 7, in 3 of 3 groups"), "{report}");
}

#[test]
fn a_kind_without_groups_has_no_mean() {
    let place = Place::new("kinds");
    let (old, new) = (
        place.rules("old", &OLD, (10, 100)),
        place.rules("new", &NEW, (10, 100)),
    );
    let mut list = list();
    list.groups.remove(0);
    let compared = compare(&list, &old, &new);
    let totals = compared.totals[0].as_ref().unwrap();
    assert_eq!(totals.floating_point, None);
    assert_eq!(totals.integer, totals.all);
    let none = Totals {
        integer: None,
        floating_point: None,
        all: None,
    };
    list.groups.clear();
    assert_eq!(
        compare(&list, &old, &new).totals,
        [Some(none.clone()), Some(none)]
    );

    list.groups.push(group("empty", Arithmetic::Integer, &[]));
    let error = |list: &List| with(|m| m.compare(list, &old, &new, vec![]).unwrap_err());
    assert_eq!(error(&list), "the group empty has no programs");
    list.groups = vec![group("same", Arithmetic::Integer, &["s"]); 2];
    assert_eq!(error(&list), "there are two groups same");
}

/// For more than two compilers: a program counts only if it has all results in all of them.
#[test]
fn only_programs_with_all_results_stay() {
    let place = Place::new("only-with-results");
    let (old, new) = (
        place.rules("old", &OLD, (10, 100)),
        place.rules("new", &NEW, (10, 100)),
    );
    // At one level each: `s` fails with the old rules, and `p1` with the new ones.
    let mut limited = list();
    limited.groups[2].programs[0].options = Options::steps(60);
    fs::write(place.0.join("old/made/-Os/s"), invented((10, 400))).unwrap();
    fs::write(place.0.join("new/made/-Os/s"), invented((10, 100))).unwrap();
    fs::write(place.0.join("new/made/-Os/p1"), "").unwrap();
    let all = with(|measure| [&old, &new].map(|rules| measure.measure(&limited, rules).unwrap()));
    let (counted, only) = limited.only_with_results(&all).unwrap();
    let names = |list: &List| {
        let groups = list.groups.iter().map(|group| {
            let programs = group.programs.iter().map(|program| program.name.clone());
            (group.name.clone(), programs.collect::<Vec<_>>())
        });
        groups.collect::<Vec<_>>()
    };
    let mut expected = names(&limited);
    expected.pop();
    expected[1].1.remove(0);
    assert_eq!(names(&counted), expected);
    assert_eq!(counted.others.len(), 1);
    // The numbers still belong to the right programs.
    let compared = Comparison::of(&counted, &only[0], &only[1], vec![]).unwrap();
    assert!(compared.failures.is_empty() && compared.totals.iter().all(Option::is_some));
    let p2 = compared
        .programs
        .iter()
        .find(|program| program.name == "p2");
    is_near(p2.unwrap().ratios(0), 1.0, 2.0);
    let error = "the measurements have other programs than the list";
    assert_eq!(counted.only_with_results(&all).unwrap_err(), error);

    // One group by its name, and nothing else.
    let (pair, only) = limited.only_groups(&["pair".into()], &all).unwrap();
    assert_eq!(names(&pair), names(&limited)[1..2]);
    assert!(pair.others.is_empty());
    let outcomes = [0, 1].map(|set| only[set].outcomes() == &all[set].outcomes()[3..5]);
    assert_eq!(outcomes, [true; 2]);
    assert!(Comparison::of(&pair, &only[0], &only[1], vec![]).is_ok());
    assert_eq!(counted.only_groups(&[], &all).unwrap_err(), error);
}

/// Each failure is named, and no mean leaves out a program without a word.
#[test]
fn failures_come_first_and_leave_no_mean() {
    let place = Place::new("failures");
    let (old, new) = (
        place.rules("old", &OLD, (10, 100)),
        place.rules("new", &NEW, (10, 100)),
    );
    // At -O2, `s` has more steps with the old rules only.
    let mut limited = list();
    limited.groups[2].programs[0].options = Options::steps(60);
    fs::write(place.0.join("old/made/-Os/s"), invented((10, 400))).unwrap();
    fs::write(place.0.join("new/made/-Os/s"), invented((10, 100))).unwrap();
    let compared = compare(&limited, &old, &new);
    let [failure] = &compared.failures[..] else {
        panic!("{:?}", compared.failures)
    };
    assert!(
        failure.starts_with("with the old rules, s at -O2: "),
        "{failure}"
    );
    let levels = |index: usize| compared.groups[index].levels.map(|level| level.is_some());
    assert_eq!([0, 1, 2].map(levels), [[true; 2], [true; 2], [false, true]]);
    assert!(compared.totals[0].is_none() && compared.totals[1].is_some());
    // Its linked files are still compared.
    assert_eq!(compared.changed[0].compared, 7);
    let report = compared.to_string();
    assert!(
        report.starts_with(&format!("FAILED:\n- {failure}\n")),
        "{report}"
    );
    assert!(report.contains("There is no total at -O2"), "{report}");
    assert!(!report.contains("There is no total at -Os"), "{report}");

    // One mistake for each reason, in the first program of `pair`, or in the one without a
    // group, which leaves no total either.
    let change: [(&str, fn(&mut Program)); 4] = [
        ("Clang: ", |program| program.clang.push("-fail".to_owned())),
        ("linker: ", |program| {
            program.linker.push("-fail".to_owned())
        }),
        ("wrong output", |program| {
            program.expected = Ok(b"text".to_vec())
        }),
        ("reason", |program| {
            program.expected = Err("reason".to_owned())
        }),
    ];
    for (reason, change) in change {
        for has_group in [true, false] {
            let mut list = list();
            let (name, program) = match has_group {
                true => ("p1", &mut list.groups[1].programs[0]),
                false => ("other", &mut list.others[0]),
            };
            change(program);
            let compared = compare(&list, &old, &new);
            let starts = ["old", "new"].map(|rules| {
                LEVELS.map(|level| format!("with the {rules} rules, {name} at {level}: {reason}"))
            });
            let starts = starts.as_flattened();
            assert_eq!(compared.failures.len(), 4, "{:?}", compared.failures);
            for (failure, start) in compared.failures.iter().zip(starts) {
                assert!(failure.starts_with(start), "{failure}");
            }
            assert_eq!(compared.totals, [None, None]);
            assert_eq!(compared.groups[1].levels == [None, None], has_group);
            assert!(compared.groups[2].levels.iter().all(Option::is_some));
        }
    }
}

/// Only [`Problem::Stopped`] can be another time.
#[test]
fn each_failure_has_its_kind() {
    let place = Place::new("problems");
    let rules = place.rules("old", &OLD, (10, 100));
    let change: [(Problem, fn(&mut Program)); 6] = [
        (Problem::NotBuilt, |p| p.clang.push("-fail".into())),
        (Problem::NotLinked, |p| p.linker.push("-fail".into())),
        (Problem::Stopped, |p| p.linker.push("-killed".into())),
        (Problem::TooLong, |p| p.options = Options::steps(5)),
        (Problem::WrongResult, |p| p.expected = Ok(b"text".to_vec())),
        (Problem::NoNumbers, |p| p.expected = Err("reason".into())),
    ];
    for (problem, change) in change {
        let mut list = list();
        change(&mut list.others[0]);
        let measured = with(|measure| measure.measure(&list, &rules).unwrap());
        let failures: Vec<_> = measured.failures().collect();
        assert_eq!(failures.len(), 2, "{failures:?}");
        assert!(
            failures.iter().all(|(_, _, f)| f.problem == problem),
            "{failures:?}"
        );
        let name = &*list.others[0].name;
        let places = failures
            .iter()
            .map(|(program, level, _)| (*program, *level));
        assert!(places.eq(LEVELS.map(|level| (name, level))));
    }
}

/// The accepted rules are measured once for many submissions.
#[test]
fn a_set_of_rules_is_measured_once() {
    let place = Place::new("once");
    let (old, new) = (
        place.rules("old", &OLD, (10, 100)),
        place.rules("new", &NEW, (10, 100)),
    );
    let together = compare(&list(), &old, &new);
    with(|measure| {
        let of = |rules| measure.measure(&list(), rules).unwrap();
        let measured = of(&old).stored();
        // Nothing makes these files again.
        fs::remove_dir_all(place.0.join("old")).unwrap();
        let compared = Comparison::of(&list(), &measured, &of(&new), vec![]).unwrap();
        assert_eq!(compared.totals, together.totals);
        assert_eq!(compared.changed, together.changed);
        assert!(compared.stored >= 14 && compared.ran <= 14);

        let mut other = list();
        other.groups[0].programs[0].name = "g1".into();
        assert!(Comparison::of(&other, &measured, &measured, vec![]).is_err());
        other = list();
        other.groups.swap(0, 1);
        assert!(Comparison::of(&other, &measured, &measured, vec![]).is_err());
    });
}

/// Otherwise there would be a ratio that is infinite or no number.
#[test]
fn a_program_without_a_size_or_cycles_fails() {
    let place = Place::new("zero");
    let list = List {
        groups: vec![group("g", Arithmetic::Integer, &["p"])],
        others: vec![],
    };
    let rules = |name, bytes| place.rules(name, &[("p", [(10, bytes), (10, 100)])], (10, 100));
    let (good, empty) = (rules("good", 100), rules("empty", 0));
    let failed = |compared: Comparison, which| {
        let start = format!("with the {which} rules, p at -O2: the size or the cycles are 0");
        assert_eq!(compared.failures, [start]);
        assert_eq!(compared.groups[0].levels[0], None);
        assert!(compared.totals[0].is_none() && compared.totals[1].is_some());
        let report = compared.to_string();
        assert!(
            !report.contains("inf") && !report.contains("NaN"),
            "{report}"
        );
    };
    failed(compare(&list, &empty, &good), "old");
    failed(compare(&list, &good, &empty), "new");

    // An ISA on which nothing needs any time.
    let (mut machine, abi) = rv32im();
    for table in &mut machine.costs {
        for (_, cost) in &mut table.rows {
            *cost = isa_spec::cost::Cost::from(0);
        }
    }
    let measure = Measure::new(&machine, &abi).unwrap();
    let compared = measure.compare(&list, &good, &good, vec![]).unwrap();
    assert_eq!(
        (compared.failures.len(), compared.totals),
        (4, [None, None])
    );
}

#[test]
fn c_files_can_have_the_same_name() {
    let place = Place::new("same-names");
    let rules = place.rules("rules", &[], (10, 100));
    for level in LEVELS {
        for (folder, cycles) in [("a", 10), ("b", 20)] {
            let folder = place.0.join("rules/made").join(level).join(folder);
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("x"), invented((cycles, 100))).unwrap();
        }
    }
    let mut program = program("p");
    program.files = ["a/x.c", "b/x.c"].map(PathBuf::from).to_vec();
    let outcomes = with(|measure| measure.programs(&[&program], &rules));
    for (outcome, level) in outcomes[0].iter().zip(LEVELS) {
        let object = |number| fs::read(rules.tools.path(&format!("0{level}-{number}-x.o")));
        assert_eq!(object(0).unwrap(), invented((10, 100)));
        assert_eq!(object(1).unwrap(), invented((20, 100)));
        // The linker takes the last one.
        assert_eq!(outcome.as_ref().unwrap().numbers().unwrap().1.cycles, 20);
    }
}

/// New rules that change what a program prints must never only look faster or slower.
#[test]
fn another_output_is_a_failure() {
    let place = Place::new("output");
    let made = [("p", [(10, 100); 2])];
    let rules = ["old", "new"].map(|name| place.rules(name, &made, (10, 100)));
    let (good, output) = (linked(), printed().unwrap());
    let mut bad = good.clone();
    let start = &output[..5];
    let text = good.windows(start.len()).position(|part| part == start);
    // Not the first letter, which Clang made a constant in the code.
    bad[text.unwrap() + 1] ^= 1;
    for level in LEVELS {
        for (rules, file) in [("old", &good), ("new", &bad)] {
            fs::write(place.0.join(rules).join("made").join(level).join("p"), file).unwrap();
        }
    }
    let mut list = List::default();
    list.others = vec![Program {
        expected: Ok(output),
        ..program("p")
    }];
    let compared = compare(&list, &rules[0], &rules[1]);
    assert_eq!(compared.totals, [None, None]);
    assert_eq!(compared.failures.len(), 2);
    for (failure, level) in compared.failures.iter().zip(LEVELS) {
        let start = format!("with the new rules, p at {level}: wrong output");
        assert!(failure.starts_with(&start), "{failure}");
    }
}

/// Two folders with the same rules, as if a change did nothing.
#[test]
fn the_same_rules_change_nothing() {
    let place = Place::new("same");
    let (old, new) = (
        place.rules("old", &OLD, (10, 100)),
        place.rules("new", &OLD, (10, 100)),
    );
    with(|measure| {
        let first = measure.programs(&[&program("s")], &old);
        assert!(first[0].iter().all(|o| !o.as_ref().unwrap().run.was_stored));
        let notes = vec!["the final compiler can differ".to_owned()];
        let compared = measure.compare(&list(), &old, &new, notes).unwrap();
        assert_eq!(
            compared.changed_together,
            Changed {
                files: 0,
                compared: 14,
                groups: 0
            }
        );
        assert!(compared.stored >= 16);
        for program in &compared.programs {
            let was_stored = |o: &programs::measure::Outcome| o.as_ref().unwrap().run.was_stored;
            assert!(program.new.iter().all(was_stored), "{}", program.name);
            assert_eq!(
                [0, 1].map(|l| program.ratios(l)),
                [Some(Ratios {
                    cycles: 1.0,
                    size: 1.0
                }); 2]
            );
        }
        let report = compared.to_string();
        assert!(
            report.contains("Note: the final compiler can differ"),
            "{report}"
        );
        let again = measure.compare(&list(), &old, &new, vec![]).unwrap();
        assert_eq!((again.ran, again.stored), (0, 28));
    });
}

/// Every file below a folder, with its name and content.
fn everything(folder: &Path) -> Vec<u8> {
    let mut all = vec![];
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        all.extend(path.as_os_str().as_encoded_bytes());
        all.extend(match path.is_dir() {
            true => everything(&path),
            false => fs::read(&path).unwrap(),
        });
    }
    all
}

fn contains(text: &[u8], part: &str) -> bool {
    text.windows(part.len())
        .any(|window| window == part.as_bytes())
}

/// The code gets only one half, so nothing about the other half can be anywhere.
#[test]
fn only_the_given_half_is_named() {
    let place = Place::new("halves");
    let visible = ["seen-a", "seen-b"];
    let made = ["seen-a", "seen-b", "secret-c"].map(|name| (name, [(10, 100); 2]));
    let rules = ["old", "new"].map(|name| place.rules(name, &made, (10, 100)));
    let halves = [&visible[..], &["secret-c"]];
    let [mut seen, secret] = halves.map(|half| List {
        groups: vec![group(
            &half[0].replace('-', "-group-"),
            Arithmetic::Integer,
            half,
        )],
        others: vec![],
    });
    seen.groups[0].programs[1].clang.push("-fail".to_owned());
    let stored = place.0.join("stored.txt");
    let (machine, abi) = rv32im();
    let measure = Measure::new(&machine, &abi).unwrap();
    let (measure, problem) = measure.with_file(&stored).unwrap();
    assert_eq!(problem, None);
    let compared = measure
        .compare(&seen, &rules[0], &rules[1], vec![])
        .unwrap();
    // Not even the names of the visible half are in the file.
    let text = fs::read_to_string(&stored).unwrap();
    let is_allowed = |word: &str| word == "end" || word.chars().all(|c| c.is_ascii_hexdigit());
    assert!(text.split_whitespace().all(is_allowed), "{text}");
    let report = compared.to_string();
    assert!(
        report.contains("seen-b") && !report.contains("secret"),
        "{report}"
    );
    let files = || {
        rules
            .each_ref()
            .map(|r| everything(&r.tools.path("")))
            .concat()
    };
    assert!(contains(&files(), "seen-a") && !contains(&files(), "secret"));
    // The test would notice it.
    let report = compare(&secret, &rules[0], &rules[1]).to_string();
    assert!(report.contains("secret-group-c") && contains(&files(), "secret-c"));
}

#[test]
fn results_survive_in_a_file() {
    let place = Place::new("stored");
    let (old, new) = (
        place.rules("old", &OLD, (10, 100)),
        place.rules("new", &NEW, (10, 100)),
    );
    let file = place.0.join("stored.txt");
    let (machine, abi) = rv32im();
    let start = || {
        let measure = Measure::new(&machine, &abi).unwrap();
        measure.with_file(&file).unwrap()
    };
    let compare = |measure: &Measure| {
        let compared = measure.compare(&list(), &old, &new, vec![]).unwrap();
        assert!(compared.failures.is_empty() && compared.notes.is_empty());
        (compared.ran, compared.totals)
    };
    let (measure, problem) = start();
    assert_eq!(problem, None);
    let (ran, totals) = compare(&measure);
    assert!(ran > 0);
    let text = fs::read_to_string(&file).unwrap();
    let (measure, problem) = start();
    assert_eq!((problem, compare(&measure)), (None, (0, totals.clone())));
    assert_eq!(fs::read_to_string(&file).unwrap(), text);
    // Nothing else is left beside it.
    let count = |name: &str| fs::read_dir(place.0.join(name)).unwrap().count();
    assert_eq!(count(""), ["bin", "old", "new", "stored.txt"].len());

    // Every beginning of the file, a changed number, a missing line, and something else.
    let line = text.find('\n').unwrap() + 1;
    let (first, rest) = text.split_at(line);
    let last = text.rfind("end ").unwrap();
    let digit = first.len() - 2;
    let other = if first.as_bytes()[digit] == b'1' {
        "2"
    } else {
        "1"
    };
    let changed = format!("{}{other}\n{rest}", &first[..digit]);
    let more = format!("{text}more\n");
    for broken in [
        "",
        &text[..50],
        first,
        &text[..last],
        &text[..text.len() - 1],
        rest,
        &changed,
        &more,
    ] {
        fs::write(&file, broken).unwrap();
        let (measure, problem) = start();
        assert!(problem.unwrap().contains("not complete"), "{broken}");
        assert_eq!(measure.results(), Results::default());
    }
    fs::write(&file, [0xff]).unwrap();
    let (measure, problem) = start();
    assert!(problem.is_some());
    assert_eq!(compare(&measure).1, totals);
    assert_eq!(fs::read_to_string(&file).unwrap(), text);

    // A folder that is not there is an error before anything runs.
    let folder = place.0.join("missing");
    let start = || {
        let measure = Measure::new(&machine, &abi).unwrap();
        measure.with_file(&folder.join("stored.txt"))
    };
    let error = start().err().unwrap();
    assert!(error.ends_with("its folder does not exist"), "{error}");
    // One that disappears later costs no numbers, but the report says so.
    fs::create_dir(&folder).unwrap();
    let (measure, _) = start().unwrap();
    fs::remove_dir(&folder).unwrap();
    let compared = measure.compare(&list(), &old, &new, vec![]).unwrap();
    assert_eq!(compared.totals, totals);
    assert!(
        compared
            .to_string()
            .contains("Note: the results are not stored: ")
    );
    let measure = Measure::new(&machine, &abi).unwrap();
    assert!(measure.with_file(&place.0.join("stored.bin")).is_err());
}

/// The folder has an invented name of an ISA in its warning.
#[test]
fn a_protected_folder_has_a_warning_in_the_file() {
    let place = Place::new("protected");
    let folder = place.0.join(unseen::FOLDER);
    fs::create_dir(&folder).unwrap();
    let warning = format!("Stop. Toy {}.", unseen::MARK);
    fs::write(folder.join(unseen::TOP_FILE), format!("> {warning}\n")).unwrap();
    let (machine, abi) = rv32im();
    let measure = Measure::new(&machine, &abi).unwrap();
    assert!(
        !measure
            .run(&linked(), Options::steps(1000), None)
            .was_stored
    );
    let file = folder.join("stored.txt");
    measure.results().write(&file).unwrap();
    let text = fs::read_to_string(&file).unwrap();
    assert!(text.starts_with(&format!("# {warning}\n")));
    assert_eq!(Results::read(&file), Ok(measure.results()));
}

/// Results of runs with these limits.
fn results(limits: std::ops::Range<u64>) -> Results {
    with(|measure| {
        for steps in limits {
            let run = measure.run(&invented((3, 4)), Options::steps(steps), None);
            assert!(run.cost.is_ok());
        }
        measure.results()
    })
}

/// Without a call of `save`, as if the program crashed.
#[test]
fn results_are_saved_while_programs_run() {
    let place = Place::new("crash");
    let path = place.0.join("stored.txt");
    let (machine, abi) = rv32im();
    let start = || Measure::new(&machine, &abi).unwrap().with_file(&path);
    let run = |measure: &Measure, steps| {
        let run = measure.run(&linked(), Options::steps(steps), None);
        assert!(run.cost.is_ok() && !run.was_stored);
    };
    let (measure, _) = start().unwrap();
    run(&measure, 1000);
    // Not each time, because that writes the whole file.
    assert!(!path.exists());
    let measure = measure.saving_every(Duration::ZERO);
    run(&measure, 1001);
    let (saved, problem) = start().unwrap();
    assert_eq!((problem, saved.results()), (None, measure.results()));
    assert!(saved.results() != Results::default());
    assert!(SAVE_EVERY <= Duration::from_secs(60));
}

/// Another name of the old file keeps its content, so nothing was written into it.
#[test]
fn the_old_file_stays_complete_until_the_new_one_is_there() {
    let place = Place::new("whole");
    let [file, old] = ["stored.txt", "old.txt"].map(|name| place.0.join(name));
    let (few, more) = (results(1000..1002), results(1000..1010));
    few.write(&file).unwrap();
    fs::hard_link(&file, &old).unwrap();
    more.write(&file).unwrap();
    assert_eq!(Results::read(&old), Ok(few));
    assert_eq!(Results::read(&file), Ok(more.clone()));
    // Nothing stays behind if it cannot be replaced.
    let folder = place.0.join("folder.txt");
    fs::create_dir(&folder).unwrap();
    assert!(more.write(&folder).is_err());
    let count = fs::read_dir(&place.0).unwrap().count();
    assert_eq!(count, ["bin", "folder.txt", "old.txt", "stored.txt"].len());
}

#[test]
fn two_threads_can_write_the_same_file() {
    let place = Place::new("threads");
    let file = place.0.join("stored.txt");
    let both = [results(1000..1100), results(2000..2100)];
    std::thread::scope(|scope| {
        for own in &both {
            scope.spawn(|| {
                for _ in 0..100 {
                    own.write(&file).unwrap();
                    let found = Results::read(&file).unwrap();
                    assert!(both.contains(&found));
                }
            });
        }
    });
    assert_eq!(fs::read_dir(&place.0).unwrap().count(), 2);
}
