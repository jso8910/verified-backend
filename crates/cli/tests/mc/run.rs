//! Runs compiled functions and C programs in the simulator.
use std::{
    fs,
    os::unix::fs::PermissionsExt,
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
    load(
        model,
        tools,
        &link(tools, name, &object, libraries, &options),
    )
}

/// Links a program with those of the `libraries` that it needs, and returns its
/// path.
fn link(
    tools: &Tools,
    name: &str,
    object: &Path,
    libraries: &[PathBuf],
    options: &[&str],
) -> PathBuf {
    let script = format!("{PROGRAMS}/link.ld");
    let program = tools.path(&format!("{name}.elf"));
    let mut arguments = vec!["-T", &script, "-o", program.to_str().unwrap()];
    arguments.extend(options);
    arguments.extend([object.to_str().unwrap(), "--start-lib"]);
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

/// Compiles C files with Clang, and returns the errors of those that fail.
fn compile_c(
    tools: &Tools,
    prefix: &str,
    files: &[PathBuf],
    options: &[&str],
) -> Vec<Result<PathBuf, String>> {
    in_parallel(files, |file| {
        let name = file.file_stem().unwrap().to_str().unwrap();
        let object = tools.path(&format!("{prefix}{name}.o"));
        let arguments = [
            "-std=gnu17",
            "-ffreestanding",
            "-ffunction-sections",
            "-c",
            "-o",
            object.to_str().unwrap(),
        ];
        // Calls that go past this program's largest functions need a register.
        let model: &[&str] = match name {
            "long_branch" => &["-Xclang", "-mcmodel=large"],
            _ => &[],
        };
        let run = tools.clang(&[&arguments, options, model].concat(), file);
        match run.success {
            true => Ok(object),
            false => Err(format!("{name} {options:?}: {}", run.errors)),
        }
    })
}

/// The functions that compiled code can call: those in `runtime.c`, and LLVM's
/// compiler-rt. `prefix` keeps the files of parallel tests apart, and `options`
/// are for Clang.
pub fn library(tools: &Tools, prefix: &str, options: &[&str]) -> Vec<PathBuf> {
    let root = std::env::var_os("VB_ROOT").map(PathBuf::from);
    let root = root.unwrap_or_else(|| {
        let home = std::env::home_dir().expect("there is a home directory");
        home.join("Research/compiler/llvm-verified-backend")
    });
    let builtins = root.join("compiler-rt/lib/builtins");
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
    fn library(&self, isa: &str, tools: &Tools) -> Vec<PathBuf> {
        let Self::Qemu(qemu) = self else {
            return library(tools, "programs-", &[]);
        };
        let options = [("WRITE", qemu.write), ("EXIT", qemu.exit)]
            .map(|(name, number)| format!("-DVB_SYSCALL_{name}={number}"));
        let mut library = library(tools, "qemu-", &[&options[0], &options[1]]);
        let object = tools.path("qemu-syscall.o");
        let output = ["-filetype=obj", "-o", object.to_str().unwrap()];
        let source = format!("{PROGRAMS}/qemu/{isa}.s");
        tools.llvm_mc(&output, Path::new(&source)).succeeded();
        library.push(object);
        library
    }

    /// The exit status, and what the program prints.
    fn run(&self, tools: &Tools, program: &Path) -> Result<(u32, Vec<u8>), String> {
        match self {
            Self::Simulator(model) => {
                let exit = load(model, tools, program).run(50_000_000);
                let exit = exit.map_err(|failure| failure.to_string())?;
                Ok((exit.status, exit.output))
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
                let mut command = Command::new("timeout");
                let run = command.args(["60", qemu.command]).arg(program).output();
                let run = run.map_err(|error| error.to_string())?;
                match run.status.code() {
                    Some(status) => Ok((status as u32, run.stdout)),
                    None => Err(String::from_utf8_lossy(&run.stderr).into()),
                }
            }
        }
    }
}

/// Compiles the programs in `tests/c` for the target and for this machine, and
/// compares what they print. Runs them in the simulator, and also in QEMU if it
/// has the ISA.
pub fn check_programs(isa: &str, model: &TargetModel, tools: &Tools) {
    let mut files: Vec<_> = fs::read_dir(PROGRAMS)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|e| e == "c") && !path.ends_with("runtime.c"))
        .collect();
    files.sort();
    let name = |file: &Path| file.file_stem().unwrap().to_str().unwrap().to_owned();
    let expected = in_parallel(&files, |file| {
        let program = tools.path(&format!("host-{}", name(file)));
        let mut clang = Command::new("clang");
        clang.args(["-std=gnu17", "-DVB_HOST", "-O1", "-o"]);
        clang.arg(&program).arg(file);
        clang.arg(format!("{PROGRAMS}/runtime.c"));
        assert!(clang.status().unwrap().success(), "{file:?}");
        Command::new(program).output().unwrap().stdout
    });
    let mut tests = vec![];
    for level in ["-O0", "-O1", "-O2", "-Os"] {
        let objects = compile_c(tools, &format!("program{level}-"), &files, &[level]);
        for ((file, object), expected) in files.iter().zip(objects).zip(&expected) {
            tests.push((name(file) + level, object, expected));
        }
    }
    let machines = [
        Some(Machine::Simulator(model)),
        qemu(isa).map(Machine::Qemu),
    ];
    let mut problems = vec![];
    for machine in machines.into_iter().flatten() {
        let library = machine.library(isa, tools);
        let place = match &machine {
            Machine::Simulator(_) => "the simulator",
            Machine::Qemu(qemu) => qemu.command,
        };
        let found = in_parallel(&tests, |(name, object, expected)| {
            let program = link(tools, name, object.as_ref()?, &library, &[]);
            let (status, output) = machine.run(tools, &program)?;
            if status != 0 {
                return Err(format!("exit status {status}"));
            }
            let texts = [&output, *expected].map(|output| String::from_utf8_lossy(output));
            let mut lines = texts[0].lines().zip(texts[1].lines());
            match output == **expected {
                true => Ok(()),
                false => Err(format!("wrong output: {:?}", lines.find(|(a, b)| a != b))),
            }
        });
        let results = tests.iter().zip(&found);
        let failures = results.filter_map(|((name, ..), result)| {
            let error = result.as_ref().err()?;
            Some(format!("{name} in {place}: {error}"))
        });
        let before = problems.len();
        problems.extend(failures);
        let good = tests.len() - (problems.len() - before);
        println!("{good} of {} C programs run in {place}", tests.len());
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
