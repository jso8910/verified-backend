//! Runs programs that others wrote to test compilers.
use std::{
    fs,
    path::{Path, PathBuf},
};

use isa_spec::machine::Endianness;
use model::TargetModel;

use crate::{
    run::{LeftOut, Test, c_files, compile_file, entries, host_output, in_parallel, run_all, stem},
    tools::Tools,
};

const LEVELS: [&str; 4] = ["-O0", "-O1", "-O2", "-Os"];

/// How the name of a group starts whose programs are not even compiled.
const NOT_COMPILED: &str = "Not compiled";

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
    why: LeftOut,
    levels: Vec<&'static str>,
    programs: Vec<String>,
}

impl Group {
    fn has(&self, program: &str, level: &str) -> bool {
        self.levels.contains(&level) && self.programs.iter().any(|name| name == program)
    }
}

/// Reads a list like `tests/gcc-torture/left-out.txt`, which explains the format.
/// Skips groups whose condition is not true for the target.
fn read_groups(list: &str, applies: impl Fn(&str) -> bool, known: &[&str]) -> Vec<Group> {
    let mut groups: Vec<(Group, bool)> = vec![];
    for line in list.lines().filter(|line| !line.starts_with('#')) {
        if line.starts_with(' ') {
            let (group, _) = groups.last_mut().expect("a heading comes first");
            for name in line.split_whitespace() {
                assert!(known.contains(&name), "there is no program {name}");
                group.programs.push(name.to_owned());
            }
        } else if let Some((heading, reason)) = line.split_once(": ") {
            let (group, conditions) = match heading.split_once(" (") {
                Some((group, conditions)) => (group, conditions.strip_suffix(')').unwrap()),
                None => (heading, ""),
            };
            let conditions = conditions.split(", ").filter(|text| !text.is_empty());
            let (levels, others): (Vec<_>, Vec<_>) = conditions.partition(|c| c.starts_with('-'));
            assert!(levels.iter().all(|level| LEVELS.contains(level)), "{line}");
            let mut listed = LEVELS.to_vec();
            listed.retain(|level| levels.is_empty() || levels.contains(level));
            let why = LeftOut {
                group: group.to_owned(),
                reason: reason.to_owned(),
            };
            let group = Group {
                why,
                levels: listed,
                programs: vec![],
            };
            groups.push((group, others.into_iter().all(&applies)));
        } else {
            assert!(line.is_empty(), "{line}");
        }
    }
    let groups = groups.into_iter().filter(|(_, applies)| *applies);
    groups.map(|(group, _)| group).collect()
}

#[test]
fn lists_are_read() {
    let list = "# Left out: a comment\n\nLeft out: a: b (c)\n  one two\n  three\n\n\
                Waiting for Q1 (yes, -O1, -Os): d\n  one\n\nLeft out (no): e\n  four\n";
    let known = ["one", "two", "three", "four", "five"];
    let groups = read_groups(list, |condition| condition == "yes", &known);
    let found = groups.iter().map(|group| {
        let LeftOut {
            group: name,
            reason,
        } = &group.why;
        (
            &**name,
            &**reason,
            group.levels.join(" "),
            group.programs.join(" "),
        )
    });
    let all = LEVELS.join(" ");
    let expected = [
        ("Left out", "a: b (c)", all, "one two three".to_owned()),
        (
            "Waiting for Q1",
            "d",
            "-O1 -Os".to_owned(),
            "one".to_owned(),
        ),
    ];
    assert_eq!(found.collect::<Vec<_>>(), expected);
    assert!(groups[1].has("one", "-O1") && !groups[1].has("one", "-O2"));
    assert!(!groups[1].has("two", "-O1"));
}

#[test]
#[should_panic(expected = "there is no program six")]
fn unknown_programs_are_errors() {
    read_groups("Left out: a\n  six\n", |_| true, &["one"]);
}

/// Compiles programs at all levels and runs them.
fn check(
    isa: &str,
    model: &TargetModel,
    tools: &Tools,
    kind: &str,
    list: &str,
    programs: &[Program],
) {
    let applies = |condition: &str| match condition {
        "big-endian" => model.machine.data_endianness == Endianness::Big,
        "128-bit long double" => model.abi.data.long_double.size == 16,
        _ => panic!("unknown condition {condition}"),
    };
    let names: Vec<_> = programs.iter().map(|program| &*program.name).collect();
    let groups = read_groups(list, applies, &names);
    for Group {
        why,
        levels,
        programs,
    } in &groups
    {
        let (levels, names) = (levels.join(" "), programs.join(" "));
        let LeftOut { group, reason } = why;
        println!(
            "{kind}: {group}: {} at {levels}, {reason}: {names}",
            programs.len()
        );
    }
    let compiled = |program: &&Program| {
        let mut left_out = groups.iter().filter(|g| g.programs.contains(&program.name));
        !left_out.any(|group| group.why.group.starts_with(NOT_COMPILED))
    };
    let programs: Vec<_> = programs.iter().filter(compiled).collect();
    let expected = in_parallel(&programs, |program| {
        let options: Vec<_> = program.options.iter().map(|option| &**option).collect();
        program
            .prints_result
            .then(|| host_output(tools, &program.name, &program.files, &options))
    });
    let group_of = |program: &Program, level| groups.iter().find(|g| g.has(&program.name, level));
    let programs = programs.into_iter().zip(&expected);
    let runs = LEVELS.iter().flat_map(|level| {
        let programs = programs.clone();
        programs.map(move |(program, expected)| (program, expected, *level))
    });
    let runs: Vec<_> = runs.collect();
    let tests = in_parallel(&runs, |(program, expected, level)| {
        let name = format!("{}{level}", program.name);
        let mut options = vec![*level, "-w", "-fhosted"];
        options.extend(program.options.iter().map(|option| &**option));
        let objects = program
            .files
            .iter()
            .map(|file| compile_file(tools, &format!("{kind}-{name}-"), file, &options));
        Test {
            objects: objects.collect(),
            name,
            expected: (*expected).clone(),
            // Some programs define functions of the C library themselves. The
            // first definition wins, which is that of the program.
            options: &["--allow-multiple-definition"],
            left_out: group_of(program, level).map(|group| group.why.clone()),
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
    let list = include_str!("../../../../tests/gcc-torture/left-out.txt");
    check(isa, model, tools, "GCC", list, &programs);
}

/// Runs the programs of TACLeBench. Nearly all check their results themselves. For
/// the others, a file in `tests/tacle-bench` prints the result, which is compared
/// with that of this machine.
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
    let list = include_str!("../../../../tests/tacle-bench/left-out.txt");
    check(isa, model, tools, "TACLeBench", list, &programs);
}
