//! Runs compiled functions and C programs in the simulator.
use std::{
    collections::BTreeSet,
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use isa_spec::{
    instruction_semantics::{Effect, constant, register_field, select},
    isa_specification::Undefined,
    machine::Endianness,
};
use model::TargetModel;
use sim::{Caller, Exit, Options, Program, Reason, Simulator};

use crate::{
    benchmark,
    codegen::return_mir,
    tools::{
        ElfFile, Excuse, InstalledClang, Mistake, Tools, decode, has_code, run_limited,
        set_machine_number, undefined_values,
    },
    unread::wrong_marks,
};

pub const PROGRAMS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/c");
/// A small C library for the programs that others wrote.
const LIBC: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/libc");

/// Compiles a file of LLVM's assembly language or machine code text, and links
/// it. `arguments` are for `llc`. Also checks that the program is the same if
/// LLVM writes it as assembly text first.
pub fn compile<'a>(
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
    link_functions(tools, name, &[object], libraries)
}

/// Links functions that the tests call one by one, so there is no program to start.
pub fn link_functions<'a>(
    tools: &Tools<'a>,
    name: &str,
    objects: &[PathBuf],
    libraries: &[PathBuf],
) -> Program<'a> {
    let options = ["--entry=0", "--defsym=main=0"];
    let program = link(tools, name, objects, libraries, &options);
    load(&tools.simulator, &program)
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
    let program = try_link(tools, name, objects, libraries, options);
    program.unwrap_or_else(|error| panic!("{error}"))
}

/// Like `link`, but returns the linker's errors.
fn try_link(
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
    let run = tools.try_run("ld.lld", &arguments, &[])?;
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
    let program = compile(tools, "run.mir", &source, &[&pass], &[]);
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

/// Compiles C files, and returns the errors of those that fail.
pub fn compile_c(
    tools: &Tools,
    prefix: &str,
    files: &[PathBuf],
    options: &[&str],
) -> Vec<Result<PathBuf, String>> {
    in_parallel(files, |file| {
        let model: &[&str] = match stem(file) {
            "long_branch" => &FAR_CALLS,
            _ => &[],
        };
        compile_file(tools, prefix, file, &[options, model].concat())
    })
}

/// Compiles a C file with Clang. The files that programs include are those of the
/// small C library. The machine code of our own compiler must have no undefined
/// values, because rules rely on that, and mark exactly the registers that nobody
/// reads. An installed Clang has none of our rules.
pub fn compile_file(
    tools: &Tools,
    prefix: &str,
    file: &Path,
    options: &[&str],
) -> Result<PathBuf, String> {
    let compile = |options: &[&str]| run_clang(tools, prefix, file, options);
    if tools.installed_clang.is_some() {
        return compile(options).map(|(object, _)| object);
    }
    let print = tools.print_stages();
    let print = print.each_ref().map(|option| ["-mllvm", option]).concat();
    let (object, printed) = match compile(&[options, &print].concat()) {
        Ok(result) => result,
        // Only the errors, without the machine code.
        Err(with_print) => {
            let only_print = || {
                let last = with_print.lines().last().unwrap_or_default();
                format!("it only compiles without printing: {last}")
            };
            return Err(compile(options).err().unwrap_or_else(only_print));
        }
    };
    // Some programs of others have files with only data.
    if !has_code(&object) {
        return Ok(object);
    }
    let undefined = undefined_values(&printed).into_iter();
    let undefined = undefined.map(|line| format!("undefined value: {line}"));
    match undefined.chain(wrong_marks(&tools.abi, &printed)).next() {
        None => Ok(object),
        Some(first) => Err(format!("{} {options:?}: {first}", file.display())),
    }
}

/// Compiles a C file, and returns the object file and the messages of Clang.
fn run_clang(
    tools: &Tools,
    prefix: &str,
    file: &Path,
    options: &[&str],
) -> Result<(PathBuf, String), String> {
    let name = stem(file);
    let object = tools.path(&format!("{prefix}{name}.o"));
    let include = format!("-I{LIBC}/include");
    // Clang ignores options such as -fno-builtin-abs if it finds -ffreestanding,
    // even before -fhosted.
    let environment = match options.contains(&"-fhosted") {
        true => "-fhosted",
        false => "-ffreestanding",
    };
    let arguments = [
        "-std=gnu17",
        environment,
        "-ffunction-sections",
        // Otherwise a crash leaves files in the system's temporary directory.
        "-fno-crash-diagnostics",
        "-c",
        "-o",
        object.to_str().unwrap(),
    ];
    let run = tools.try_clang(&[&arguments, options, &[&include]].concat(), file)?;
    if !run.success {
        return Err(run.errors);
    }
    if tools.installed_clang.is_some() {
        set_machine_number(&object, tools.abi.elf.machine);
    }
    Ok((object, run.errors))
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

/// The functions that compiled code can call: those in `runtime.c`, the small C
/// library, and LLVM's compiler-rt. `prefix` keeps the files of parallel tests apart, and `options`
/// are for Clang.
pub fn library(tools: &Tools, prefix: &str, options: &[&str]) -> Vec<PathBuf> {
    let builtins = source("VB_ROOT", "llvm-verified-backend").join("compiler-rt/lib/builtins");
    let list = fs::read_to_string(format!("{PROGRAMS}/builtins.txt")).unwrap();
    let mut files: Vec<_> = list.lines().map(|name| builtins.join(name)).collect();
    files.push(format!("{PROGRAMS}/runtime.c").into());
    files.extend(c_files(Path::new(LIBC)));
    let objects = compile_c(tools, prefix, &files, &[&["-O2"], options].concat());
    objects
        .into_iter()
        .map(|object| object.unwrap_or_else(|error| panic!("{error}")))
        .collect()
}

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

/// How many instructions a program may run, unless it is known to need more.
pub const USUAL_STEPS: u64 = 500_000_000;

/// The limits for programs that are known to run long. All others get less, so that
/// a program that hangs stops soon.
const LARGE: Options = Options {
    max_steps: 4_000_000_000,
    max_time: Duration::from_secs(45 * 60),
    records_executed: false,
    has_interrupts: false,
};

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
    fn run(
        &self,
        tools: &Tools,
        program: &Path,
        is_large: bool,
        interrupts: bool,
    ) -> Result<Exit, String> {
        match self {
            Self::Simulator => {
                let mut options = match is_large {
                    true => LARGE,
                    false => Options::steps(USUAL_STEPS),
                };
                options.records_executed = tools.installed_clang.is_some();
                options.has_interrupts = interrupts;
                let run = |simulator| load(simulator, program).run_with(options);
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
                        executed: None,
                        cycles: 0,
                    }),
                    None => Err(String::from_utf8_lossy(&run.stderr).into()),
                }
            }
        }
    }
}

/// A program to run.
pub struct Test {
    pub name: String,
    pub objects: Result<Vec<PathBuf>, String>,
    /// What it should print, if that matters, or why this is not known.
    pub expected: Option<Result<Vec<u8>, String>>,
    /// For the linker.
    pub options: &'static [&'static str],
    /// Whether the simulator gives it more instructions.
    pub is_large: bool,
    /// For a program that does not count. It must fail in the known way, so that the
    /// list of these programs stays true.
    pub excuse: Option<Excuse>,
    /// What to print after a problem, such as how to repeat the test.
    pub note: String,
}

/// Why a program failed.
struct Failure {
    error: String,
    /// What it did in a second run without interrupts, if there was one.
    without_interrupts: Option<Result<(), String>>,
}

impl From<String> for Failure {
    fn from(error: String) -> Self {
        Self {
            error,
            without_interrupts: None,
        }
    }
}

impl Failure {
    fn message(&self) -> String {
        let error = &self.error;
        match &self.without_interrupts {
            None => error.clone(),
            Some(Ok(())) => format!("only with interrupts: {error}"),
            Some(Err(same)) => format!("{error}\n  without interrupts: {same}"),
        }
    }

    /// Whether every run failed in a listed way. One that works without interrupts
    /// shows a mistake of ours that the list does not know.
    fn is_known(&self, excuse: &Excuse) -> bool {
        let is_listed = |error: &str| excuse.errors.iter().any(|known| has_text(error, known));
        let is_same = match &self.without_interrupts {
            None => true,
            Some(Ok(())) => false,
            Some(Err(error)) => is_listed(error),
        };
        is_same && is_listed(&self.error)
    }
}

impl Test {
    /// Checks how the program ended.
    fn check(&self, exit: &Exit) -> Result<(), String> {
        if exit.status != 0 {
            return Err(format!("exit status {}", exit.status));
        }
        let Some(expected) = &self.expected else {
            return Ok(());
        };
        let expected = expected.as_ref()?;
        if *expected == exit.output {
            return Ok(());
        }
        let texts = [&exit.output, expected].map(|text| String::from_utf8_lossy(text));
        let mut lines = texts[0].lines().zip(texts[1].lines());
        let different = lines.find(|(a, b)| a != b);
        Err(format!("wrong output: {different:?}"))
    }

    /// What to report about a result, if anything.
    fn problem<T>(&self, result: &Result<T, Failure>) -> Option<String> {
        match (result, &self.excuse) {
            (Err(failure), None) => Some(failure.message()),
            (Ok(_), Some(excuse)) => Some(format!("it works. {}", excuse.why)),
            (Err(failure), Some(excuse)) => (!failure.is_known(excuse))
                .then(|| format!("another error than listed: {}", failure.message())),
            (Ok(_), None) => None,
        }
    }
}

/// Whether an error contains a text. The number at the end of a text must be the
/// whole number in the error, so that exit status 1 is not also 134.
fn has_text(error: &str, text: &str) -> bool {
    let ends_in_digit = |text: &str| text.ends_with(|c: char| c.is_ascii_digit());
    error.match_indices(text).any(|(start, _)| {
        let rest = &error[start + text.len()..];
        !(ends_in_digit(text) && rest.starts_with(|c: char| c.is_ascii_digit()))
    })
}

#[test]
fn bad_results_are_problems() {
    let excuse = Excuse {
        why: "Left out: a reason".to_owned(),
        errors: ["no such thing", "exit status 134"]
            .map(String::from)
            .to_vec(),
    };
    let test = |expected: Option<&[u8]>, is_listed: bool| Test {
        name: String::new(),
        objects: Ok(vec![]),
        expected: expected.map(|output| Ok(output.to_vec())),
        options: &[],
        is_large: false,
        excuse: is_listed.then(|| excuse.clone()),
        note: String::new(),
    };
    let problem = |test: Test, status: u32| {
        let exit = Exit {
            status,
            output: b"1\n2\n".to_vec(),
            steps: 0,
            cycles: 0,
            executed: None,
        };
        test.problem(&test.check(&exit).map_err(Failure::from))
    };
    assert_eq!(problem(test(None, false), 0), None);
    assert_eq!(problem(test(Some(b"1\n2\n"), false), 0), None);
    let status = Some("exit status 134".to_owned());
    assert_eq!(problem(test(None, false), 134), status);
    assert_eq!(problem(test(Some(b"1\n2\n"), false), 134), status);
    for wrong in [b"1\n3\n".as_slice(), b"1\n", b"1\n2\n3\n", b""] {
        let found = problem(test(Some(wrong), false), 0).unwrap();
        assert!(found.starts_with("wrong output"), "{found}");
    }
    // Without a result of the host, nothing says that the output is right.
    let mut unknown = test(Some(b""), false);
    unknown.expected = Some(Err("the host failed".to_owned()));
    assert_eq!(problem(unknown, 0), Some("the host failed".to_owned()));
    // A listed program must fail in the known way.
    assert_eq!(problem(test(None, true), 134), None);
    for status in [1, 2, 13, 1341] {
        let other = format!("another error than listed: exit status {status}");
        assert_eq!(problem(test(None, true), status), Some(other));
    }
    let works = Some("it works. Left out: a reason".to_owned());
    assert_eq!(problem(test(None, true), 0), works);
    // The same must also happen without interrupts.
    let twice = |is_listed, first: &str, second: Result<(), &str>| {
        let failure = Failure {
            error: first.to_owned(),
            without_interrupts: Some(second.map_err(str::to_owned)),
        };
        test(None, is_listed).problem::<()>(&Err(failure))
    };
    let (known, new) = ("exit status 134", "the stack pointer is not aligned");
    assert_eq!(twice(true, known, Err(known)), None);
    assert_eq!(twice(true, known, Err("no such thing")), None);
    for (first, second, message) in [
        (known, Ok(()), format!("only with interrupts: {known}")),
        (new, Ok(()), format!("only with interrupts: {new}")),
        (
            new,
            Err(known),
            format!("{new}\n  without interrupts: {known}"),
        ),
        (
            known,
            Err(new),
            format!("{known}\n  without interrupts: {new}"),
        ),
    ] {
        assert_eq!(twice(false, first, second), Some(message.clone()));
        let other = format!("another error than listed: {message}");
        assert_eq!(twice(true, first, second), Some(other));
    }
}

/// The line of an error message that says most.
fn first_line(problem: &str) -> &str {
    let mut lines = problem.lines();
    let says_most = |line: &&str| line.contains("error: ") || line.contains("Assertion `");
    let first = problem.lines().next().unwrap_or_default();
    match lines.find(says_most) {
        Some(line) if !says_most(&first) => line,
        _ => first,
    }
}

/// Indexes of forms in the syntax table.
type Forms = BTreeSet<usize>;

/// Runs programs in the simulator, and also in QEMU if it has the ISA. Writes
/// how many instructions each one executes, its size in bytes, its cycles
/// and the seconds that the simulator needs, to a file for
/// `scripts/compare-quality.sh`. Returns the forms that ran in the simulator, if
/// the installed Clang compiled them.
pub fn run_all(isa: &str, model: &TargetModel, tools: &Tools, kind: &str, tests: &[Test]) -> Forms {
    let machines = [Some(Machine::Simulator), qemu(isa).map(Machine::Qemu)];
    let mut problems = vec![];
    let forms = Mutex::new(Forms::new());
    for machine in machines.into_iter().flatten() {
        // Left-out programs may have undefined behavior, so they can work in one
        // machine by accident. Only the simulator decides.
        let tests: Vec<_> = match &machine {
            Machine::Simulator => tests.iter().collect(),
            Machine::Qemu(_) => tests.iter().filter(|t| t.excuse.is_none()).collect(),
        };
        let library = machine.library(isa, tools, &format!("{kind}-"));
        // The simulator's programs stay, so that others can run them again.
        let (place, prefix) = match &machine {
            Machine::Simulator => ("the simulator", kind.to_owned()),
            Machine::Qemu(qemu) => (qemu.command, format!("{kind}-qemu")),
        };
        let found = in_parallel(&tests, |test| {
            let objects = test.objects.clone()?;
            // Two sets can have a program with the same name, and run at the same time.
            let name = format!("{prefix}-{}", test.name);
            let program = try_link(tools, &name, &objects, &library, test.options)?;
            let run = |interrupts| {
                let start = Instant::now();
                let exit = machine.run(tools, &program, test.is_large, interrupts)?;
                let seconds = start.elapsed().as_secs_f64();
                test.check(&exit)?;
                let elf = ElfFile::read(&program);
                let ran = exit.executed.iter().flatten().filter_map(|address| {
                    let bytes = &elf.text[(address - elf.text_address) as usize..];
                    Some(decode(model, bytes)?.0.form)
                });
                forms.lock().unwrap().extend(ran);
                Ok((exit.steps, elf.text.len(), exit.cycles, seconds))
            };
            // Google's compiler for Lanai reads below the stack pointer at the end of a
            // function, which only our own compilers must not do.
            let interrupts = tools.installed_clang.is_none();
            run(interrupts).map_err(|error| Failure {
                error,
                without_interrupts: (interrupts && matches!(machine, Machine::Simulator))
                    .then(|| run(false).map(|_| ())),
            })
        });
        if let Machine::Simulator = machine {
            let quality = tests.iter().zip(&found).filter_map(|(test, result)| {
                let (steps, size, cycles, seconds) = result.as_ref().ok()?;
                let name = &test.name;
                Some(format!("{name}\t{steps}\t{size}\t{cycles}\t{seconds:.3}\n"))
            });
            tools.write(&format!("{kind}.quality"), &quality.collect::<String>());
        }
        problems.extend(tests.iter().zip(&found).filter_map(|(test, result)| {
            let problem = test.problem(result)?;
            Some((format!("{} in {place}: {problem}", test.name), &*test.note))
        }));
        let should_run = tests.iter().zip(&found).filter(|(t, _)| t.excuse.is_none());
        let good = should_run
            .clone()
            .filter(|(_, result)| result.is_ok())
            .count();
        println!(
            "{good} of {} {kind} programs run in {place}",
            should_run.count()
        );
    }
    let lines = |shorten: fn(&str) -> &str| {
        let problems = problems.iter();
        let problems = problems.map(|(problem, note)| format!("{}{note}", shorten(problem)));
        problems.collect::<Vec<_>>().join("\n")
    };
    let all = tools.write(&format!("{kind}.problems"), &lines(|problem| problem));
    let first = lines(first_line);
    assert!(
        problems.is_empty(),
        "{first}\nEverything: {}",
        all.display()
    );
    forms.into_inner().unwrap()
}

/// Runs the programs again, compiled by the backend for Lanai that Clang has
/// from Google. It does not use our specification, so a program that goes wrong
/// can show a mistake in it. Prints which forms ran.
///
/// Its programs also shift by amounts that the manual leaves undefined, and then
/// do not use the result. Only for them, such a shift writes [`MEANINGLESS`], so
/// a program that does use it goes wrong.
pub fn check_installed_clang(isa: &str, model: &TargetModel, tools: &Tools) {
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
    // The errors name the first line that is wrong, but not the wrong value if that
    // can be an address.
    let mistake = |why: &str, errors: &[&str], programs| Mistake {
        excuse: Excuse {
            why: format!("Clang compiles it wrongly: {why}"),
            errors: errors.iter().map(|error| error.to_string()).collect(),
        },
        programs,
    };
    let simulator = Simulator::new(&machine, &tools.abi).unwrap();
    let tools = tools.with_installed_clang(InstalledClang {
        target: "lanai",
        simulator,
        undefined: AtomicUsize::new(0),
        excused: Mutex::default(),
        mistakes: vec![
            mistake(
                "`va_arg` reads a pointer where the caller passed a small struct itself",
                &[r#", "e85651c2"))"#],
                &["varargs-O0", "varargs-O1", "varargs-O2", "varargs-Os"],
            ),
            mistake(
                "`va_arg` rounds the address of a 64-bit argument up to a multiple of 8, but the \
                 caller does not",
                &["exit status 134"],
                &[
                    "library_wide-O0",
                    "library_wide-O1",
                    "library_wide-O2",
                    "library_wide-Os",
                ],
            ),
            mistake(
                "with more than 32 KiB of variables, the distance of one from the frame pointer \
                 overwrites the value to store",
                &[r#", "a605d15b"))"#, r#", "0000026b"))"#],
                &[
                    "long_branch-O0",
                    "debug_info-O0",
                    "debug_info-O1",
                    "debug_info-O2",
                    "debug_info-Os",
                ],
            ),
            mistake(
                "vectors on the stack are aligned to 16 bytes, but the stack only to 8, and an \
                 `or` calculates the address",
                &[r#"(("halves_5 "#, r#"(("words_5 "#, r#"(("words_4 "#],
                &[
                    "volatile_structs-O1",
                    "volatile_structs-O2",
                    "volatile_structs-Os",
                ],
            ),
        ],
    });
    let mut used = check_programs(isa, model, &tools);
    used.extend(check_embench(isa, model, &tools));
    let clang = tools.installed_clang.unwrap();
    let excused = clang.excused.lock().unwrap();
    let mut listed = clang.mistakes.iter().flat_map(|mistake| mistake.programs);
    let unknown = listed.find(|name| !excused.contains(**name));
    assert_eq!(unknown, None, "no program has this name");
    let undefined = clang.undefined.load(Ordering::Relaxed);
    println!("{undefined} programs shift by an amount that the manual leaves undefined");
    let forms = model.syntax.forms.iter().enumerate();
    let (used, unused): (Vec<_>, Vec<_>) = forms.partition(|(index, _)| used.contains(index));
    for (forms, what) in [(used, "ran"), (unused, "did not run")] {
        let names: Vec<_> = forms.iter().map(|(_, form)| &*form.form.name).collect();
        println!("{} forms {what}: {}", names.len(), names.join(" "));
    }
}

/// The entries of a directory, sorted.
pub fn entries(directory: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(directory);
    let entries = entries.unwrap_or_else(|error| panic!("{}: {error}", directory.display()));
    let mut paths: Vec<_> = entries.map(|entry| entry.unwrap().path()).collect();
    paths.sort();
    paths
}

pub fn c_files(directory: &Path) -> Vec<PathBuf> {
    let mut files = entries(directory);
    files.retain(|path| path.extension().is_some_and(|extension| extension == "c"));
    files
}

pub fn stem(file: &Path) -> &str {
    file.file_stem().unwrap().to_str().unwrap()
}

/// Compiles C files for this machine, runs the program and returns what it prints.
pub fn host_output(
    tools: &Tools,
    name: &str,
    files: &[PathBuf],
    options: &[&str],
) -> Result<Vec<u8>, String> {
    let program = tools.path(&format!("host-{name}"));
    let runtime = format!("{PROGRAMS}/runtime.c");
    let mut arguments = vec!["-std=gnu17", "-DVB_HOST", "-O1", "-w"];
    arguments.extend(options);
    arguments.extend(files.iter().map(|file| file.to_str().unwrap()));
    arguments.extend([&runtime, "-lm", "-o", program.to_str().unwrap()]);
    let clang = run_limited(Path::new("clang"), arguments, 120)?;
    if !clang.status.success() {
        let errors = String::from_utf8_lossy(&clang.stderr);
        return Err(format!("on this machine: {errors}"));
    }
    let run = run_limited(&program, [""; 0], 60)?;
    match run.status.success() {
        true => Ok(run.stdout),
        false => Err(format!("on this machine: {}", run.status)),
    }
}

/// The programs in `tests/c`.
pub fn programs() -> Vec<PathBuf> {
    let mut files = c_files(Path::new(PROGRAMS));
    files.retain(|path| !path.ends_with("runtime.c"));
    files
}

/// What programs print on this machine. `prefix` keeps the files of parallel tests
/// apart.
pub fn expected_output(
    tools: &Tools,
    prefix: &str,
    files: &[PathBuf],
) -> Vec<Result<Vec<u8>, String>> {
    in_parallel(files, |file| {
        let name = format!("{prefix}{}", stem(file));
        host_output(tools, &name, std::slice::from_ref(file), &[])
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
    let expected = expected_output(tools, "", &files);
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
            let name = format!("{}{level}", stem(file));
            tests.push(Test {
                excuse: tools.excuse(&name),
                name,
                objects: object.map(|object| vec![object]),
                expected: Some(expected.clone()),
                options: &[],
                is_large: false,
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
    let include = format!("-I{}", support.display());
    let mut programs = benchmark::programs("Embench");
    let mut listed: Vec<_> = programs.iter().map(|program| program.name).collect();
    listed.sort();
    let mut present = entries(&sources);
    present.retain(|path| path.is_dir());
    let present: Vec<_> = present.iter().map(|path| stem(path)).collect();
    assert_eq!(listed, present, "tests/benchmark.txt has other programs");
    if model.machine.data_endianness == Endianness::Big {
        programs.retain(|program| {
            if program.only_little_endian {
                println!(
                    "skipped {}, which is only for little-endian machines",
                    program.name
                );
            }
            !program.only_little_endian
        });
    }
    let common = [
        own.join("board.c"),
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
            &include,
        ];
        let compile = |prefix: &str, files: &[PathBuf]| {
            let prefix = format!("embench{level}-{prefix}");
            let objects = compile_c(tools, &prefix, files, &options);
            objects.into_iter().collect::<Result<Vec<_>, _>>()
        };
        let common = compile("", &common).unwrap();
        for program in &programs {
            let name = program.name;
            let objects = compile(&format!("{name}-"), &c_files(&sources.join(name)));
            let name = format!("{name}{level}");
            tests.push(Test {
                excuse: tools.excuse(&name),
                name,
                objects: objects.map(|objects| [objects, common.clone()].concat()),
                expected: Some(Ok(vec![])),
                options: &[],
                is_large: false,
                note: String::new(),
            });
        }
    }
    run_all(isa, model, tools, "Embench", &tests)
}
