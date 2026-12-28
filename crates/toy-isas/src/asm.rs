//! A small assembler with labels, for tests that run or link toy programs.
use isa_spec::{
    machine::{Endianness, Machine, word_to_bits},
    semantic_matching::{BitWord, MachineState},
    syntax::ResolvedSyntax,
};

#[derive(Clone, Copy)]
pub enum Arg<'a> {
    Value(i64),
    /// The signed distance from the instruction to a label.
    To(&'a str),
}

pub enum Item<'a> {
    Label(&'a str),
    Inst(&'a str, &'a [Arg<'a>]),
    Word32(u32),
    Align(usize),
}

/// A toy machine with its resolved syntax table.
pub struct Toy {
    pub machine: &'static Machine,
    pub syntax: ResolvedSyntax<'static>,
}

impl Toy {
    /// Leaks the machine, which lives as long as the test anyway.
    pub fn new(machine: Machine) -> Self {
        let machine: &Machine = Box::leak(Box::new(machine));
        let syntax = machine.syntax.resolve(&machine.isa);
        Self {
            machine,
            syntax: syntax.unwrap_or_else(|e| panic!("{}: {e}", machine.name)),
        }
    }

    /// Bytes in an instruction of `form`.
    pub fn size(&self, form: &str) -> usize {
        let mut forms = self.syntax.forms.iter();
        let form = forms.find(|f| f.form.name == form).expect(form);
        form.instruction.width / 8
    }

    pub fn word(&self, form: &str, operands: &[i64]) -> u64 {
        let instruction = self.syntax.instruction(form, operands);
        let instruction = instruction.unwrap_or_else(|e| panic!("{e}"));
        self.syntax.encode(&instruction).unwrap()
    }

    /// The instruction as stored in memory.
    pub fn encode(&self, form: &str, operands: &[i64]) -> Vec<u8> {
        let bits = word_to_bits(self.word(form, operands).into(), self.size(form) * 8);
        let order = self.machine.instruction_endianness;
        order.bytes_from_bits(&bits).unwrap()
    }

    /// Different contents in every register, and the PC at `address`.
    pub fn state(&self, address: u32) -> MachineState {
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

    /// Address of every label in `program` when placed at `base`.
    ///
    /// Instruction sizes do not depend on labels, so a single pass suffices.
    pub fn labels<'a>(&self, base: u32, program: &[Item<'a>]) -> Vec<(&'a str, u32)> {
        let mut offset = 0usize;
        let mut labels = Vec::new();
        for item in program {
            match item {
                Item::Label(name) => labels.push((*name, base + offset as u32)),
                Item::Inst(form, _) => offset += self.size(form),
                Item::Word32(_) => offset += 4,
                Item::Align(alignment) => offset = offset.next_multiple_of(*alignment),
            }
        }
        labels
    }

    /// Address of `label` in `program` when placed at `base`.
    pub fn address_of(&self, base: u32, program: &[Item<'_>], label: &str) -> u32 {
        self.labels(base, program)
            .into_iter()
            .find_map(|(name, address)| (name == label).then_some(address))
            .unwrap_or_else(|| panic!("unknown label {label}"))
    }

    /// Bytes of `program` assembled at `base`.
    pub fn assemble(&self, base: u32, program: &[Item<'_>]) -> Vec<u8> {
        let mut bytes = Vec::new();
        for item in program {
            let here = base + bytes.len() as u32;
            match item {
                Item::Label(_) => {}
                Item::Inst(form, args) => {
                    let args: Vec<i64> = args
                        .iter()
                        .map(|arg| match arg {
                            Arg::Value(value) => *value,
                            Arg::To(label) => {
                                i64::from(self.address_of(base, program, label)) - i64::from(here)
                            }
                        })
                        .collect();
                    bytes.extend(self.encode(form, &args));
                }
                Item::Word32(value) => bytes.extend(match self.machine.data_endianness {
                    Endianness::Little => value.to_le_bytes(),
                    Endianness::Big => value.to_be_bytes(),
                }),
                Item::Align(alignment) => bytes.resize(bytes.len().next_multiple_of(*alignment), 0),
            }
        }
        bytes
    }
}
