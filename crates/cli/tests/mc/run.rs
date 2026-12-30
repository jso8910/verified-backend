//! Runs compiled functions and C programs in the simulator.
use std::{
    collections::{BTreeSet, HashSet},
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
};

use isa_spec::{
    instruction_semantics::{Effect, constant, register_field, select},
    isa_specification::Undefined,
    machine::Endianness,
};
use model::TargetModel;
use sim::{Caller, Exit, Program, Reason, Simulator};

use crate::{
    codegen::return_mir,
    tools::{
        ElfFile, InstalledClang, Tools, decode, run_limited, set_machine_number, undefined_values,
    },
    unread::wrong_marks,
};

pub const PROGRAMS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/c");

/// Compiles a file of LLVM's assembly language or machine code text, and links
/// it. `arguments` are for `llc`. Also checks that the program is the same if
/// LLVM writes it as assembly text first.
pub fn compile<'a>(
    model: &TargetModel,
    tools: &Tools<'a>,
    name: &str,
    source: &str,
    arguments: &[&str],
    libraries: &[PathBuf],
) -> Program<'a> {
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
    let program = link(tools, name, &[object], libraries, &options);
    let program = program.unwrap_or_else(|error| panic!("{error}"));
    load(&tools.simulator, &program)
}

/// Links a program with those of the `libraries` that it needs, and returns its
/// path, or the linker's errors.
fn link(
    tools: &Tools,
    name: &str,
    objects: &[PathBuf],
    libraries: &[PathBuf],
    options: &[&str],
) -> Result<PathBuf, String> {
    let script = format!("{PROGRAMS}/link.ld");
    let program = tools.path(&format!("{name}.elf"));
    let mut arguments = vec!["-T", &script, "-o", program.to_str().unwrap()];
    arguments.extend(["-z", "max-page-size=0x2000"]);
    arguments.extend(options);
    arguments.extend(objects.iter().map(|path| path.to_str().unwrap()));
    arguments.push("--start-lib");
    arguments.extend(libraries.iter().map(|path| path.to_str().unwrap()));
    arguments.push("--end-lib");
    let run = tools.run("ld.lld", &arguments, &[]);
    match run.success && run.errors.is_empty() {
        true => Ok(program),
        false => Err(run.errors),
    }
}

fn load<'a>(simulator: &Simulator<'a>, program: &Path) -> Program<'a> {
    simulator.load(&fs::read(program).unwrap()).unwrap()
}

/// Calls a function and returns the contents of the result registers.
pub fn call(program: &Program, caller: &mut Caller, function: &str, arguments: &[u32]) -> Vec<u32> {
    let address = program.symbol(function).expect("is in the program");
    match caller.call(address, arguments, 1_000_000) {
        Ok(call) => call.results,
        Err(failure) => panic!("{function}{arguments:x?}: {failure}"),
    }
}

/// How many instructions a function without arguments takes.
pub fn steps_of(program: &Program, function: &str) -> u64 {
    let address = program.symbol(function).expect("is in the program");
    let call = program
        .caller()
        .with_interrupts()
        .call(address, &[], 1_000_000);
    call.unwrap_or_else(|failure| panic!("{function}: {failure}"))
        .steps
}

/// Calls a function that only returns, and says how many instructions that takes.
pub fn check_return(model: &TargetModel, tools: &Tools) -> u64 {
    let text = return_mir(model);
    let source = format!("---\nname: nothing\nbody: |\n  bb.0:\n    {text}\n...\n");
    let pass = format!("-start-before={}-asm-printer", model.names.triple);
    let program = compile(model, tools, "run.mir", &source, &[&pass], &[]);
    steps_of(&program, "nothing")
}

/// Runs `work` for each item on a few threads, and returns the results in order.
pub fn in_parallel<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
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
/// machine code of our own compiler must have no undefined values, because rules
/// rely on that, and mark exactly the registers that nobody reads. An installed
/// Clang has none of our rules.
pub fn compile_c(
    tools: &Tools,
    prefix: &str,
    files: &[PathBuf],
    options: &[&str],
) -> Vec<Result<PathBuf, String>> {
    let print = tools.print_stages();
    let print: &[&str] = match tools.installed_clang {
        Some(_) => &[],
        None => &["-mllvm", &print[0], "-mllvm", &print[1]],
    };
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
        let run = tools.try_clang(&[&arguments, print].concat(), file)?;
        if !run.success {
            // Only the errors, without the machine code.
            let errors = tools.try_clang(&arguments, file)?.errors;
            return Err(format!("{name} {options:?}: {errors}"));
        }
        if tools.installed_clang.is_none() {
            if let [first, ..] = undefined_values(&run.errors)[..] {
                return Err(format!("{name} {options:?}: undefined value: {first}"));
            }
            if let [first, ..] = &wrong_marks(&tools.abi, &run.errors)[..] {
                return Err(format!("{name} {options:?}: {first}"));
            }
        }
        set_machine_number(&object, tools.abi.elf.machine);
        Ok(object)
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

const MAX_STEPS: u64 = 500_000_000;

/// Runs programs of the target.
enum Machine {
    Simulator,
    /// QEMU knows the ISA from its own source, not from ours.
    Qemu(Qemu),
}

/// The reason that the Lanai specification gives.
const UNDEFINED_SHIFT: &str = "the shift amount in Rs2 is not from -31 to 31";
/// Easy to recognize in a wrong result, and no address of a program.
const MEANINGLESS: u128 = 0x5bad_f00d;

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

impl Machine {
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

    /// Only the simulator can act like interrupts.
    fn run(&self, tools: &Tools, program: &Path, interrupts: bool) -> Result<Exit, String> {
        match self {
            Self::Simulator => {
                let run = |simulator| {
                    let program = load(simulator, program);
                    match interrupts {
                        true => program.run_with_interrupts(MAX_STEPS),
                        false => program.run(MAX_STEPS),
                    }
                };
                let exit = match (run(&tools.simulator), &tools.installed_clang) {
                    (Err(failure), Some(clang))
                        if failure.reason == Reason::Undefined(UNDEFINED_SHIFT.into()) =>
                    {
                        clang.undefined.fetch_add(1, Ordering::Relaxed);
                        run(&clang.simulator)
                    }
                    (exit, _) => exit,
                };
                exit.map_err(|failure| failure.to_string())
            }
            Self::Qemu(qemu) => {
                set_machine_number(program, qemu.machine_number);
                let mut permissions = fs::metadata(program).unwrap().permissions();
                permissions.set_mode(0o755);
                fs::set_permissions(program, permissions).unwrap();
                let run = run_limited(Path::new(qemu.command), [program], 60)?;
                match run.status.code() {
                    Some(status) => Ok(Exit {
                        status: status as u32,
                        output: run.stdout,
                        // QEMU counts nothing, so only the simulator's numbers may be
                        // compared or written down.
                        steps: 0,
                        cycles: 0,
                        executed: HashSet::new(),
                    }),
                    None => Err(String::from_utf8_lossy(&run.stderr).into()),
                }
            }
        }
    }
}

/// Indexes of forms in the syntax table.
type Forms = BTreeSet<usize>;

/// A program to run, and what it should print.
pub struct Test {
    pub name: String,
    pub objects: Result<Vec<PathBuf>, String>,
    pub expected: Vec<u8>,
    /// What to print after a problem, such as how to repeat the test.
    pub note: String,
}

/// Runs programs in the simulator, and also in QEMU if it has the ISA. Writes
/// how many instructions each one executes, its size in bytes and its cycles, to a
/// file for `scripts/compare-quality.sh`. Returns the forms that ran in the simulator.
pub fn run_all(isa: &str, model: &TargetModel, tools: &Tools, kind: &str, tests: &[Test]) -> Forms {
    let machines = [Some(Machine::Simulator), qemu(isa).map(Machine::Qemu)];
    let mut problems = vec![];
    let forms = Mutex::new(Forms::new());
    for machine in machines.into_iter().flatten() {
        let library = machine.library(isa, tools, &format!("{kind}-"));
        // The simulator's programs stay, so that others can run them again.
        let (place, prefix) = match &machine {
            Machine::Simulator => ("the simulator", kind.to_owned()),
            Machine::Qemu(qemu) => (qemu.command, format!("{kind}-qemu")),
        };
        let found = in_parallel(tests, |test| {
            let objects = test.objects.as_ref()?;
            // Both kinds have a `crc32`, and they run at the same time.
            let name = format!("{prefix}-{}", test.name);
            let program = link(tools, &name, objects, &library, &[])?;
            let run = |interrupts| {
                let exit = machine.run(tools, &program, interrupts)?;
                if exit.status != 0 {
                    return Err(format!("exit status {}", exit.status));
                }
                let texts =
                    [&exit.output, &test.expected].map(|output| String::from_utf8_lossy(output));
                let mut lines = texts[0].lines().zip(texts[1].lines());
                match exit.output == test.expected {
                    true => {
                        let elf = ElfFile::read(&program);
                        let executed = exit.executed.iter();
                        let ran = executed.filter_map(|address| {
                            let bytes = &elf.text[(address - elf.text_address) as usize..];
                            Some(decode(model, bytes)?.0.form)
                        });
                        forms.lock().unwrap().extend(ran);
                        Ok((exit.steps, elf.text.len(), exit.cycles))
                    }
                    false => Err(format!("wrong output: {:?}", lines.find(|(a, b)| a != b))),
                }
            };
            // Google's compiler for Lanai reads below the stack pointer at the end of a
            // function, which only our own compilers must not do.
            let interrupts = tools.installed_clang.is_none();
            match (run(interrupts), &machine) {
                (Err(error), Machine::Simulator) if interrupts => Err(match run(false) {
                    Ok(_) => format!("only with interrupts: {error}"),
                    Err(same) => format!("{error}\n  without interrupts: {same}"),
                }),
                (result, _) => result,
            }
        });
        if let Machine::Simulator = machine {
            let quality = tests.iter().zip(&found).filter_map(|(test, result)| {
                let (steps, size, cycles) = result.as_ref().ok()?;
                Some(format!("{}\t{steps}\t{size}\t{cycles}\n", test.name))
            });
            tools.write(&format!("{kind}.quality"), &quality.collect::<String>());
        }
        let mistakes = tools.installed_clang.as_ref().map(|clang| clang.mistakes);
        problems.extend(tests.iter().zip(&found).filter_map(|(test, result)| {
            let is_mistake = mistakes.is_some_and(|names| names.contains(&&*test.name));
            let problem = match (result, is_mistake) {
                (Ok(_), false) => return None,
                (Err(error), true) => {
                    println!("{}, which Clang compiles wrongly: {error}", test.name);
                    return None;
                }
                (Ok(_), true) => "Clang compiles it correctly now",
                (Err(error), false) => error,
            };
            Some(format!("{} in {place}: {problem}{}", test.name, test.note))
        }));
        let good = found.iter().filter(|result| result.is_ok()).count();
        println!("{good} of {} {kind} programs run in {place}", tests.len());
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    forms.into_inner().unwrap()
}

/// Runs the programs again, compiled by the backend for Lanai that Clang has
/// from Google. It does not use our specification, so a program that goes wrong
/// can show a mistake in it. Prints which forms ran.
///
/// Its programs also shift by amounts that the manual leaves undefined, and then
/// do not use the result. Only for them, such a shift writes [`MEANINGLESS`], so
/// a program that does use it goes wrong.
pub fn check_installed_clang(isa: &str, model: &TargetModel, tools: Tools) {
    if isa != "lanai" {
        return;
    }
    let mut machine = model.machine.clone();
    for name in ["sh_rr", "sha_rr"] {
        let mut instructions = machine.isa.instructions.iter_mut();
        let instruction = instructions.find(|i| i.name == name).unwrap();
        let mut condition = None;
        for form in &mut instruction.forms {
            let is_shift = |case: &Undefined| case.reason == UNDEFINED_SHIFT;
            let index = form.undefined.iter().position(is_shift).unwrap();
            condition = Some(form.undefined.remove(index).condition);
        }
        for effect in &mut instruction.effects {
            let Effect::WriteRegister {
                register, value, ..
            } = effect
            else {
                panic!("a shift only writes registers");
            };
            // All others are flags.
            let width = if *register == register_field("rd") {
                32
            } else {
                1
            };
            let meaningless = constant(MEANINGLESS & ((1 << width) - 1), width);
            *value = select(condition.clone().unwrap(), meaningless, value.clone());
        }
    }
    let simulator = Simulator::new(&machine, &tools.abi).unwrap();
    let tools = tools.with_installed_clang(InstalledClang {
        target: "lanai",
        simulator,
        undefined: AtomicUsize::new(0),
        // - `varargs`: `va_arg` reads a pointer where the caller passed a small
        //   struct itself.
        // - `long_branch`, `debug_info`: with more than 32 KiB of variables, the
        //   address of one overwrites the value to store.
        // - `volatile_structs`: vectors on the stack are aligned to 16 bytes, but
        //   the stack only to 8, and an `or` calculates the address.
        mistakes: &[
            "varargs-O0",
            "varargs-O1",
            "varargs-O2",
            "varargs-Os",
            "long_branch-O0",
            "debug_info-O0",
            "debug_info-O1",
            "debug_info-O2",
            "debug_info-Os",
            "volatile_structs-O1",
            "volatile_structs-O2",
            "volatile_structs-Os",
        ],
    });
    let mut used = check_programs(isa, model, &tools);
    used.extend(check_embench(isa, model, &tools));
    let undefined = tools.installed_clang.unwrap().undefined.into_inner();
    println!("{undefined} programs shift by an amount that the manual leaves undefined");
    let forms = model.syntax.forms.iter().enumerate();
    let (used, unused): (Vec<_>, Vec<_>) = forms.partition(|(index, _)| used.contains(index));
    for (forms, what) in [(used, "ran"), (unused, "did not run")] {
        let names: Vec<_> = forms.iter().map(|(_, form)| &*form.form.name).collect();
        println!("{} forms {what}: {}", names.len(), names.join(" "));
    }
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

pub fn stem(file: &Path) -> &str {
    file.file_stem().unwrap().to_str().unwrap()
}

/// The programs in `tests/c`.
pub fn programs() -> Vec<PathBuf> {
    let mut files = c_files(Path::new(PROGRAMS));
    files.retain(|path| !path.ends_with("runtime.c"));
    files
}

/// Compiles programs for this machine, and returns what they print. `prefix` keeps
/// the files of parallel tests apart.
pub fn expected_output(tools: &Tools, prefix: &str, files: &[PathBuf]) -> Vec<Vec<u8>> {
    in_parallel(files, |file| {
        let program = tools.path(&format!("{prefix}{}", stem(file)));
        let options = ["-std=gnu17", "-DVB_HOST", "-O1", "-o"].map(PathBuf::from);
        let runtime = PathBuf::from(format!("{PROGRAMS}/runtime.c"));
        let files = [program.clone(), file.clone(), runtime];
        let clang = run_limited(Path::new("clang"), options.iter().chain(&files), 120).unwrap();
        let errors = String::from_utf8_lossy(&clang.stderr);
        assert!(clang.status.success(), "{file:?}: {errors}");
        let run = run_limited(&program, [""; 0], 60).unwrap();
        run.stdout
    })
}

/// Compiles the programs in `tests/c` for the target and for this machine, and
/// compares what they print.
pub fn check_programs(isa: &str, model: &TargetModel, tools: &Tools) -> Forms {
    let mut files = programs();
    if tools.installed_clang.is_some() {
        files.retain(|path| !path.ends_with("vector_layout.c"));
        println!("skipped vector_layout, which checks how our own compiler aligns vectors");
    }
    let expected = expected_output(tools, "host-", &files);
    let mut tests = vec![];
    for level in ["-O0", "-O1", "-O2", "-Os"] {
        let objects = compile_c(tools, &format!("program{level}-"), &files, &[level]);
        // Debug information must not change the program. Our compiler leaves it out,
        // but the installed one writes it into the object file.
        let options: &[&str] = match tools.installed_clang {
            None => &["-g", "-gline-tables-only"],
            Some(_) => &[],
        };
        for option in options {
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
                note: String::new(),
            });
        }
    }
    run_all(isa, model, tools, "C", &tests)
}

/// Runs the programs of Embench, which check their results themselves.
pub fn check_embench(isa: &str, model: &TargetModel, tools: &Tools) -> Forms {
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
                note: String::new(),
            });
        }
    }
    run_all(isa, model, tools, "Embench", &tests)
}
