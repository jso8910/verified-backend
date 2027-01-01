//! Tests LLVM's passes GlobalMerge and TypePromotion, which the target turns on.
//!
//! Their programs are in `tests/passes`, and not in `tests/c`, because those also take part in
//! the optimization of rules.
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use model::{TargetModel, processor::Processor};
use programs::{PROGRAMS, host_output, stem};

use crate::{
    codegen::assert_clear_error,
    run::{Test, compile_file, own_test, run_all},
    tools::Tools,
};

pub const LEVELS: [&str; 3] = ["-O1", "-O2", "-Os"];
const MERGED: &str = "@_MergedGlobals";

pub fn source(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/passes");
    folder.join(name)
}

/// Compiles and runs a program at each of the levels, and compares what it prints with this
/// machine, whose compiler gets no `-mllvm` options.
pub fn run_programs(
    (isa, model, tools): (&str, &TargetModel, &Tools),
    kind: &str,
    levels: &[&str],
    programs: &[(String, Vec<PathBuf>, Vec<String>)],
) {
    let include = format!("-I{PROGRAMS}");
    let mut tests = vec![];
    for (name, files, options) in programs {
        let options: Vec<_> = options.iter().map(String::as_str).collect();
        let options = [&options[..], &[&*include]].concat();
        let is_ours = |at: usize| options[at] == "-mllvm" || at > 0 && options[at - 1] == "-mllvm";
        let host = (0..options.len()).filter(|&at| !is_ours(at));
        let host: Vec<_> = host.map(|at| options[at]).collect();
        let expected = host_output(tools, name, files, &host);
        for &level in levels {
            let prefix = format!("{name}{level}-");
            let options = [&options[..], &[level]].concat();
            let compile = |file: &PathBuf| compile_file(tools, &prefix, file, &options);
            let objects: Result<Vec<_>, _> = files.iter().map(compile).collect();
            // Debug information changes nothing.
            if let Ok(objects) = &objects {
                let with_debug = [&options[..], &["-g"]].concat();
                for (file, object) in files.iter().zip(objects) {
                    let debug = compile_file(tools, &format!("{prefix}debug-"), file, &with_debug);
                    let same = fs::read(object).unwrap() == fs::read(debug.unwrap()).unwrap();
                    assert!(same, "{} is another program with -g", object.display());
                }
            }
            let test = own_test(
                format!("{name}{level}"),
                Ok(PathBuf::new()),
                &expected,
                None,
            );
            tests.push(Test { objects, ..test });
        }
    }
    run_all(isa, model, tools, kind, &tests);
}

fn to_ir(tools: &Tools, file: &Path, options: &[&str]) -> PathBuf {
    let ir = tools.path(&format!("{}.ll", stem(file)));
    let include = format!("-I{PROGRAMS}");
    let own = ["-O2", "-ffreestanding", "-S", "-emit-llvm", &include];
    let own = [&own[..], &["-o", ir.to_str().unwrap()]].concat();
    tools.clang(&[&own, options].concat(), file).succeeded();
    ir
}

/// The LLVM IR just after a pass.
fn after(pass: &str, tools: &Tools, ir: &Path, options: &[&str]) -> String {
    let stop = format!("-stop-after={pass}");
    let run = tools.llc(&[&["-O2", &*stop, "-o", "-"], options].concat(), ir);
    run.succeeded();
    run.output.clone()
}

/// For each variable that is part of a merged one, which one that is.
fn merged(ir: &str) -> BTreeMap<String, String> {
    let lines = ir.lines().map(str::trim);
    let aliases = lines.filter(|line| line.starts_with('@') && line.contains(" alias "));
    let names = aliases.map(|line| {
        let (name, rest) = line[1..].split_once(' ').unwrap();
        let (_, target) = rest.split_once(MERGED).expect("an alias of something else");
        let end = target.find(',').unwrap_or(target.len());
        (name.to_owned(), target[..end].to_owned())
    });
    names.collect()
}

/// The five mistakes of GlobalMerge that would be worst:
///
/// 1. It merges a variable that another file replaces, so that both files use their own.
/// 2. Another file finds a merged variable at a wrong place.
/// 3. An instruction cannot add the distance to the last variable.
/// 4. A variable loses its alignment or its section, or a volatile one an access.
/// 5. Thread-local variables become usual ones, and the error about them gets lost.
pub fn check_merged(isa: &str, model: &TargetModel, tools: &Tools) {
    let limit = Processor::derive(model).unwrap().common_offset();
    let limit = usize::try_from(limit).unwrap();
    // The largest merged variable, and the smallest that is too large. The last element is
    // at the largest offset that is possible for its type.
    let pair = source("merged_pair.c");
    let mut programs = vec![];
    for (ty, bytes) in [("uint8_t", 1), ("uint16_t", 2), ("uint32_t", 4)] {
        for (name, size, is_merged) in [
            ("inside", limit / bytes * bytes, true),
            ("outside", (limit / bytes + 1) * bytes, false),
        ] {
            let options = vec![format!("-DT={ty}"), format!("-DSIZE={size}")];
            let given: Vec<_> = options.iter().map(String::as_str).collect();
            let ir = after("global-merge", tools, &to_ir(tools, &pair, &given), &[]);
            let found = merged(&ir);
            let found: Vec<_> = found.keys().map(String::as_str).collect();
            let expected: &[&str] = if is_merged { &["first", "rest"] } else { &[] };
            assert_eq!(found, expected, "{ty}, {size} bytes");
            programs.push((format!("{name}-{ty}"), vec![pair.clone()], options));
        }
    }

    // With -fcommon, the definition of a variable without a value can be in another file.
    let files = ["merged_kinds.c", "merged_kinds_2.c"].map(source);
    let ir = to_ir(tools, &files[0], &["-fcommon"]);
    let before = fs::read_to_string(&ir).unwrap();
    let text = after("global-merge", tools, &ir, &[]);
    let found = merged(&text);
    let group = |name: &str| found.get(name);
    for (a, b) in [
        ("shared", "other"),
        ("shared", "byte"),
        ("shared", "aligned"),
        ("shared", "changing"),
        ("in_section_a", "in_section_b"),
        ("zero_a", "zero_b"),
    ] {
        assert!(
            group(a).is_some() && group(a) == group(b),
            "{a}, {b}: {text}"
        );
    }
    assert_ne!(group("shared"), group("in_section_a"), "{text}");
    for name in [
        "weak_here",
        "weak_there",
        "tentative_here",
        "tentative_there",
        "constant_a",
        "constant_b",
        "kept_a",
        "kept_b",
    ] {
        assert_eq!(group(name), None, "{name}: {text}");
    }
    let accesses = |ir: &str| ["load volatile", "store volatile"].map(|a| ir.matches(a).count());
    assert_eq!(accesses(&text), accesses(&before));
    assert!(accesses(&text)[0] > 0);
    programs.push(("kinds".into(), files.to_vec(), vec!["-fcommon".into()]));

    // In LLVM IR, a variable without `dso_local` can be replaced when a program starts.
    let replaceable = before.replace("dso_local ", "");
    assert_ne!(replaceable, before);
    let replaceable = tools.write("replaceable.ll", &replaceable);
    let text = after("global-merge", tools, &replaceable, &[]);
    let found = merged(&text);
    assert!(
        found.keys().all(|name| name.starts_with("hidden_")),
        "{text}"
    );

    // From -O1, but not with LLVM's switch for the measurements.
    let ir = tools.path("merged_kinds.ll");
    for (option, is_merged) in [
        ("-O0", false),
        ("-O1", true),
        ("-enable-global-merge=false", false),
    ] {
        let run = tools.llc(&["-o", "-", option], &ir);
        run.succeeded();
        let found = run.output.contains("_MergedGlobals");
        assert_eq!(found, is_merged, "{option}");
    }

    // With a section for each variable, a linker script can look for its name.
    let code = "int a = 1, b = 2;\nint f(void) { return a++ + b++; }\n";
    let pair = tools.write("data-sections.c", code);
    let ir = to_ir(tools, &pair, &[]);
    for with_sections in [false, true] {
        let option = |option| if with_sections { vec![option] } else { vec![] };
        let clang = [&["-O2", "-S", "-o", "-"][..], &option("-fdata-sections")].concat();
        let llc = [&["-O2", "-o", "-"][..], &option("--data-sections")].concat();
        for run in [tools.clang(&clang, &pair), tools.llc(&llc, &ir)] {
            run.succeeded();
            let code = &run.output;
            assert_eq!(code.contains("_MergedGlobals"), !with_sections, "{code}");
            let apart = [".data.a", ".data.b"].map(|name| code.contains(name));
            assert_eq!(apart, [with_sections; 2], "{code}");
        }
    }

    // Clang refuses thread-local variables, and the backend those in LLVM IR.
    let code = "@a = thread_local global i32 1\n@b = thread_local global i32 2\n\
                define void @f() {\n  store i32 3, ptr @a\n  store i32 4, ptr @b\n  ret void\n}\n";
    let run = tools.llc(&["-o", "-"], &tools.write("merged-thread-local.ll", code));
    assert_clear_error(&run, "thread-local variables are not supported: a");
    assert_clear_error(&run, "thread-local variables are not supported: b");

    // `user` has the address of a block that LLVM removes later.
    let removed = source("removed_block.ll");
    for level in ["-O2", "-O1"] {
        let run = tools.llc(&[level, "-o", "-"], &removed);
        run.succeeded();
        let label = "Address taken block that was later removed";
        assert!(run.output.contains(label), "{}", run.output);
        let object = tools.path("removed-block.o");
        let options = [level, "-filetype=obj", "-o", object.to_str().unwrap()];
        tools.llc(&options, &removed).succeeded();
        let program = tools.path("removed-block");
        tools
            .link(0x10000, &["-e", "user"], &[&object], &program)
            .succeeded();
    }

    run_programs((isa, model, tools), "merged", &LEVELS, &programs);
}

/// The functions in LLVM IR that `llc` prints.
fn functions(ir: &str) -> BTreeMap<&str, &str> {
    let all = ir.split("\n  define ").skip(1).map(|text| {
        let (_, name) = text.split_once('@').unwrap();
        let (name, _) = name.split_once('(').unwrap();
        let (body, _) = text.split_once("\n  }").unwrap();
        (name, body)
    });
    all.collect()
}

/// What the program looks for: a calculation that overflows, where the whole register would
/// have another number, comparisons and extensions of the same number with and without a sign,
/// and counters that go past the largest number or below 0. Also that the pass does something:
/// it asks the target which types are legal, and GlobalISel has its own answers to that.
pub fn check_promoted(isa: &str, model: &TargetModel, tools: &Tools) {
    let file = source("promoted.c");
    let ir = to_ir(tools, &file, &[]);
    let pass = "type-promotion";
    let on = after(pass, tools, &ir, &[]);
    let off = after(pass, tools, &ir, &["-disable-type-promotion"]);
    let (on, off) = (functions(&on), functions(&off));
    // A difference with a constant, one that may overflow, and two counters.
    for name in [
        "bytes0", "bytes1", "sevens8", "halved8", "halves0", "sevens16", "halved16",
    ] {
        let narrow = if name.contains('8') || name.starts_with("bytes") {
            " i8 "
        } else {
            " i16 "
        };
        let compares = |text: &str| {
            let compares = text.lines().filter(|line| line.contains(" = icmp "));
            compares.filter(|line| line.contains(narrow)).count()
        };
        let (on, off) = (on[name], off[name]);
        assert!(
            compares(off) > 0 && compares(on) == 0,
            "{name}: {off}\n{on}"
        );
    }
    // Without optimization, the pass does not run, so its switch changes nothing.
    let code = |options: &[&str]| {
        let run = tools.llc(&[&["-O0", "-o", "-"], options].concat(), &ir);
        run.succeeded();
        run.output.clone()
    };
    assert!(
        code(&[]) == code(&["-disable-type-promotion"]),
        "promoted at -O0"
    );
    // A sign cannot be compared in a larger register without extending it.
    assert_eq!(on["bytes17"], off["bytes17"]);
    run_programs(
        (isa, model, tools),
        "promoted",
        &LEVELS,
        &[("promoted".into(), vec![file], vec![])],
    );
}
