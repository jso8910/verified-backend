//! Runs LLVM's tools and reads what they write.
use std::{
    collections::HashSet,
    env, fs,
    ops::Deref,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, atomic::AtomicUsize},
};

use cli::unseen;
use isa_abi::Abi;
use isa_spec::{
    bit::BitPattern,
    machine::word_to_bits,
    syntax::{AsmInstruction, OperandNames, Token},
};
use model::{IdiomOperand, TargetModel};
use object::{Object, ObjectSection, SectionKind, read::elf::ElfFile32};
pub use programs::{ElfFile, Run};
use sim::Simulator;

/// This computer's Clang, with a backend of its own for the ISA.
pub struct InstalledClang<'a> {
    pub target: &'static str,
    /// Its ISA has a meaning for undefined cases that the programs rely on.
    pub simulator: Simulator<'a>,
    /// How many programs needed it.
    pub undefined: AtomicUsize,
    /// The programs that ran and are in `mistakes`.
    pub excused: Mutex<HashSet<String>>,
    /// Programs that it compiles wrongly.
    pub mistakes: Vec<Mistake>,
}

/// Why a program does not count, and how it fails.
#[derive(Clone, Default)]
pub struct Excuse {
    pub why: String,
    /// The error must contain one of these. Otherwise the program fails for another
    /// reason, which may be a mistake of ours.
    pub errors: Vec<String>,
}

/// A mistake of a compiler that is not ours.
pub struct Mistake {
    /// How the programs fail.
    pub excuse: Excuse,
    pub programs: &'static [&'static str],
}

/// Those of the crate `programs`, which return errors, with functions that panic instead.
#[derive(Clone)]
pub struct Tools<'a> {
    tools: programs::Tools,
    /// If it compiles the C programs, instead of the Clang in `bin`.
    pub installed_clang: Option<Arc<InstalledClang<'a>>>,
    pub simulator: Simulator<'a>,
    /// The ABI with the machine number of the generated target.
    pub abi: Abi,
}

/// The processor time for a compilation that is known to need much more, in seconds.
const LITTLE_TIME: u32 = 5;

impl<'a> Tools<'a> {
    pub fn new(model: &'a TargetModel, machine_number: u16) -> Self {
        let mut abi = model.abi.clone();
        abi.elf.machine = machine_number;
        let path = |name| PathBuf::from(env::var_os(name).unwrap_or_else(|| panic!("no {name}")));
        let temporary = Path::new(env!("CARGO_TARGET_TMPDIR"));
        let folder = unseen::folder_for_tests(&model.machine.name, temporary);
        let directory = folder.join(&model.names.id);
        let triple = format!("{}-unknown-elf", model.names.triple);
        Self {
            tools: programs::Tools::new(path("VB_BIN"), triple, directory).unwrap(),
            installed_clang: None,
            simulator: Simulator::new(model.machine, &abi)
                .unwrap()
                .with_syntax(&model.syntax),
            abi,
        }
    }

    /// The same tools, which get only a few seconds of processor time.
    pub fn with_little_time(&self) -> Self {
        Self {
            tools: self.with_processor_time(LITTLE_TIME),
            ..self.clone()
        }
    }

    /// The same tools, but with another Clang.
    pub fn with_installed_clang(&self, clang: InstalledClang<'a>) -> Self {
        let tools = self.with_clang(Path::new("clang"), clang.target, "installed-clang");
        Self {
            tools: tools.unwrap(),
            installed_clang: Some(Arc::new(clang)),
            ..self.clone()
        }
    }

    /// Why a program does not count, if the installed Clang compiles it wrongly.
    pub fn excuse(&self, program: &str) -> Option<Excuse> {
        let clang = self.installed_clang.as_ref()?;
        let mut mistakes = clang.mistakes.iter();
        let mistake = mistakes.find(|mistake| mistake.programs.contains(&program))?;
        clang.excused.lock().unwrap().insert(program.to_owned());
        Some(mistake.excuse.clone())
    }

    pub fn write(&self, name: &str, contents: &str) -> PathBuf {
        self.tools.write(name, contents).unwrap()
    }

    /// Panics if the tool crashes or exceeds a limit.
    pub fn run(&self, tool: &str, arguments: &[&str], files: &[&Path]) -> Run {
        let run = self.try_run(tool, arguments, files);
        run.unwrap_or_else(|error| panic!("{error}"))
    }

    pub fn llvm_mc(&self, arguments: &[&str], file: &Path) -> Run {
        let triple = format!("--triple={}", self.triple());
        let arguments = [&[triple.as_str()], arguments].concat();
        self.run("llvm-mc", &arguments, &[file])
    }

    pub fn clang(&self, arguments: &[&str], file: &Path) -> Run {
        let run = self.try_clang(arguments, file);
        run.unwrap_or_else(|error| panic!("{error}"))
    }

    pub fn llc(&self, arguments: &[&str], file: &Path) -> Run {
        let run = self.try_llc(arguments, file);
        run.unwrap_or_else(|error| panic!("{error}"))
    }

    /// The options for `llc` with which reaching the limit of combining steps, or of the
    /// search for the cheapest instructions, is an error, so that our tests notice it. Users
    /// do not. One is not there if `options` have a limit of their own.
    pub fn fails_at_limit(&self, options: &[&str]) -> Vec<String> {
        let architecture = self.triple().split('-').next().unwrap();
        let limits =
            ["PostLegalizer", "cost"].map(|what| format!("-{architecture}-test-{what}-steps"));
        let is_free = |limit: &String| !options.iter().any(|option| option.starts_with(limit));
        let limits = limits.into_iter().filter(is_free);
        limits.map(|limit| format!("{limit}-error")).collect()
    }

    /// Options for `llc` that print the machine code for `undefined_values`.
    pub fn print_stages(&self) -> [String; 3] {
        let architecture = self.triple().split('-').next().unwrap();
        [
            "-print-after=instruction-select,regallocfast,virtregrewriter".into(),
            format!("-print-before={architecture}-asm-printer"),
            format!("-{architecture}-test-buffer-errors"),
        ]
    }

    /// Links object files with `.text` at `address`.
    pub fn link(&self, address: u32, arguments: &[&str], files: &[&Path], output: &Path) -> Run {
        let text = format!("-Ttext={address:#x}");
        let output = output.to_str().unwrap();
        let fixed = [&text, "--entry=0", "--error-limit=0", "-o", output];
        self.run("ld.lld", &[&fixed, arguments].concat(), files)
    }
}

impl Deref for Tools<'_> {
    type Target = programs::Tools;

    fn deref(&self) -> &programs::Tools {
        &self.tools
    }
}

/// Changes the ISA that an ELF file names.
pub fn set_machine_number(file: &Path, number: u16) {
    let mut elf = fs::read(file).unwrap();
    let number = match elf[5] {
        1 => number.to_le_bytes(),
        _ => number.to_be_bytes(),
    };
    elf[18..20].copy_from_slice(&number);
    fs::write(file, elf).unwrap();
}

/// The instruction that does nothing.
pub fn nop(model: &TargetModel) -> AsmInstruction {
    let nop = &model.idioms.nop;
    let values = nop.operands.iter().map(|operand| match operand {
        IdiomOperand::Value(value) => *value,
        IdiomOperand::Argument => panic!("it has no arguments"),
    });
    AsmInstruction {
        form: nop.form,
        operands: values.collect(),
    }
}

/// Whether an object file has any instructions.
pub fn has_code(object: &Path) -> bool {
    let bytes = fs::read(object).unwrap();
    let file = ElfFile32::<object::Endianness>::parse(&*bytes).unwrap();
    let mut sections = file.sections();
    sections.any(|section| section.kind() == SectionKind::Text && section.size() > 0)
}

/// The instructions that read or make an undefined value, in what `print_stages`
/// prints: after instructions are selected, after registers are allocated, and
/// at the end.
pub fn undefined_values(printed: &str) -> Vec<&str> {
    let stage = |title: &str| printed.matches(title).count();
    let selected = stage("# *** IR Dump After InstructionSelect ");
    let allocated = stage("# *** IR Dump After Fast Register Allocator ")
        + stage("# *** IR Dump After Virtual Register Rewriter ");
    let last = stage("# *** IR Dump Before ");
    assert_ne!(selected, 0, "no function is printed");
    assert_eq!([selected; 2], [allocated, last], "a stage is missing");
    let is_undefined = |line: &&str| {
        let mut words = line.split_whitespace();
        words.any(|word| ["undef", "IMPLICIT_DEF"].contains(&word))
    };
    printed.lines().filter(is_undefined).collect()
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
