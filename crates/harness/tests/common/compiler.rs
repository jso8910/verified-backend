//! A stand-in for LLVM: `stand-in.sh` builds a compiler at once, which writes the names of
//! all rules as the assembly. The linker always makes the same program for RV32IM.
use std::{
    fs,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
};

use harness::Compiler;
use model::TargetModel;

/// One of `tests/c`. Which one does not matter.
pub const PROGRAM: &str = "crc32";

/// The machine number of the programs for the processor with this one. They differ, as with the
/// real compiler.
pub fn machine_number(processor: u16) -> u16 {
    processor ^ 0x7600
}

pub struct StandIn {
    pub compiler: Compiler,
    /// `stand-in.sh` says what is here.
    pub place: PathBuf,
}

impl StandIn {
    pub fn new(model: &TargetModel, place: &Path) -> Self {
        Self::with_build(model, place, None)
    }

    /// Without `build`, that is a folder in `place`.
    pub fn with_build(model: &TargetModel, place: &Path, build: Option<PathBuf>) -> Self {
        fs::create_dir_all(place).unwrap();
        let place = place.canonicalize().unwrap();
        let data = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../sim/tests/data"));
        // A copy, so that the script finds the files of this test.
        let script = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../harness/tests/common/stand-in.sh"
        );
        fs::copy(script, place.join("stand-in.sh")).unwrap();
        for name in ["build.sh", "library", "clang", "ld.lld"] {
            symlink("stand-in.sh", place.join(name)).unwrap();
        }
        let mut program = fs::read(data.join("program.elf")).unwrap();
        // It ends with 42, and ours have to end with 0: `li a4, 42` becomes `li a4, 0`.
        let [old, new] = [0x02a0_0713_u32, 0x0000_0713].map(u32::to_le_bytes);
        let mut words = program.chunks_exact_mut(4).filter(|word| **word == old);
        words.next().unwrap().copy_from_slice(&new);
        assert!(words.next().is_none());
        let number = machine_number(u16::from_le_bytes([program[18], program[19]]));
        program[18..20].copy_from_slice(&number.to_le_bytes());
        fs::write(place.join("program"), program).unwrap();
        fs::copy(data.join("program.out"), place.join("output")).unwrap();
        let [script, output] = ["build.sh", "output"].map(|name| place.join(name));
        let build = build.unwrap_or_else(|| place.join("build"));
        let to = build.clone();
        let compiler = Compiler {
            machine_number: machine_number(model.abi.elf.machine),
            source: place.join("source"),
            build,
            command: Arc::new(move |targets| {
                let mut command = Command::new(&script);
                command.arg(targets).arg(&to);
                command
            }),
            expected: Arc::new(move |_, _| fs::read(&output).map_err(|error| error.to_string())),
        };
        Self { compiler, place }
    }

    /// Writes one of the files that change what the stand-in does.
    pub fn write(&self, name: &str, text: impl AsRef<[u8]>) {
        fs::write(self.place.join(name), text).unwrap();
    }

    pub fn remove(&self, name: &str) {
        fs::remove_file(self.place.join(name)).unwrap();
    }

    /// The process numbers of all builds that have begun.
    pub fn builds(&self) -> Vec<String> {
        let builds = fs::read_to_string(self.place.join("builds")).unwrap_or_default();
        builds.lines().map(str::to_owned).collect()
    }
}

pub fn rv32im() -> &'static TargetModel<'static> {
    let machine = Box::leak(Box::new(isa_riscv::machine()));
    let abi = Box::leak(Box::new(isa_riscv::abi::ilp32()));
    Box::leak(Box::new(TargetModel::derive(machine, abi).unwrap()))
}
