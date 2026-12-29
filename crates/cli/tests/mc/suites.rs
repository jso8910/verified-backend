//! Runs programs that others wrote to test compilers.
use std::{
    fs,
    path::{Path, PathBuf},
};

use isa_spec::machine::Endianness;
use model::TargetModel;

use crate::{
    run::{Excuse, Test, c_files, compile_file, entries, host_output, in_parallel, run_all, stem},
    tools::Tools,
};

const LEVELS: [&str; 4] = ["-O0", "-O1", "-O2", "-Os"];

const LEFT_OUT: &str = "Left out";

/// Whether a program runs at a level on an ISA in the short version of a set. All
/// programs run at -O2, but large ones take turns there too. At the other levels, each
/// program runs on one of the ISAs. Programs and ISAs are given by their positions.
fn is_in_short(program: usize, is_large: bool, level: &str, isa: usize, isas: usize) -> bool {
    let level_number = LEVELS.iter().position(|known| *known == level).unwrap();
    let has_turn = (program + level_number + isa).is_multiple_of(isas);
    has_turn || level == "-O2" && !is_large
}

/// Every program runs at every level on exactly one ISA, or on all of them.
#[test]
fn every_program_runs_at_every_level() {
    let isas = cli::targets().len();
    for (program, is_large) in (0..2000).flat_map(|program| [(program, false), (program, true)]) {
        for level in LEVELS {
            let runs = |isa: &usize| is_in_short(program, is_large, level, *isa, isas);
            let expected = match level == "-O2" && !is_large {
                true => isas,
                false => 1,
            };
            assert_eq!((0..isas).filter(runs).count(), expected);
        }
    }
}

/// A program of several C files.
struct Program {
    name: String,
    files: Vec<PathBuf>,
    /// For Clang.
    options: Vec<String>,
    /// Whether what it prints must be the same as on this machine. Otherwise its exit
    /// status says whether its results are right.
    prints_result: bool,
}

/// Where `scripts/fetch-programs.sh` puts a repository.
fn repository(name: &str) -> PathBuf {
    let named = std::env::var_os("VB_PROGRAMS").map(PathBuf::from);
    let usual = || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/programs");
    named.unwrap_or_else(usual).join(name)
}

/// Programs that do not count, for one reason.
struct Group {
    /// The name of the list with the reason, and how the programs fail.
    excuse: Excuse,
    levels: Vec<&'static str>,
    /// Whether the compilation needs too much time or memory.
    slow: bool,
    programs: Vec<String>,
}

impl Group {
    fn has(&self, program: &str, level: &str) -> bool {
        self.levels.contains(&level) && self.programs.iter().any(|name| name == program)
    }
}

/// Reads a list called `kind`. `tests/gcc-torture/left-out.txt` explains the format.
/// Skips groups with a condition that is not true for the target.
fn read_groups(
    kind: &str,
    list: &str,
    applies: impl Fn(&str) -> bool,
    present: &[&str],
) -> Vec<Group> {
    let mut groups: Vec<Group> = vec![];
    let mut counts = vec![];
    let mut downloaded = true;
    for line in list.lines().filter(|line| !line.starts_with('#')) {
        if line.starts_with(' ') {
            let group = groups.last_mut().expect("a heading comes first");
            let is_checked = !downloaded || !group.excuse.errors.is_empty();
            assert!(is_checked, "no error is given for {line}");
            for name in line.split_whitespace() {
                let is_right = present.contains(&name) == downloaded;
                assert!(is_right, "{name} is there: {}", !downloaded);
                group.programs.push(name.to_owned());
            }
        } else if let Some(error) = line.strip_prefix("=> ") {
            let group = groups.last_mut().expect("a heading comes first");
            group.excuse.errors.push(error.to_owned());
        } else if !line.is_empty() {
            let conditions = line
                .strip_prefix('(')
                .and_then(|rest| rest.split_once(") "));
            let (conditions, reason) = conditions.unwrap_or(("", line));
            let conditions = conditions.split(", ").filter(|text| !text.is_empty());
            let (levels, others): (Vec<_>, Vec<_>) = conditions.partition(|c| c.starts_with('-'));
            assert!(levels.iter().all(|level| LEVELS.contains(level)), "{line}");
            let mut listed = LEVELS.to_vec();
            listed.retain(|level| levels.is_empty() || levels.contains(level));
            downloaded = !others.contains(&"not downloaded");
            let slow = others.contains(&"slow to compile");
            counts.push(!downloaded || others.into_iter().all(&applies));
            groups.push(Group {
                excuse: Excuse {
                    why: format!("{kind}: {reason}"),
                    errors: vec![],
                },
                levels: listed,
                slow,
                programs: vec![],
            });
        }
    }
    let mut counts = counts.into_iter();
    groups.retain(|_| counts.next().unwrap());
    groups
}

#[test]
fn lists_are_read() {
    let list = "# a comment\n\nA reason: a (b)\n=> x: y\n=> z\n  one two\n  three\n\n\
                (yes, -O1, -Os) Another\n=> x\n  one\n\n(no) A third\n=> x\n  four\n\n\
                (slow to compile, yes, -O2) Slow\n=> x\n  five\n\n\
                (not downloaded) A fourth\n  six\n";
    let present = ["one", "two", "three", "four", "five"];
    let groups = read_groups("Left out", list, |c| c != "no", &present);
    let found = groups.iter().map(|group| {
        (
            &*group.excuse.why,
            group.levels.join(" "),
            group.programs.join(" "),
        )
    });
    let expected = [
        (
            "Left out: A reason: a (b)",
            "-O0 -O1 -O2 -Os",
            "one two three",
        ),
        ("Left out: Another", "-O1 -Os", "one"),
        ("Left out: Slow", "-O2", "five"),
        ("Left out: A fourth", "-O0 -O1 -O2 -Os", "six"),
    ];
    let expected = expected.map(|(why, levels, names)| (why, levels.to_owned(), names.to_owned()));
    assert_eq!(found.collect::<Vec<_>>(), expected);
    assert!(groups[1].has("one", "-O1") && !groups[1].has("one", "-O2"));
    assert!(!groups[1].has("two", "-O1"));
    assert_eq!(groups[0].excuse.errors, ["x: y", "z"]);
    let slow: Vec<_> = groups.iter().map(|group| group.slow).collect();
    assert_eq!(slow, [false, false, true, false]);
}

#[test]
#[should_panic(expected = "six is there: false")]
fn unknown_programs_are_errors() {
    read_groups("Left out", "A reason\n=> x\n  six\n", |_| true, &["one"]);
}

#[test]
#[should_panic(expected = "no error is given for   one")]
fn errors_are_needed() {
    read_groups("Left out", "A reason\n  one\n", |_| true, &["one"]);
}

#[test]
#[should_panic(expected = "one is there: true")]
fn downloaded_programs_are_noticed() {
    read_groups(
        "Left out",
        "(not downloaded) A\n  one\n",
        |_| true,
        &["one"],
    );
}

/// Compiles programs and runs them. Each list of programs that do not count has a name.
/// Another list names large programs, each in a line with what it needs.
fn check(
    isa: &str,
    model: &TargetModel,
    tools: &Tools,
    kind: &str,
    lists: &[(&str, &str)],
    large: &str,
    programs: &[Program],
) {
    let call = &model.abi.call;
    let by_reference = call.by_reference_above.is_some()
        || call.aggregates_by_reference
        || call.spilled_aggregates_by_reference;
    let isas: Vec<_> = cli::targets().into_iter().map(|(m, _)| m.name).collect();
    let applies = |condition: &str| match condition {
        "big-endian" => model.machine.data_endianness == Endianness::Big,
        "128-bit long double" => model.abi.data.long_double.size == 16,
        "structures passed directly" => !by_reference,
        "slow to compile" => true,
        name if isas.iter().any(|known| known == name) => name == isa,
        _ => panic!("unknown condition {condition}"),
    };
    let names: Vec<_> = programs.iter().map(|program| &*program.name).collect();
    let read = |(name, list): &(&str, &str)| read_groups(name, list, applies, &names);
    let groups: Vec<_> = lists.iter().flat_map(read).collect();
    for group in &groups {
        let (levels, names) = (group.levels.join(" "), group.programs.join(" "));
        println!("{kind} at {levels}: {}: {names}", group.excuse.why);
    }
    let group_of = |program: &Program, level| groups.iter().find(|g| g.has(&program.name, level));
    let expected = in_parallel(programs, |program| {
        let options: Vec<_> = program.options.iter().map(|option| &**option).collect();
        let output = || host_output(tools, &program.name, &program.files, &options);
        program.prints_result.then(output)
    });
    let large = large.lines().filter(|line| !line.starts_with('#'));
    let large: Vec<_> = large.map(|line| line.split(' ').next().unwrap()).collect();
    let unknown = large.iter().find(|name| !names.contains(name));
    assert_eq!(unknown, None, "a large program is not there");
    let is_complete = std::env::var_os("VB_COMPLETE").is_some();
    let isa_number = isas.iter().position(|known| known == isa).unwrap();
    let mut runs = vec![];
    for level in LEVELS {
        let mut skipped = vec![];
        for (number, (program, expected)) in programs.iter().zip(&expected).enumerate() {
            let is_large = large.contains(&&*program.name);
            if is_complete || is_in_short(number, is_large, level, isa_number, isas.len()) {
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
        let group = group_of(program, level);
        let compiler = match group {
            Some(group) if group.slow => &little_time,
            _ => tools,
        };
        let name = format!("{}{level}", program.name);
        let mut options = vec![*level, "-w", "-fhosted"];
        options.extend(program.options.iter().map(|option| &**option));
        let objects = program
            .files
            .iter()
            .map(|file| compile_file(compiler, &format!("{kind}-{name}-"), file, &options));
        Test {
            objects: objects.collect(),
            name,
            expected: (*expected).clone(),
            // Some programs define functions of the C library themselves. The
            // first definition wins, which is that of the program.
            options: &["--allow-multiple-definition"],
            excuse: group.map(|group| group.excuse.clone()),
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
        for file in c_files(&folder) {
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
                prints_result: false,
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
    check(isa, model, tools, "GCC", &lists, "", &programs);
}

/// Runs the programs of TACLeBench. Most check their results themselves. For the
/// others, a file in `tests/tacle-bench` prints the result, which is compared with that
/// of this machine, or checks it.
pub fn check_tacle_bench(isa: &str, model: &TargetModel, tools: &Tools) {
    let own = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/tacle-bench");
    let bench = repository("tacle-bench").join("bench");
    // Those in `parallel` are made of several tasks.
    let folders =
        ["app", "kernel", "sequential", "test"].map(|folder| entries(&bench.join(folder)));
    let programs = folders.concat().into_iter().map(|folder| {
        let name = folder.file_name().unwrap().to_str().unwrap();
        let mut files = c_files(&folder);
        let result = own.join(format!("{name}_result.c"));
        let mut options = vec![];
        let prints_result = result.exists();
        if prints_result {
            // `main` of the program gets another name.
            options.push("-Dmain=program_main".to_owned());
            files.push(result);
        }
        Program {
            name: name.to_owned(),
            files,
            options,
            prints_result,
        }
    });
    let programs: Vec<_> = programs.collect();
    assert_eq!(
        programs.len(),
        55,
        "some of TACLeBench's programs are missing"
    );
    let list = include_str!("../../../../tests/tacle-bench/left-out.txt");
    check(
        isa,
        model,
        tools,
        "TACLeBench",
        &[(LEFT_OUT, list)],
        include_str!("../../../../tests/tacle-bench/large.txt"),
        &programs,
    );
}
