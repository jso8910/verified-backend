//! Runs compiled functions and C programs in the simulator.
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
};

use isa_spec::machine::Endianness;
use model::TargetModel;
use sim::{Caller, Exit, Program};

use crate::{
    codegen::return_mir,
    tools::{ElfFile, Tools, run_limited, undefined_values},
};

pub const PROGRAMS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/c");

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
    load(
        model,
        tools,
        &link(tools, name, &[object], libraries, &options),
    )
}

/// Links a program with those of the `libraries` that it needs, and returns its
/// path.
fn link(
    tools: &Tools,
    name: &str,
    objects: &[PathBuf],
    libraries: &[PathBuf],
    options: &[&str],
) -> PathBuf {
    let script = format!("{PROGRAMS}/link.ld");
    let program = tools.path(&format!("{name}.elf"));
    let mut arguments = vec!["-T", &script, "-o", program.to_str().unwrap()];
    arguments.extend(["-z", "max-page-size=0x2000"]);
    arguments.extend(options);
    arguments.extend(objects.iter().map(|path| path.to_str().unwrap()));
    arguments.push("--start-lib");
    arguments.extend(libraries.iter().map(|path| path.to_str().unwrap()));
    arguments.push("--end-lib");
    tools.run("ld.lld", &arguments, &[]).succeeded();
    program
}

fn load(model: &TargetModel, tools: &Tools, program: &Path) -> Program {
    Program::load(model.machine, &tools.abi, &fs::read(program).unwrap()).unwrap()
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

/// Makes Clang call through registers. `long_branch` has functions so large that
/// some call instructions do not reach past them.
const FAR_CALLS: [&str; 2] = ["-Xclang", "-mcmodel=large"];

/// Compiles C files with Clang, and returns the errors of those that fail. The
/// machine code must have no undefined values, because rules rely on that.
fn compile_c(
    tools: &Tools,
    prefix: &str,
    files: &[PathBuf],
    options: &[&str],
) -> Vec<Result<PathBuf, String>> {
    let print = tools.print_stages();
    let print = ["-mllvm", &print[0], "-mllvm", &print[1]];
    in_parallel(files, |file| {
        let name = stem(file);
        let object = tools.path(&format!("{prefix}{name}.o"));
        let arguments = [
            "-std=gnu17",
            "-ffreestanding",
            "-ffunction-sections",
            "-c",
            "-o",
            object.to_str().unwrap(),
        ];
        let model: &[&str] = match name {
            "long_branch" => &FAR_CALLS,
            _ => &[],
        };
        let arguments = [&arguments, options, model].concat();
        let run = tools.clang(&[&arguments[..], &print].concat(), file);
        if !run.success {
            // Only the errors, without the machine code.
            let errors = tools.clang(&arguments, file).errors;
            return Err(format!("{name} {options:?}: {errors}"));
        }
        match undefined_values(&run.errors)[..] {
            [] => Ok(object),
            [first, ..] => Err(format!("{name} {options:?}: undefined value: {first}")),
        }
    })
}

/// Where source code from others is: in the directory that `variable` names, or
/// else in the one that the scripts use.
fn source(variable: &str, usual: &str) -> PathBuf {
    let named = std::env::var_os(variable).map(PathBuf::from);
    named.unwrap_or_else(|| {
        let home = std::env::home_dir().expect("there is a home directory");
        home.join("Research/compiler").join(usual)
    })
}

/// The functions that compiled code can call: those in `runtime.c`, and LLVM's
/// compiler-rt. `prefix` keeps the files of parallel tests apart, and `options`
/// are for Clang.
pub fn library(tools: &Tools, prefix: &str, options: &[&str]) -> Vec<PathBuf> {
    let builtins = source("VB_ROOT", "llvm-verified-backend").join("compiler-rt/lib/builtins");
    let list = fs::read_to_string(format!("{PROGRAMS}/builtins.txt")).unwrap();
    let mut files: Vec<_> = list.lines().map(|name| builtins.join(name)).collect();
    files.push(format!("{PROGRAMS}/runtime.c").into());
    let objects = compile_c(tools, prefix, &files, &[&["-O2"], options].concat());
    objects
        .into_iter()
        .map(|object| object.unwrap_or_else(|error| panic!("{error}")))
        .collect()
}

/// Runs programs of the target.
enum Machine<'a> {
    Simulator(&'a TargetModel<'a>),
    /// QEMU knows the ISA from its own source, not from ours.
    Qemu(Qemu),
}

struct Qemu {
    command: &'static str,
    /// The ELF number of the ISA. That of the generated target is another one.
    machine_number: u16,
    /// Linux's numbers for writing and exiting.
    write: u8,
    exit: u8,
}

fn qemu(isa: &str) -> Option<Qemu> {
    let (command, machine_number, write, exit) = match isa {
        "rv32im" => ("qemu-riscv32", 243, 64, 93),
        "or1k" => ("qemu-or1k", 92, 64, 93),
        "arm7tdmi" => ("qemu-arm", 40, 4, 1),
        _ => return None,
    };
    Some(Qemu {
        command,
        machine_number,
        write,
        exit,
    })
}

impl Machine<'_> {
    fn library(&self, isa: &str, tools: &Tools, prefix: &str) -> Vec<PathBuf> {
        let Self::Qemu(qemu) = self else {
            return library(tools, prefix, &[]);
        };
        let options = [("WRITE", qemu.write), ("EXIT", qemu.exit)]
            .map(|(name, number)| format!("-DVB_SYSCALL_{name}={number}"));
        let prefix = format!("{prefix}qemu-");
        let mut library = library(
            tools,
            &prefix,
            &[&[&*options[0], &options[1]], &FAR_CALLS[..]].concat(),
        );
        let object = tools.path(&format!("{prefix}syscall.o"));
        let output = ["-filetype=obj", "-o", object.to_str().unwrap()];
        let source = format!("{PROGRAMS}/qemu/{isa}.s");
        tools.llvm_mc(&output, Path::new(&source)).succeeded();
        library.push(object);
        library
    }

    fn run(&self, tools: &Tools, program: &Path) -> Result<Exit, String> {
        match self {
            Self::Simulator(model) => {
                let exit = load(model, tools, program).run(500_000_000);
                exit.map_err(|failure| failure.to_string())
            }
            Self::Qemu(qemu) => {
                let mut elf = fs::read(program).unwrap();
                let number = match elf[5] {
                    1 => qemu.machine_number.to_le_bytes(),
                    _ => qemu.machine_number.to_be_bytes(),
                };
                elf[18..20].copy_from_slice(&number);
                fs::write(program, elf).unwrap();
                let mut permissions = fs::metadata(program).unwrap().permissions();
                permissions.set_mode(0o755);
                fs::set_permissions(program, permissions).unwrap();
                let run = run_limited(Path::new(qemu.command), [program], 60)?;
                match run.status.code() {
                    Some(status) => Ok(Exit {
                        status: status as u32,
                        output: run.stdout,
                        steps: 0,
                    }),
                    None => Err(String::from_utf8_lossy(&run.stderr).into()),
                }
            }
        }
    }
}

/// A program to run, and what it should print.
struct Test {
    name: String,
    objects: Result<Vec<PathBuf>, String>,
    expected: Vec<u8>,
}

/// Runs programs in the simulator, and also in QEMU if it has the ISA. Writes
/// how many instructions each one executes, and its size in bytes, to a file for
/// `scripts/compare-quality.sh`.
fn run_all(isa: &str, model: &TargetModel, tools: &Tools, kind: &str, tests: &[Test]) {
    let machines = [
        Some(Machine::Simulator(model)),
        qemu(isa).map(Machine::Qemu),
    ];
    let mut problems = vec![];
    for machine in machines.into_iter().flatten() {
        let library = machine.library(isa, tools, &format!("{kind}-"));
        let place = match &machine {
            Machine::Simulator(_) => "the simulator",
            Machine::Qemu(qemu) => qemu.command,
        };
        let found = in_parallel(tests, |test| {
            let objects = test.objects.as_ref()?;
            let program = link(tools, &test.name, objects, &library, &[]);
            let exit = machine.run(tools, &program)?;
            if exit.status != 0 {
                return Err(format!("exit status {}", exit.status));
            }
            let texts =
                [&exit.output, &test.expected].map(|output| String::from_utf8_lossy(output));
            let mut lines = texts[0].lines().zip(texts[1].lines());
            match exit.output == test.expected {
                true => Ok((exit.steps, ElfFile::read(&program).text.len())),
                false => Err(format!("wrong output: {:?}", lines.find(|(a, b)| a != b))),
            }
        });
        if let Machine::Simulator(_) = machine {
            let quality = tests.iter().zip(&found).filter_map(|(test, result)| {
                let (steps, size) = result.as_ref().ok()?;
                Some(format!("{}\t{steps}\t{size}\n", test.name))
            });
            tools.write(&format!("{kind}.quality"), &quality.collect::<String>());
        }
        let before = problems.len();
        problems.extend(tests.iter().zip(&found).filter_map(|(test, result)| {
            let error = result.as_ref().err()?;
            Some(format!("{} in {place}: {error}", test.name))
        }));
        let good = tests.len() - (problems.len() - before);
        println!("{good} of {} {kind} programs run in {place}", tests.len());
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// The entries of a directory, sorted.
fn entries(directory: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(directory);
    let entries = entries.unwrap_or_else(|error| panic!("{}: {error}", directory.display()));
    let mut paths: Vec<_> = entries.map(|entry| entry.unwrap().path()).collect();
    paths.sort();
    paths
}

fn c_files(directory: &Path) -> Vec<PathBuf> {
    let mut files = entries(directory);
    files.retain(|path| path.extension().is_some_and(|extension| extension == "c"));
    files
}

fn stem(file: &Path) -> &str {
    file.file_stem().unwrap().to_str().unwrap()
}

/// Compiles the programs in `tests/c` for the target and for this machine, and
/// compares what they print.
pub fn check_programs(isa: &str, model: &TargetModel, tools: &Tools) {
    let mut files = c_files(Path::new(PROGRAMS));
    files.retain(|path| !path.ends_with("runtime.c"));
    let expected = in_parallel(&files, |file| {
        let program = tools.path(&format!("host-{}", stem(file)));
        let options = ["-std=gnu17", "-DVB_HOST", "-O1", "-o"].map(PathBuf::from);
        let runtime = PathBuf::from(format!("{PROGRAMS}/runtime.c"));
        let files = [program.clone(), file.clone(), runtime];
        let clang = run_limited(Path::new("clang"), options.iter().chain(&files), 120).unwrap();
        let errors = String::from_utf8_lossy(&clang.stderr);
        assert!(clang.status.success(), "{file:?}: {errors}");
        let run = run_limited(&program, [""; 0], 60).unwrap();
        run.stdout
    });
    let mut tests = vec![];
    for level in ["-O0", "-O1", "-O2", "-Os"] {
        let objects = compile_c(tools, &format!("program{level}-"), &files, &[level]);
        // Debug information must not change the program.
        for option in ["-g", "-gline-tables-only"] {
            let debug = compile_c(tools, &format!("debug{level}-"), &files, &[level, option]);
            for (object, debug) in objects.iter().zip(debug) {
                // A program that does not compile fails below.
                let Ok(object) = object else { continue };
                let debug = debug.unwrap_or_else(|error| panic!("{error}"));
                let name = debug.display();
                let same = fs::read(object).unwrap() == fs::read(&debug).unwrap();
                assert!(same, "{name} is another program with {option}");
            }
        }
        for ((file, object), expected) in files.iter().zip(objects).zip(&expected) {
            tests.push(Test {
                name: format!("{}{level}", stem(file)),
                objects: object.map(|object| vec![object]),
                expected: expected.clone(),
            });
        }
    }
    run_all(isa, model, tools, "C", &tests);
}

/// Runs the programs of Embench, which check their results themselves.
pub fn check_embench(isa: &str, model: &TargetModel, tools: &Tools) {
    let embench = source("VB_EMBENCH", "embench/embench-iot");
    let [support, sources] = ["support", "src"].map(|name| embench.join(name));
    let own = Path::new(PROGRAMS).with_file_name("embench");
    let include = [own.join("include"), support.clone()];
    let include = include.map(|path| format!("-I{}", path.display()));
    let mut programs = entries(&sources);
    programs.retain(|path| path.is_dir());
    if model.machine.data_endianness == Endianness::Big {
        // It reads the bytes of its message as words, and expects the result
        // that this has on a little-endian machine.
        programs.retain(|path| !path.ends_with("md5sum"));
        println!("skipped md5sum, which is only for little-endian machines");
    }
    let common = [
        own.join("libc.c"),
        support.join("main.c"),
        support.join("beebsc.c"),
    ];
    let mut tests = vec![];
    for level in ["-O2", "-Os"] {
        let options = [
            level,
            "-w",
            "-DWARMUP_HEAT=1",
            "-DGLOBAL_SCALE_FACTOR=1",
            &include[0],
            &include[1],
        ];
        let compile = |prefix: &str, files: &[PathBuf]| {
            let prefix = format!("embench{level}-{prefix}");
            let objects = compile_c(tools, &prefix, files, &options);
            objects.into_iter().collect::<Result<Vec<_>, _>>()
        };
        let common = compile("", &common).unwrap();
        for program in &programs {
            let name = program.file_name().unwrap().to_str().unwrap();
            let objects = compile(&format!("{name}-"), &c_files(program));
            tests.push(Test {
                name: format!("{name}{level}"),
                objects: objects.map(|objects| [objects, common.clone()].concat()),
                expected: vec![],
            });
        }
    }
    run_all(isa, model, tools, "Embench", &tests);
}
