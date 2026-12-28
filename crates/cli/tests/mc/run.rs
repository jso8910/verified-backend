//! Runs compiled functions and C programs in the simulator.
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
};

use model::TargetModel;
use sim::{Caller, Program};

use crate::{
    codegen::return_mir,
    tools::{ElfFile, Tools},
};

const PROGRAMS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/c");

/// Compiles a file of LLVM's assembly language or machine code text, and links
/// it. `arguments` are for `llc`. Also checks that the program is the same if
/// LLVM writes it as assembly text first.
pub fn compile(
    model: &TargetModel,
    tools: &Tools,
    name: &str,
    source: &str,
    arguments: &[&str],
    libraries: &[PathBuf],
) -> Program {
    let input = tools.write(name, source);
    let llc = |kind: &str, extension: &str| {
        let output = tools.path(&format!("{name}.{extension}"));
        let filetype = format!("-filetype={kind}");
        let own = [&*filetype, "-o", output.to_str().unwrap()];
        tools.llc(&[&own, arguments].concat(), &input).succeeded();
        output
    };
    let object = llc("obj", "o");
    let assembly = llc("asm", "s");
    let assembled = tools.path(&format!("{name}.s.o"));
    let output = ["-filetype=obj", "-o", assembled.to_str().unwrap()];
    tools.llvm_mc(&output, &assembly).succeeded();
    let text = |object: &Path| ElfFile::read(object).text;
    assert!(
        text(&object) == text(&assembled),
        "{name}: the text differs"
    );
    // The tests call single functions, so there is no program to start.
    let options = ["--entry=0", "--defsym=main=0"];
    link(model, tools, name, &[object], libraries, &options)
}

/// Takes from `libraries` only the files that the program needs.
fn link(
    model: &TargetModel,
    tools: &Tools,
    name: &str,
    objects: &[PathBuf],
    libraries: &[PathBuf],
    options: &[&str],
) -> Program {
    let script = format!("{PROGRAMS}/link.ld");
    let elf = tools.path(&format!("{name}.elf"));
    let mut arguments = vec!["-T", &script, "-o", elf.to_str().unwrap()];
    arguments.extend(options);
    arguments.extend(objects.iter().map(|path| path.to_str().unwrap()));
    arguments.push("--start-lib");
    arguments.extend(libraries.iter().map(|path| path.to_str().unwrap()));
    arguments.push("--end-lib");
    tools.run("ld.lld", &arguments, &[]).succeeded();
    let elf = fs::read(elf).unwrap();
    Program::load(&model.machine, &tools.abi, &elf).unwrap()
}

/// Calls a function and returns the contents of the result registers.
pub fn call(program: &Program, caller: &mut Caller, function: &str, arguments: &[u32]) -> Vec<u32> {
    let address = program.symbol(function).expect("is in the program");
    match caller.call(address, arguments, 1_000_000) {
        Ok(call) => call.results,
        Err(failure) => panic!("{function}{arguments:x?}: {failure}"),
    }
}

/// Calls a function that only returns.
pub fn check(model: &TargetModel, tools: &Tools) {
    let text = return_mir(model);
    let source = format!("---\nname: nothing\nbody: |\n  bb.0:\n    {text}\n...\n");
    let pass = format!("-start-before={}-asm-printer", model.names.triple);
    let program = compile(model, tools, "run.mir", &source, &[&pass], &[]);
    call(&program, &mut program.caller(), "nothing", &[]);
}

/// Runs `work` for each item on a few threads, and returns the results in order.
fn in_parallel<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let results = Mutex::new(vec![]);
    thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                while let index = next.fetch_add(1, Ordering::Relaxed)
                    && index < items.len()
                {
                    let result = work(&items[index]);
                    results.lock().unwrap().push((index, result));
                }
            });
        }
    });
    let mut results = results.into_inner().unwrap();
    results.sort_by_key(|(index, _)| *index);
    results.into_iter().map(|(_, result)| result).collect()
}

/// Compiles C files with Clang, and returns the errors of those that fail.
fn compile_c(
    tools: &Tools,
    prefix: &str,
    files: &[PathBuf],
    level: &str,
) -> Vec<Result<PathBuf, String>> {
    in_parallel(files, |file| {
        let name = file.file_stem().unwrap().to_str().unwrap();
        let object = tools.path(&format!("{prefix}{name}{level}.o"));
        let arguments = [
            "-std=gnu17",
            "-ffreestanding",
            "-ffunction-sections",
            "-c",
            level,
            "-o",
            object.to_str().unwrap(),
        ];
        // Calls that go past this program's largest functions need a register.
        let model: &[&str] = match name {
            "long_branch" => &["-Xclang", "-mcmodel=large"],
            _ => &[],
        };
        let run = tools.clang(&[&arguments, model].concat(), file);
        match run.success {
            true => Ok(object),
            false => Err(format!("{name} {level}: {}", run.errors)),
        }
    })
}

/// The functions that compiled code can call: those in `runtime.c`, and LLVM's
/// compiler-rt. `prefix` keeps the files of parallel tests apart.
pub fn library(tools: &Tools, prefix: &str) -> Vec<PathBuf> {
    let root = std::env::var_os("VB_ROOT").map(PathBuf::from);
    let root = root.unwrap_or_else(|| {
        let home = std::env::home_dir().expect("there is a home directory");
        home.join("Research/compiler/llvm-verified-backend")
    });
    let builtins = root.join("compiler-rt/lib/builtins");
    let list = fs::read_to_string(format!("{PROGRAMS}/builtins.txt")).unwrap();
    let mut files: Vec<_> = list.lines().map(|name| builtins.join(name)).collect();
    files.push(format!("{PROGRAMS}/runtime.c").into());
    let objects = compile_c(tools, prefix, &files, "-O2");
    objects
        .into_iter()
        .map(|object| object.unwrap_or_else(|error| panic!("{error}")))
        .collect()
}

/// Compiles the programs in `tests/c` for the target and for this machine, and
/// compares what they print.
pub fn check_programs(model: &TargetModel, tools: &Tools) {
    let library = library(tools, "programs-");
    let mut files: Vec<_> = fs::read_dir(PROGRAMS)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|e| e == "c") && !path.ends_with("runtime.c"))
        .collect();
    files.sort();
    let expected = in_parallel(&files, |file| {
        let name = file.file_stem().unwrap().to_str().unwrap();
        let program = tools.path(&format!("host-{name}"));
        let mut clang = Command::new("clang");
        clang.args(["-std=gnu17", "-DVB_HOST", "-O1", "-o"]);
        clang.arg(&program).arg(file);
        clang.arg(format!("{PROGRAMS}/runtime.c"));
        assert!(clang.status().unwrap().success(), "{name}");
        Command::new(program).output().unwrap().stdout
    });
    let mut problems = vec![];
    for level in ["-O0", "-O1", "-O2", "-Os"] {
        let objects = compile_c(tools, "", &files, level);
        let tests: Vec<_> = files.iter().zip(objects).zip(&expected).collect();
        let found = in_parallel(&tests, |((file, object), expected)| {
            let object = object.clone()?;
            let name = format!("{}{level}", file.file_stem().unwrap().to_str().unwrap());
            let program = link(model, tools, &name, &[object], &library, &[]);
            match program.run(50_000_000) {
                Err(failure) => Err(format!("{name}: {failure}")),
                Ok(exit) if exit.status != 0 => Err(format!("{name}: exit {}", exit.status)),
                Ok(exit) if exit.output != **expected => {
                    let texts = [&exit.output, *expected].map(|o| String::from_utf8_lossy(o));
                    let lines = texts[0].lines().zip(texts[1].lines());
                    let different = lines.clone().find(|(found, expected)| found != expected);
                    Err(format!("{name}: wrong output: {different:?}"))
                }
                Ok(_) => Ok(()),
            }
        });
        problems.extend(found.into_iter().filter_map(Result::err));
    }
    let count = 4 * files.len();
    println!("{} of {count} C programs run", count - problems.len());
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
