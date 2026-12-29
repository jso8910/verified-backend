//! Runs LLVM's tools and reads what they write.
use std::{
    env,
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use isa_abi::Abi;
use isa_spec::{
    bit::BitPattern,
    machine::word_to_bits,
    syntax::{AsmInstruction, OperandNames, Token},
};
use model::TargetModel;
use object::{Object, ObjectSection, ObjectSymbol, read::elf::ElfFile32};

#[derive(Clone)]
pub struct Tools {
    /// Where the tools are.
    bin: PathBuf,
    /// What limits a tool further, before its path.
    limits: Vec<String>,
    /// For temporary files.
    directory: PathBuf,
    triple: String,
    /// The ABI with the machine number of the generated target.
    pub abi: Abi,
}

/// What a tool did.
pub struct Run {
    pub success: bool,
    pub output: String,
    pub errors: String,
}

impl Run {
    /// Panics if the tool failed or complained.
    pub fn succeeded(&self) {
        let clean = self.success && self.errors.is_empty();
        assert!(clean, "{}", self.errors);
    }

    /// Line numbers of the errors or warnings about the input `file`, with
    /// their messages.
    pub fn complaints(&self, file: &Path) -> Vec<(usize, &str)> {
        let prefix = format!("{}:", file.display());
        let lines = self.errors.lines();
        lines
            .filter_map(|line| {
                let mut parts = line.strip_prefix(&prefix)?.splitn(3, ':');
                let number = parts.next()?.parse().ok()?;
                Some((number, parts.nth(1)?.trim()))
            })
            .collect()
    }
}

/// The most data that a program may have, in bytes.
const MEMORY: u64 = 4 << 30;

/// The processor time for a compilation that is known to need much more, in seconds.
const LITTLE_TIME: u32 = 5;

/// Runs a program that must neither use up the computer's memory nor run
/// forever. If it does, this is an error that names the program and its
/// arguments, and so the file that it was working on.
///
/// The limit is for data and not for addresses, because QEMU reserves 4 GB of
/// addresses for a 32-bit program without using them.
pub fn run_limited<A: AsRef<OsStr>>(
    program: &Path,
    arguments: impl IntoIterator<Item = A>,
    seconds: u32,
) -> Result<Output, String> {
    let mut command = Command::new("timeout");
    // Finding the names for LLVM's stack traces takes longer than all the rest.
    command.env("LLVM_DISABLE_SYMBOLIZATION", "1");
    command.args([
        "--kill-after=5",
        &seconds.to_string(),
        "prlimit",
        "--core=0",
    ]);
    command.arg(format!("--data={MEMORY}")).arg(program);
    command.args(arguments);
    let output = command.output().map_err(|error| error.to_string())?;
    // `timeout` ends with this status only if the time is over.
    match output.status.code() {
        Some(124 | 137) => Err(format!("more than {seconds} seconds: {command:?}")),
        _ => Ok(output),
    }
}

#[test]
fn programs_have_limits() {
    let shell = |script, seconds| run_limited(Path::new("sh"), ["-c", script], seconds);
    let limits = shell("ulimit -d; ulimit -c", 10).unwrap();
    assert_eq!(limits.stdout, format!("{}\n0\n", MEMORY >> 10).as_bytes());
    let error = shell("sleep 9", 1).unwrap_err();
    assert!(error.starts_with("more than 1 seconds") && error.contains("sleep 9"));
    // A program that a signal ends has not used up its time.
    let killed = shell("kill -KILL $$", 10).unwrap();
    assert_eq!(killed.status.code(), None);
    // The same way as `Tools::with_little_time` does it.
    let busy = ["--cpu=1", "sh", "-c", "while :; do :; done"];
    let stopped = run_limited(Path::new("prlimit"), busy, 60).unwrap();
    assert_eq!(stopped.status.code(), None);
}

impl Tools {
    pub fn new(model: &TargetModel, machine_number: u16) -> Self {
        let mut abi = model.abi.clone();
        abi.elf.machine = machine_number;
        let path = |name| PathBuf::from(env::var_os(name).unwrap_or_else(|| panic!("no {name}")));
        let directory = Path::new(env!("CARGO_TARGET_TMPDIR")).join(&model.names.id);
        fs::create_dir_all(&directory).unwrap();
        Self {
            bin: path("VB_BIN"),
            limits: vec![],
            directory,
            triple: format!("{}-unknown-elf", model.names.triple),
            abi,
        }
    }

    /// The same tools, which get only a few seconds of processor time. Unlike the time
    /// on the clock, this does not depend on what else the computer does.
    pub fn with_little_time(&self) -> Self {
        let limits = ["prlimit".to_owned(), format!("--cpu={LITTLE_TIME}")];
        Self {
            limits: limits.to_vec(),
            ..self.clone()
        }
    }

    /// The path of a temporary file.
    pub fn path(&self, name: &str) -> PathBuf {
        self.directory.join(name)
    }

    pub fn write(&self, name: &str, contents: &str) -> PathBuf {
        let path = self.path(name);
        fs::write(&path, contents).unwrap();
        path
    }

    /// Panics if the tool crashes or exceeds a limit.
    pub fn run(&self, tool: &str, arguments: &[&str], files: &[&Path]) -> Run {
        let run = self.try_run(tool, arguments, files);
        run.unwrap_or_else(|error| panic!("{error}"))
    }

    /// Returns an error if the tool crashes or exceeds a limit.
    pub fn try_run(&self, tool: &str, arguments: &[&str], files: &[&Path]) -> Result<Run, String> {
        let path = self.bin.join(tool);
        let mut command: Vec<_> = self.limits.iter().map(OsStr::new).collect();
        command.push(path.as_os_str());
        command.extend(arguments.iter().map(OsStr::new));
        command.extend(files.iter().map(|file| file.as_os_str()));
        let output = run_limited(Path::new(command[0]), &command[1..], 120)?;
        let text = |bytes| String::from_utf8(bytes).unwrap();
        let run = Run {
            success: output.status.success(),
            output: text(output.stdout),
            errors: text(output.stderr),
        };
        // LLVM can print an error and crash later. Only its verifier ends with a
        // signal on purpose.
        let is_verifier = run.errors.contains("*** Bad machine code");
        let crashed = output.status.code().is_none() && !is_verifier;
        match crashed {
            true => Err(format!(
                "{tool} {files:?} crashed, {}: {}",
                output.status, run.errors
            )),
            false => Ok(run),
        }
    }

    pub fn llvm_mc(&self, arguments: &[&str], file: &Path) -> Run {
        let triple = format!("--triple={}", self.triple);
        let arguments = [&[triple.as_str()], arguments].concat();
        self.run("llvm-mc", &arguments, &[file])
    }

    pub fn clang(&self, arguments: &[&str], file: &Path) -> Run {
        let run = self.try_clang(arguments, file);
        run.unwrap_or_else(|error| panic!("{error}"))
    }

    /// Returns an error if Clang crashes.
    pub fn try_clang(&self, arguments: &[&str], file: &Path) -> Result<Run, String> {
        let triple = format!("--target={}", self.triple);
        let arguments = [&[triple.as_str()], arguments].concat();
        self.try_run("clang", &arguments, &[file])
    }

    pub fn llc(&self, arguments: &[&str], file: &Path) -> Run {
        let triple = format!("-mtriple={}", self.triple);
        let arguments = [&[triple.as_str()], arguments].concat();
        self.run("llc", &arguments, &[file])
    }

    /// Links object files with `.text` at `address`.
    pub fn link(&self, address: u32, arguments: &[&str], files: &[&Path], output: &Path) -> Run {
        let text = format!("-Ttext={address:#x}");
        let output = output.to_str().unwrap();
        let fixed = [&text, "--entry=0", "--error-limit=0", "-o", output];
        self.run("ld.lld", &[&fixed, arguments].concat(), files)
    }
}

pub struct ElfFile {
    pub text: Vec<u8>,
    pub flags: u32,
    /// How many relocations `.text` has.
    pub relocations: usize,
    pub machine: u16,
    pub big_endian: bool,
    pub symbols: Vec<String>,
}

impl ElfFile {
    pub fn read(path: &Path) -> Self {
        let data = fs::read(path).unwrap();
        let elf = ElfFile32::<object::Endianness>::parse(&*data).unwrap();
        let text = elf.section_by_name(".text").expect("has .text");
        let big_endian = data[5] == 2;
        let machine_bytes = [data[18], data[19]];
        let machine = if big_endian {
            u16::from_be_bytes(machine_bytes)
        } else {
            u16::from_le_bytes(machine_bytes)
        };
        let symbols = elf
            .symbols()
            .filter_map(|symbol| symbol.name().ok().map(str::to_owned))
            .collect();
        Self {
            text: text.data().unwrap().to_vec(),
            flags: elf.elf_header().e_flags.get(elf.endian()).0,
            relocations: text.relocations().count(),
            machine,
            big_endian,
            symbols,
        }
    }
}

/// The instruction at the start of `bytes` and its size, according to the ISA's
/// syntax table.
pub fn decode(model: &TargetModel, bytes: &[u8]) -> Option<(AsmInstruction, usize)> {
    let mut sizes: Vec<usize> = model.instructions.iter().map(|i| i.size.into()).collect();
    sizes.sort_unstable();
    sizes.dedup();
    sizes.into_iter().find_map(|size| {
        let bits = model
            .machine
            .instruction_endianness
            .bits_from_bytes(bytes.get(..size)?);
        let word = BitPattern::new(bits).to_int() as u64;
        let instruction = model.syntax.decode(word, 8 * size).ok()?;
        Some((instruction, size))
    })
}

/// The bytes of instruction `word` of a form.
pub fn stored(model: &TargetModel, form: usize, word: u64) -> Vec<u8> {
    let bits = word_to_bits(word.into(), 8 * usize::from(model.instructions[form].size));
    let order = model.machine.instruction_endianness;
    order.bytes_from_bits(&bits).unwrap()
}

/// Prints an instruction as assembly. `text` belongs to its form or an alias.
pub fn print(model: &TargetModel, text: &[Token], instruction: &AsmInstruction) -> String {
    let prefix = &model.syntax.syntax.immediate_prefix;
    let names = OperandNames {
        register: &|number| {
            let mut roles = model.abi.registers.roles.iter();
            let role = roles.find(|role| u32::from(role.register.identifier) == number);
            role.map(|role| role.name.clone())
        },
        target: &|distance| format!("{prefix}{distance}"),
    };
    model.syntax.format_as(text, instruction, &names).unwrap()
}
