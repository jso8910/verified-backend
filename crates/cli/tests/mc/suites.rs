//! Runs programs that others wrote to test compilers.
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

use cli::benchmark;
use isa_spec::machine::Endianness;
use model::TargetModel;
use programs::{ONLY_USED, c_files, entries, host_output, in_parallel, stem};

use crate::{
    run::{Test, USUAL_STEPS, compile_file, run_all},
    tools::{Excuse, Tools},
};

const LEVELS: [&str; 4] = ["-O0", "-O1", "-O2", "-Os"];

pub const LEFT_OUT: &str = "Left out";

/// A program that needs many instructions.
struct Large<'a> {
    name: &'a str,
    /// The most that it was seen to need, in millions.
    millions: u64,
    /// Where it takes turns in the short version.
    isas: Vec<String>,
}

impl Large<'_> {
    /// Whether the usual limit of the simulator is too low.
    fn needs_more(&self) -> bool {
        self.millions * 1_000_000 > USUAL_STEPS
    }
}

/// Reads a list of large programs. `tests/tacle-bench/large.txt` explains the format.
fn read_large<'a>(list: &'a str, isas: &[String]) -> Vec<Large<'a>> {
    let mut large = vec![];
    let mut turns = vec![];
    for line in list.lines().filter(|line| !line.starts_with('#')) {
        if line.starts_with(' ') {
            assert!(!turns.is_empty(), "a heading with ISAs comes first: {line}");
            let mut words = line.split_whitespace();
            let name = words.next().unwrap();
            let millions = words.next().and_then(|number| number.parse().ok());
            let millions = millions.unwrap_or_else(|| panic!("no number of instructions: {line}"));
            assert!(millions >= 100, "not a large program: {line}");
            large.push(Large {
                name,
                millions,
                isas: turns.clone(),
            });
        } else if let Some(names) = line.strip_prefix("turns on ") {
            turns = match names {
                "all ISAs" => isas.to_vec(),
                _ => names.split(' ').map(String::from).collect(),
            };
            let unknown = turns.iter().find(|name| !isas.contains(name));
            assert_eq!(unknown, None, "unknown ISA in: {line}");
        } else {
            assert!(line.is_empty(), "not a heading: {line}");
        }
    }
    large
}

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
    let large = read_large(list, &isas);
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

#[test]
#[should_panic(expected = "unknown ISA in: turns on or1k z80")]
fn large_programs_need_known_isas() {
    read_large("turns on or1k z80\n  one 100 million\n", &isa_names());
}

#[test]
#[should_panic(expected = "not a large program:   one 99 million")]
fn small_programs_are_not_large() {
    read_large("turns on or1k\n  one 99 million\n", &isa_names());
}

#[test]
#[should_panic(expected = "no number of instructions:   one")]
fn large_programs_need_a_number() {
    read_large("turns on or1k\n  one\n", &isa_names());
}

fn isa_names() -> Vec<String> {
    cli::targets().into_iter().map(|(m, _)| m.name).collect()
}

/// A program of several C files.
struct Program {
    name: String,
    files: Vec<PathBuf>,
    /// For Clang.
    options: Vec<String>,
    linker: &'static [&'static str],
    /// Whether what it prints must be the same as on this machine. Otherwise its exit
    /// status says whether its results are right.
    prints_result: bool,
}

/// Some programs define functions of the C library themselves. The first definition
/// wins, which is that of the program.
const OWN_LIBRARY: &str = "--allow-multiple-definition";

/// Where `scripts/fetch-programs.sh` puts a repository.
fn repository(name: &str) -> PathBuf {
    let named = std::env::var_os("VB_PROGRAMS").map(PathBuf::from);
    let usual = || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/programs");
    named.unwrap_or_else(usual).join(name)
}

/// Programs that do not count, for one reason.
pub struct Group {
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

/// Checks that at most one group has a program at each level. Another one would have no
/// effect, so nothing would notice if it is wrong.
fn check_listed_once(groups: &[Group]) {
    let mut listed = HashSet::new();
    for group in groups {
        for (program, level) in group
            .programs
            .iter()
            .flat_map(|p| group.levels.iter().map(move |l| (p, l)))
        {
            assert!(
                listed.insert((program, level)),
                "{program} is listed twice at {level}"
            );
        }
    }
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
#[should_panic(expected = "one is listed twice at -O1")]
fn second_entries_are_noticed() {
    let list = "(-O0, -O1) A\n=> x\n  one\n\n(-O2) B\n=> x\n  one\n\n(-O1, -Os) C\n=> x\n  one\n";
    check_listed_once(&read_groups("Left out", list, |_| true, &["one"]));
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

/// Reads the lists of programs that do not count on an ISA, and prints them. Each list
/// has a name.
pub fn read_lists(
    isa: &str,
    model: &TargetModel,
    kind: &str,
    lists: &[(&str, &str)],
    present: &[&str],
) -> Vec<Group> {
    let call = &model.abi.call;
    let by_reference = call.by_reference_above.is_some()
        || call.aggregates_by_reference
        || call.spilled_aggregates_by_reference;
    let isas = isa_names();
    let applies = |condition: &str| match condition {
        "big-endian" => model.machine.data_endianness == Endianness::Big,
        "128-bit long double" => model.abi.data.long_double.size == 16,
        "structures passed directly" => !by_reference,
        "structures passed by reference" => by_reference,
        "vectors passed directly" => call.by_reference_above.is_none(),
        "stack aligned to less than 16 bytes" => model.abi.stack_alignment < 16,
        "slow to compile" => true,
        name if isas.iter().any(|known| known == name) => name == isa,
        _ => panic!("unknown condition {condition}"),
    };
    let read = |(name, list): &(&str, &str)| read_groups(name, list, applies, present);
    let groups: Vec<_> = lists.iter().flat_map(read).collect();
    for group in &groups {
        let (levels, names) = (group.levels.join(" "), group.programs.join(" "));
        println!("{kind} at {levels}: {}: {names}", group.excuse.why);
    }
    check_listed_once(&groups);
    groups
}

fn group_of<'a>(groups: &'a [Group], program: &str, level: &str) -> Option<&'a Group> {
    groups.iter().find(|group| group.has(program, level))
}

/// Why a program does not count, if a list has it.
pub fn excuse_of(groups: &[Group], program: &str, level: &str) -> Option<Excuse> {
    group_of(groups, program, level).map(|group| group.excuse.clone())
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
    let expected = in_parallel(programs, |program| {
        let options: Vec<_> = program.options.iter().map(|option| &**option).collect();
        let output = || host_output(tools, &program.name, &program.files, &options);
        program.prints_result.then(output)
    });
    let large = read_large(large, &isas);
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
                // With `ONLY_USED`, the linker would not notice what is missing in a
                // function that nobody calls.
                linker: &[OWN_LIBRARY],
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
    let large = include_str!("../../../../tests/gcc-torture/large.txt");
    check(isa, model, tools, "GCC", &lists, large, &programs);
}

/// Runs the programs of TACLeBench. Most check their results themselves. For the
/// others, a file in `tests/tacle-bench` prints the result, which is compared with that
/// of this machine, or checks it.
pub fn check_tacle_bench(isa: &str, model: &TargetModel, tools: &Tools) {
    let own = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/tacle-bench");
    let bench = repository("tacle-bench").join("bench");
    // Those in `parallel` are made of several tasks.
    let folders =
        ["app", "kernel", "sequential", "test"].map(|folder| entries(&bench.join(folder)).unwrap());
    let programs = folders.concat().into_iter().map(|folder| {
        let name = folder.file_name().unwrap().to_str().unwrap();
        let mut files = c_files(&folder).unwrap();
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
            linker: &[OWN_LIBRARY, ONLY_USED],
            prints_result,
        }
    });
    let programs: Vec<_> = programs.collect();
    let names: Vec<_> = programs.iter().map(|program| &*program.name).collect();
    benchmark::check_programs("TACLeBench", &names).unwrap();
    let with_result = programs.iter().filter(|program| program.prints_result);
    assert_eq!(
        with_result.count(),
        10,
        "without its file in tests/tacle-bench, nothing checks the result of a program"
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

/// Where the C files of a library by others are, and the options that it needs.
struct DeviceLibrary {
    /// Our file in `tests/device-libraries` is `NAME_main.c`.
    name: &'static str,
    /// The folder of `scripts/fetch-programs.sh`, and in it those with headers.
    repository: &'static str,
    headers: &'static [&'static str],
    /// From the folder of the repository.
    files: &'static [&'static str],
    options: &'static [&'static str],
}

const DEVICE_LIBRARIES: [DeviceLibrary; 10] = [
    DeviceLibrary {
        name: "cmsis-dsp",
        repository: "cmsis-dsp",
        headers: &["Include", "PrivateInclude"],
        files: &[
            "Source/ControllerFunctions/arm_pid_init_q31.c",
            "Source/ControllerFunctions/arm_pid_reset_q31.c",
            "Source/FilteringFunctions/arm_biquad_cascade_df1_init_q31.c",
            "Source/FilteringFunctions/arm_biquad_cascade_df1_q31.c",
            "Source/FilteringFunctions/arm_fir_init_q15.c",
            "Source/FilteringFunctions/arm_fir_q15.c",
        ],
        // Its way to compile for processors that are not from ARM.
        options: &["-D__GNUC_PYTHON__"],
    },
    DeviceLibrary {
        name: "cmsis-nn",
        repository: "cmsis-nn",
        headers: &["Include"],
        files: &[
            "Source/ConvolutionFunctions/arm_convolve_get_buffer_sizes_s8.c",
            "Source/ConvolutionFunctions/arm_convolve_s8.c",
            "Source/ConvolutionFunctions/arm_nn_mat_mult_kernel_row_offset_s8_s16.c",
            "Source/ConvolutionFunctions/arm_nn_mat_mult_kernel_s8_s16.c",
            "Source/FullyConnectedFunctions/arm_fully_connected_s8.c",
            "Source/NNSupportFunctions/arm_nn_vec_mat_mult_t_s8.c",
            "Source/NNSupportFunctions/arm_q7_to_q15_with_offset.c",
            "Source/PoolingFunctions/arm_max_pool_s8.c",
            "Source/SoftmaxFunctions/arm_nn_softmax_common_s8.c",
            "Source/SoftmaxFunctions/arm_softmax_s8.c",
        ],
        // The usual way to round is wrong on big-endian machines: it writes into one
        // half of a union.
        options: &["-DCMSIS_NN_USE_SINGLE_ROUNDING"],
    },
    DeviceLibrary {
        name: "heatshrink",
        repository: "heatshrink",
        headers: &[""],
        files: &["heatshrink_decoder.c", "heatshrink_encoder.c"],
        options: &["-DHEATSHRINK_DYNAMIC_ALLOC=0"],
    },
    DeviceLibrary {
        name: "jsmn",
        repository: "jsmn",
        headers: &[""],
        files: &[],
        options: &[],
    },
    DeviceLibrary {
        name: "libcanard",
        repository: "libcanard",
        headers: &["libcanard", "lib/cavl2"],
        files: &["libcanard/canard.c"],
        options: &["-Dstatic_assert=_Static_assert", "-DCANARD_IFACE_COUNT=1"],
    },
    DeviceLibrary {
        name: "littlefs",
        repository: "littlefs",
        headers: &[""],
        files: &["lfs.c", "lfs_util.c"],
        options: &[
            "-DLFS_NO_MALLOC",
            "-DLFS_NO_DEBUG",
            "-DLFS_NO_WARN",
            "-DLFS_NO_ERROR",
        ],
    },
    DeviceLibrary {
        name: "lwip",
        repository: "lwip",
        headers: &["src/include"],
        files: &[
            "src/core/def.c",
            "src/core/inet_chksum.c",
            "src/core/init.c",
            "src/core/ip.c",
            "src/core/mem.c",
            "src/core/memp.c",
            "src/core/netif.c",
            "src/core/pbuf.c",
            "src/core/tcp.c",
            "src/core/tcp_in.c",
            "src/core/tcp_out.c",
            "src/core/timeouts.c",
            "src/core/udp.c",
            "src/core/ipv4/icmp.c",
            "src/core/ipv4/ip4.c",
            "src/core/ipv4/ip4_addr.c",
            "src/core/ipv4/ip4_frag.c",
        ],
        options: &[],
    },
    DeviceLibrary {
        name: "micro-ecc",
        repository: "micro-ecc",
        headers: &[""],
        files: &["uECC.c"],
        // No inline assembly, words of 32 bits, and only the curve P-192.
        options: &[
            "-DuECC_PLATFORM=0",
            "-DuECC_WORD_SIZE=4",
            "-DuECC_SUPPORTS_secp160r1=0",
            "-DuECC_SUPPORTS_secp256r1=0",
            "-DuECC_SUPPORTS_secp224r1=0",
            "-DuECC_SUPPORTS_secp256k1=0",
            "-DuECC_SUPPORT_COMPRESSED_POINT=0",
        ],
    },
    DeviceLibrary {
        name: "monocypher",
        repository: "monocypher",
        headers: &["src"],
        files: &["src/monocypher.c"],
        options: &[],
    },
    DeviceLibrary {
        name: "printf",
        repository: "printf",
        headers: &[""],
        files: &["printf.c"],
        options: &["-DPRINTF_DISABLE_SUPPORT_FLOAT"],
    },
];

/// Runs libraries that real devices use, each with a small program of our own in
/// `tests/device-libraries`. What it prints is compared with this machine. Those with
/// cryptography also compare their results with official test vectors.
pub fn check_device_libraries(isa: &str, model: &TargetModel, tools: &Tools) {
    let own = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/device-libraries");
    let names = DEVICE_LIBRARIES.map(|library| format!("{}_main", library.name));
    let written = c_files(&own).unwrap();
    let written: Vec<_> = written.iter().map(|file| stem(file)).collect();
    assert_eq!(
        written, names,
        "a program in tests/device-libraries has no entry"
    );
    let names = DEVICE_LIBRARIES.map(|library| library.name);
    benchmark::check_programs("DeviceLibraries", &names).unwrap();
    let programs = DEVICE_LIBRARIES.map(|library| {
        let name = library.name;
        let root = repository("device-libraries").join(library.repository);
        let mut files = vec![own.join(format!("{name}_main.c"))];
        files.extend(library.files.iter().map(|file| root.join(file)));
        let headers = library.headers.iter().map(|path| root.join(path));
        // Our configuration files, if the library needs any.
        let headers = headers.chain([own.join(name)]);
        let headers = headers.map(|path| format!("-I{}", path.display()));
        let options = library.options.iter().map(|option| option.to_string());
        Program {
            name: name.to_owned(),
            files,
            options: headers.chain(options).collect(),
            linker: &[OWN_LIBRARY, ONLY_USED],
            prints_result: true,
        }
    });
    check(isa, model, tools, "DeviceLibraries", &[], "", &programs);
}
