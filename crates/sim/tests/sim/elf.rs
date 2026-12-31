//! Writes small ELF programs. No linker supports the toys yet.
use isa_abi::Abi;
use isa_spec::machine::Endianness;
use toy_isas::asm::{Item, Toy};

pub const CODE: u32 = 0x1000;
pub const DATA: u32 = 0x2000;
pub const OUTPUT: u32 = 0x3000;
pub const EXIT: u32 = 0x3004;
pub const STACK_TOP: u32 = 0x20_0000;
/// Initialized bytes at `DATA`. Zero bytes follow, up to `DATA_BYTES`.
pub const CONTENTS: [u8; 6] = [1, 2, 3, 4, 5, 6];
pub const DATA_BYTES: u32 = 10;

/// Absolute symbols of every program.
pub const DEVICES: [(&str, u32); 3] = [
    ("vb_output", OUTPUT),
    ("vb_exit", EXIT),
    ("vb_stack_top", STACK_TOP),
];

pub struct Elf {
    pub endianness: Endianness,
    pub machine: u16,
    pub kind: u16,
    pub entry: u32,
    /// Address, flags, contents and size in memory.
    pub segments: Vec<(u32, u32, Vec<u8>, u32)>,
    /// The section is 1, or `ABSOLUTE`.
    pub symbols: Vec<Symbol>,
}

pub struct Symbol {
    pub name: String,
    pub address: u32,
    pub section: u16,
    pub global: bool,
}

pub const ABSOLUTE: u16 = 0xfff1;

impl Elf {
    /// The program at `CODE`, which is read-only, and writable `CONTENTS`.
    pub fn new(toy: &Toy, abi: &Abi, program: &[Item]) -> Self {
        let code = toy.assemble(CODE, program);
        let size = code.len() as u32;
        let symbol = |(name, address): (&str, u32), section| Symbol {
            name: name.into(),
            address,
            section,
            global: true,
        };
        let labels = toy.labels(CODE, program).into_iter();
        let labels = labels.map(|label| symbol(label, 1));
        let devices = DEVICES.map(|device| symbol(device, ABSOLUTE));
        Self {
            endianness: toy.machine.data_endianness,
            machine: abi.elf.machine,
            kind: 2,
            entry: CODE,
            segments: vec![
                (CODE, 5, code, size),
                (DATA, 6, CONTENTS.into(), DATA_BYTES),
            ],
            symbols: labels.chain(devices).collect(),
        }
    }

    pub fn bytes(&self) -> Vec<u8> {
        let mut contents = vec![];
        let contents_start = 52 + 32 * self.segments.len() as u32;
        let mut programs = vec![];
        for (address, flags, data, size) in &self.segments {
            let offset = contents_start + contents.len() as u32;
            let file_size = data.len() as u32;
            programs.extend([1, offset, *address, *address, file_size, *size, *flags, 1]);
            contents.extend(data);
        }
        contents.resize(contents.len().next_multiple_of(4), 0);

        let mut names = b"\0.text\0".to_vec();
        let mut symbols = vec![0; 16];
        for symbol in &self.symbols {
            symbols.extend(self.words(&[names.len() as u32, symbol.address, 0]));
            symbols.extend([u8::from(symbol.global) << 4, 0]);
            symbols.extend(self.half(symbol.section));
            names.extend(symbol.name.bytes().chain([0]));
        }
        let symbols_start = contents_start + contents.len() as u32;
        let names_start = symbols_start + symbols.len() as u32;
        names.resize(names.len().next_multiple_of(4), 0);
        let sections_start = names_start + names.len() as u32;
        let (symbols_size, names_size) = (symbols.len() as u32, names.len() as u32);
        // Who wants the size of the code looks for this name.
        let code = self
            .segments
            .first()
            .map_or([0; 10], |(address, _, data, _)| {
                let size = data.len() as u32;
                [1, 1, 6, *address, contents_start, size, 0, 0, 4, 0]
            });
        let sections = [
            [0; 10],
            [0, 2, 0, 0, symbols_start, symbols_size, 2, 1, 4, 16],
            [0, 3, 0, 0, names_start, names_size, 0, 0, 1, 0],
            code,
        ];

        let order = match self.endianness {
            Endianness::Little => 1,
            Endianness::Big => 2,
        };
        let mut file = vec![0x7f, b'E', b'L', b'F', 1, order, 1];
        file.resize(16, 0);
        file.extend(
            [self.kind, self.machine]
                .map(|half| self.half(half))
                .concat(),
        );
        file.extend(self.words(&[1, self.entry, 52, sections_start, 0]));
        let counts = [52, 32, self.segments.len() as u16, 40, 4, 2];
        file.extend(counts.map(|half| self.half(half)).concat());
        file.extend(self.words(&programs));
        file.extend([contents, symbols, names].concat());
        file.extend(self.words(&sections.concat()));
        file
    }

    fn half(&self, value: u16) -> [u8; 2] {
        match self.endianness {
            Endianness::Little => value.to_le_bytes(),
            Endianness::Big => value.to_be_bytes(),
        }
    }

    fn words(&self, values: &[u32]) -> Vec<u8> {
        let bytes = values.iter().map(|value| match self.endianness {
            Endianness::Little => value.to_le_bytes(),
            Endianness::Big => value.to_be_bytes(),
        });
        bytes.flatten().collect()
    }
}
