//! Compilers that others wrote, for the same processors as ours, and what the simulator must do
//! differently for their programs.
use std::path::{Path, PathBuf};

use isa_abi::Abi;
use isa_spec::{
    instruction_semantics::{Effect, constant, register_field, select},
    machine::Machine,
};
use programs::{Tools, measure::Rules, run_limited};

/// GCC for OpenRISC with the interface of Clang and LLD.
const OR1K: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../scripts/or1k-gcc");

/// The reason that the Lanai specification gives.
pub const UNDEFINED_SHIFT: &str = "the shift amount in Rs2 is not from -31 to 31";
/// Easy to recognize in a wrong result, and no address of a program.
const MEANINGLESS: u128 = 0x5bad_f00d;

/// A mature compiler for one ISA.
pub struct Mature {
    clang: PathBuf,
    target: &'static str,
    options: &'static [&'static str],
    linker: Linker,
    /// For its programs, instead of those of our compiler.
    pub machine: Machine,
    pub abi: Abi,
}

enum Linker {
    /// In this folder.
    Own(PathBuf),
    /// That of our LLVM, which knows the ISA only by the machine number of our target.
    Ours(u16),
}

impl Mature {
    /// `number` is the ELF machine number of our target.
    pub fn of(machine: &Machine, abi: &Abi, number: u16) -> Result<Self, String> {
        let installed = std::env::var("VB_INSTALLED").unwrap_or("/usr/bin".into());
        let installed = PathBuf::from(installed);
        let clang = installed.join("clang");
        let own = Linker::Own(installed);
        let (mut machine, mut abi) = (machine.clone(), abi.clone());
        let (clang, target, options, linker): (_, _, &[&str], _) = match &*machine.name {
            "rv32im" => {
                let options = &["-march=rv32im", "-mabi=ilp32"];
                (clang, "riscv32-unknown-elf", options, own)
            }
            "arm7tdmi" => {
                // Q538: its functions keep the stack aligned to 8 only where they call others.
                abi.stack_alignment = 4;
                let most = &mut abi.call.max_stack_argument_alignment;
                *most = 4.min(*most);
                // With the usual triple armv4t-none-eabi, it calls functions of the library by
                // names that compiler-rt has only in assembly language.
                let options = &["-mabi=aapcs", "-mcpu=arm7tdmi", "-marm", "-mfloat-abi=soft"];
                (clang, "armv4t-none-elf", options, own)
            }
            "lanai" => {
                machine = with_meaningless_shifts(&machine);
                abi.elf.machine = number;
                (clang, "lanai", &[], Linker::Ours(number))
            }
            "or1k" => {
                // Q539: the same instructions as in our specification.
                let options = &[
                    "-mcmov",
                    "-mror",
                    "-mrori",
                    "-msext",
                    "-msfimm",
                    "-mshftimm",
                ];
                let bin = PathBuf::from(OR1K);
                (bin.join("clang"), "or1k", options, Linker::Own(bin))
            }
            isa => return Err(format!("{isa}: no mature compiler is known")),
        };
        Ok(Self {
            clang,
            target,
            options,
            linker,
            machine,
            abi,
        })
    }

    /// Its version and its options, for a report.
    pub fn description(&self) -> Result<String, String> {
        let output = run_limited(&self.clang, ["--version"], 60)?;
        if !output.status.success() {
            let errors = String::from_utf8_lossy(&output.stderr);
            return Err(format!("{}: {errors}", self.clang.display()));
        }
        let version = String::from_utf8_lossy(&output.stdout);
        let version = version.lines().next().unwrap_or("unknown version");
        let options = match self.options {
            [] => "no other options".into(),
            options => options.join(" "),
        };
        Ok(format!("{version}, target {}, {options}", self.target))
    }

    /// For [`programs::measure`], without the library functions. `ours` is the folder with the
    /// programs of our LLVM.
    pub fn rules(&self, ours: &Path, folder: &Path) -> Result<Rules, String> {
        let bin = match &self.linker {
            Linker::Own(bin) => bin,
            Linker::Ours(_) => ours,
        };
        let tools = Tools::new(bin.into(), self.target.into(), folder.to_owned())?;
        let mut tools = tools.with_clang(&self.clang, self.target, "files")?;
        if let Linker::Ours(number) = self.linker {
            tools = tools.with_machine_number(number);
        }
        Ok(Rules {
            tools,
            options: self.options.iter().map(|&option| option.into()).collect(),
            library: vec![],
        })
    }
}

/// Lanai's specification, but a shift by an amount that the manual leaves undefined writes
/// [`MEANINGLESS`]. Clang's programs have such shifts and then do not use the result. A program
/// that does use it goes wrong.
pub fn with_meaningless_shifts(machine: &Machine) -> Machine {
    let mut machine = machine.clone();
    for name in ["sh_rr", "sha_rr"] {
        let mut instructions = machine.isa.instructions.iter_mut();
        let instruction = instructions.find(|i| i.name == name);
        let instruction = instruction.expect("Lanai has it");
        let mut condition = None;
        for form in &mut instruction.forms {
            let mut cases = form.undefined.iter();
            let index = cases.position(|case| case.reason == UNDEFINED_SHIFT);
            let index = index.expect("the specification has this case");
            condition = Some(form.undefined.remove(index).condition);
        }
        let condition = condition.expect("it has a form");
        for effect in &mut instruction.effects {
            let Effect::WriteRegister {
                register, value, ..
            } = effect
            else {
                panic!("a shift only writes registers");
            };
            // All others are flags.
            let width = match *register == register_field("rd") {
                true => 32,
                false => 1,
            };
            let meaningless = constant(MEANINGLESS & ((1 << width) - 1), width);
            *value = value.map_value(|value| select(condition.clone(), meaningless, value.clone()));
        }
    }
    machine
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_was_decided_differs_from_our_machine_and_abi() {
        let text = |machine: &Machine| format!("{:?}", machine.isa);
        let of = |machine: &Machine, abi: &Abi| Mature::of(machine, abi, 1234).unwrap();
        let (machine, abi) = (isa_riscv::machine(), isa_riscv::abi::ilp32());
        let mature = of(&machine, &abi);
        assert_eq!((text(&mature.machine), mature.abi), (text(&machine), abi));

        let (machine, abi) = (isa_arm::machine(), isa_arm::abi::aapcs32());
        let mature = of(&machine, &abi);
        let mut expected = abi.clone();
        expected.stack_alignment = 4;
        expected.call.max_stack_argument_alignment = 4;
        assert_eq!(
            (text(&mature.machine), mature.abi),
            (text(&machine), expected)
        );
        assert_eq!(abi.stack_alignment, 8);

        let (machine, abi) = (isa_lanai::machine(), isa_lanai::abi::abi());
        let mature = of(&machine, &abi);
        let mut expected = abi;
        expected.elf.machine = 1234;
        assert_eq!(mature.abi, expected);
        let changed = with_meaningless_shifts(&machine);
        assert_eq!(text(&mature.machine), text(&changed));
        assert_ne!(text(&mature.machine), text(&machine));

        let mut unknown = machine;
        unknown.name = "other".into();
        let error = Mature::of(&unknown, &expected, 1234).err();
        assert_eq!(error.unwrap(), "other: no mature compiler is known");
    }
}
