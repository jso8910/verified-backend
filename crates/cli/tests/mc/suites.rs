//! Runs programs that others wrote to test compilers.
use std::{fs, path::Path};

use cli::benchmark;
use model::TargetModel;
use programs::{
    c_files, in_parallel, stem,
    suites::{
        LEVELS, OF_OTHERS, OWN_LIBRARY, Prints, Program, Suite,
        lists::{self, Group, LEFT_OUT, Large, Target, group_of, read_large},
        repository,
    },
};

use crate::{
    run::{Test, compile_program, run_all},
    tools::Tools,
};

/// Whether a program runs at a level on an ISA in the short version of a set. All
/// programs run at -O2, but large ones take turns there too. At the other levels, each
/// program runs on one of the ISAs. A program is given by its position.
fn is_in_short(
    program: usize,
    large: Option<&Large>,
    level: &str,
    isa: &str,
    isas: &[String],
) -> bool {
    let turns = large.map_or(isas, |large| &large.isas);
    let level_number = LEVELS.iter().position(|known| *known == level).unwrap();
    let turn = turns.iter().position(|name| *name == isa);
    let has_turn =
        turn.is_some_and(|turn| (program + level_number + turn).is_multiple_of(turns.len()));
    has_turn || level == "-O2" && large.is_none()
}

/// Every program runs at every level on exactly one ISA, or on all of them.
#[test]
fn every_program_runs_at_every_level() {
    let isas = isa_names();
    let list = "# a comment\nturns on all ISAs\n  one 100 million\n\nturns on or1k rv32im toymin\n  two 600 million\n";
    let large = read_large(list, &isas).unwrap();
    let names: Vec<_> = large.iter().map(|large| large.name).collect();
    assert_eq!(names, ["one", "two"]);
    assert_eq!([&large[0], &large[1]].map(Large::needs_more), [false, true]);
    for program in 0..2000 {
        for large in [None, Some(&large[0]), Some(&large[1])] {
            for level in LEVELS {
                let runs = |isa: &&String| is_in_short(program, large, level, isa, &isas);
                let found: Vec<_> = isas.iter().filter(runs).collect();
                let expected = match level == "-O2" && large.is_none() {
                    true => isas.len(),
                    false => 1,
                };
                assert_eq!(found.len(), expected);
                let is_allowed = |isa| large.is_none_or(|large| large.isas.contains(isa));
                assert!(found.into_iter().all(is_allowed));
            }
        }
    }
}

fn isa_names() -> Vec<String> {
    cli::targets().into_iter().map(|(m, _)| m.name).collect()
}

/// Reads the lists of programs that do not count on an ISA, and prints them. Each list
/// has a name.
pub fn read_lists(
    isa: &str,
    model: &TargetModel,
    kind: &str,
    lists: &[(&str, &str)],
    present: &[&str],
) -> Vec<Group> {
    let target = Target {
        isa,
        isas: &isa_names(),
        machine: model.machine,
        abi: model.abi,
    };
    let groups = lists::read_lists(&target, lists, present).unwrap();
    for group in &groups {
        let (levels, names) = (group.levels.join(" "), group.programs.join(" "));
        println!("{kind} at {levels}: {}: {names}", group.excuse.why);
    }
    groups
}

/// Compiles programs and runs them, except for `lists` of programs that do not count.
/// Another list names large programs.
fn check(
    isa: &str,
    model: &TargetModel,
    tools: &Tools,
    kind: &str,
    lists: &[(&str, &str)],
    large: &str,
    programs: &[Program],
) {
    let isas = isa_names();
    let names: Vec<_> = programs.iter().map(|program| &*program.name).collect();
    let groups = read_lists(isa, model, kind, lists, &names);
    let prefix = format!("{kind}-");
    let expected = in_parallel(programs, |program| program.expected(tools, &prefix));
    let large = read_large(large, &isas).unwrap();
    let unknown = large.iter().find(|large| !names.contains(&large.name));
    let unknown = unknown.map(|large| large.name);
    assert_eq!(unknown, None, "a large program is not there");
    let large_of = |program: &Program| large.iter().find(|large| large.name == program.name);
    let is_complete = std::env::var_os("VB_COMPLETE").is_some();
    let mut runs = vec![];
    for level in LEVELS {
        let mut skipped = vec![];
        for (number, (program, expected)) in programs.iter().zip(&expected).enumerate() {
            if is_complete || is_in_short(number, large_of(program), level, isa, &isas) {
                runs.push((program, expected, level));
            } else {
                skipped.push(&*program.name);
            }
        }
        if !skipped.is_empty() {
            let list = tools.write(&format!("{kind}{level}.skipped"), &skipped.join("\n"));
            println!(
                "The short version leaves out {} of {} {kind} programs at {level}: {}",
                skipped.len(),
                programs.len(),
                list.display()
            );
        }
    }
    let little_time = tools.with_little_time();
    let tests = in_parallel(&runs, |(program, expected, level)| {
        let group = group_of(&groups, &program.name, level);
        let compiler = match group {
            Some(group) if group.slow => &little_time,
            _ => tools,
        };
        let name = format!("{}{level}", program.name);
        Test {
            objects: compile_program(compiler, kind, program, level),
            name,
            expected: (*expected).clone(),
            options: program.linker,
            is_large: large_of(program).is_some_and(Large::needs_more),
            excuse: group.map(|group| group.excuse.clone()),
            note: String::new(),
        }
    });
    run_all(isa, model, tools, kind, &tests);
}

/// Options for GCC's optimizer that Clang does not know.
const ONLY_IN_GCC: [&str; 5] = [
    "-fno-early-inlining",
    "-fno-ira-share-spill-slots",
    "-fno-tree-bit-ccp",
    "-fno-tree-coalesce-vars",
    "-ftree-loop-distribution",
];

/// GCC's options for a test, from the comments in its source and from the script
/// beside it, which is only read.
fn torture_options(file: &Path) -> Vec<String> {
    let source = fs::read(file).unwrap();
    let source = String::from_utf8_lossy(&source);
    let known = |option: &str| !ONLY_IN_GCC.contains(&option);
    let mut options = vec![];
    for line in source.lines() {
        let directives = ["dg-options", "dg-additional-options"];
        let Some(rest) = directives.iter().find_map(|d| line.split_once(d)) else {
            continue;
        };
        // Those for some targets only name none of ours.
        if let Some((_, text)) = rest.1.split_once('"')
            && let Some((text, after)) = text.split_once('"')
            && !after.contains("target")
        {
            let known = text.split_whitespace().filter(|word| known(word));
            options.extend(known.map(String::from));
        }
    }
    let script = fs::read_to_string(file.with_extension("x")).unwrap_or_default();
    for line in script.lines() {
        if let Some((_, text)) = line.split_once("additional_flags ") {
            let words = text.split_whitespace().map(|word| word.trim_matches('"'));
            // Some are for the linker, to include a function.
            let known = words.filter(|word| known(word) && !word.starts_with("-Wl,"));
            options.extend(known.map(String::from));
        }
    }
    options
}

#[test]
fn options_come_from_the_files() {
    let file = Path::new(env!("CARGO_TARGET_TMPDIR")).join("options.c");
    let source = "/* { dg-options \"-fwrapv -fno-tree-bit-ccp\" } */\n\
                  /* { dg-additional-options \"-DSIZE=4\" } */\n\
                  /* { dg-additional-options \"-fpic\" { target fpic } } */\n\
                  int main(void) { return 0; }\n";
    fs::write(&file, source).unwrap();
    let script = "set additional_flags \"-fno-builtin-abs -Wl,--defsym,x=1\"\nreturn 0\n";
    fs::write(file.with_extension("x"), script).unwrap();
    let expected = ["-fwrapv", "-DSIZE=4", "-fno-builtin-abs"];
    assert_eq!(torture_options(&file), expected);
}

/// Runs GCC's torture tests, which call `abort` if a result is wrong.
pub fn check_torture(isa: &str, model: &TargetModel, tools: &Tools) {
    let root = repository("llvm-test-suite");
    let root = root.join("SingleSource/Regression/C/gcc-c-torture/execute");
    // As GCC does for targets without signals.
    let common = [
        "-DSIGNAL_SUPPRESS",
        "-Wno-implicit-int",
        "-Wno-int-conversion",
        "-Wno-implicit-function-declaration",
        "-Wno-incompatible-pointer-types",
        "-Wno-return-type",
    ];
    let mut programs = vec![];
    for (folder, prefix) in [("", ""), ("ieee", "ieee-"), ("builtins", "builtins-")] {
        let folder = root.join(folder);
        for file in c_files(&folder).unwrap() {
            let mut options: Vec<_> = common.map(String::from).to_vec();
            options.extend(torture_options(&file));
            let name = stem(&file).to_owned();
            let mut files = vec![file];
            if prefix == "builtins-" {
                if name.ends_with("-lib") {
                    continue;
                }
                files.push(folder.join(format!("{name}-lib.c")));
                files.push(folder.join("lib/main.c"));
            }
            programs.push(Program {
                name: format!("{prefix}{name}"),
                files,
                options,
                target_options: OF_OTHERS,
                // With `ONLY_USED`, the linker would not notice what is missing in a
                // function that nobody calls.
                linker: &[OWN_LIBRARY],
                prints: Prints::Anything,
            });
        }
    }
    // Otherwise a download that stopped early would pass.
    assert_eq!(programs.len(), 1626, "some of GCC's tests are missing");
    let lists = [
        (
            LEFT_OUT,
            include_str!("../../../../tests/gcc-torture/left-out.txt"),
        ),
        (
            "Known failure",
            include_str!("../../../../tests/gcc-torture/known-failures.txt"),
        ),
    ];
    let large = include_str!("../../../../tests/gcc-torture/large.txt");
    check(isa, model, tools, "GCC", &lists, large, &programs);
}

/// Runs the programs of a suite of the benchmark.
pub fn check_suite(suite: Suite, isa: &str, model: &TargetModel, tools: &Tools) {
    let programs = downloaded(suite);
    let (kind, lists, large) = (suite.name(), suite.left_out(), suite.large());
    check(isa, model, tools, kind, lists, large, &programs);
}

/// The programs of a suite, which must be exactly those in `tests/benchmark.txt`.
pub fn downloaded(suite: Suite) -> Vec<Program> {
    let programs = suite.programs().unwrap();
    let names: Vec<_> = programs.iter().map(|program| &*program.name).collect();
    benchmark::check_programs(benchmark::LIST, suite.name(), &names).unwrap();
    programs
}
