//! Tests of the toy ISAs through the public interfaces only.
mod effects;
mod encodings;
mod programs;

use isa_abi::Abi;
use isa_spec::{
    machine::{Machine, word_to_bits},
    semantic_matching::{BitWord, MachineState},
    syntax::ResolvedSyntax,
};
use toy_isas::{all, rejected, toymin};

struct Toy {
    machine: &'static Machine,
    syntax: ResolvedSyntax<'static>,
}

impl Toy {
    /// Leaks the machine, which lives as long as the test anyway.
    fn new(machine: Machine) -> Self {
        let machine: &Machine = Box::leak(Box::new(machine));
        let syntax = machine.syntax.resolve(&machine.isa);
        Self {
            machine,
            syntax: syntax.unwrap_or_else(|e| panic!("{}: {e}", machine.name)),
        }
    }

    /// Bytes in an instruction of `form`.
    fn size(&self, form: &str) -> usize {
        let mut forms = self.syntax.forms.iter();
        let form = forms.find(|f| f.form.name == form).expect(form);
        form.instruction.width / 8
    }

    fn word(&self, form: &str, operands: &[i64]) -> u64 {
        let instruction = self.syntax.instruction(form, operands);
        let instruction = instruction.unwrap_or_else(|e| panic!("{e}"));
        self.syntax.encode(&instruction).unwrap()
    }

    /// The instruction as stored in memory.
    fn encode(&self, form: &str, operands: &[i64]) -> Vec<u8> {
        let bits = word_to_bits(self.word(form, operands).into(), self.size(form) * 8);
        let order = self.machine.instruction_endianness;
        order.bytes_from_bits(&bits).unwrap()
    }

    /// Different contents in every register, and the PC at `address`.
    fn state(&self, address: u32) -> MachineState {
        let mut state = MachineState::default();
        for register in &self.machine.isa.registers {
            let id = u128::from(register.identifier);
            let value = (0x8421_0000 + id * 0x101) & ((1 << register.width) - 1);
            let value = BitWord::new(value, register.width.into());
            state.registers.insert(id, value);
        }
        let pc = self.machine.isa.pc.identifier.into();
        state.registers.insert(pc, BitWord::new(address.into(), 32));
        state
    }
}

fn set_byte(state: &mut MachineState, address: u32, byte: u8) {
    let byte = BitWord::new(byte.into(), 8);
    state.memory.insert((address.into(), 8), byte);
}

#[test]
fn toys_are_valid() {
    for (machine, abi) in all() {
        let name = &machine.name;
        machine.validate().unwrap_or_else(|e| panic!("{name}: {e}"));
        abi.validate(&machine.isa)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
    }
}

/// The generator's tests check that these are refused, and why. This checks
/// that each is `toymin` with a change.
#[test]
fn rejected_isas_differ_from_toymin() {
    let (machine, abi) = (toymin::machine(), toymin::abi());
    let describe = |machine: &Machine, abi: &Abi| format!("{machine:?} {abi:?}");
    let mut seen = vec![describe(&machine, &abi)];
    for case in rejected::all() {
        let description = describe(&case.machine, &case.abi);
        assert!(!seen.contains(&description), "{}", case.name);
        seen.push(description);
    }
}
