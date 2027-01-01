//! Reads what a compiler or a linker writes.
use std::{fs, path::Path};

use object::{Object, ObjectSection, ObjectSymbol, read::elf::ElfFile32};

use crate::at;

/// What an object file or a linked program has.
pub struct ElfFile {
    pub text: Vec<u8>,
    pub text_address: u32,
    pub flags: u32,
    /// How many relocations `.text` has.
    pub relocations: usize,
    pub machine: u16,
    pub big_endian: bool,
    pub symbols: Vec<String>,
}

/// Changes the ISA that an ELF file names.
pub fn set_machine_number(file: &Path, number: u16) -> Result<(), String> {
    let mut elf = fs::read(file).map_err(|error| at(file, error))?;
    let number = match elf.get(5) {
        Some(1) => number.to_le_bytes(),
        _ => number.to_be_bytes(),
    };
    let place = elf.get_mut(18..20);
    place
        .ok_or_else(|| at(file, "it is no ELF file"))?
        .copy_from_slice(&number);
    fs::write(file, elf).map_err(|error| at(file, error))
}

impl ElfFile {
    pub fn read(path: &Path) -> Result<Self, String> {
        let data = fs::read(path).map_err(|error| at(path, error))?;
        let invalid = |error| at(path, error);
        let elf = ElfFile32::<object::Endianness>::parse(&*data).map_err(invalid)?;
        let text = elf
            .section_by_name(".text")
            .ok_or_else(|| at(path, "it has no .text"))?;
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
        Ok(Self {
            text: text.data().map_err(invalid)?.to_vec(),
            text_address: text.address() as u32,
            flags: elf.elf_header().e_flags.get(elf.endian()).0,
            relocations: text.relocations().count(),
            machine,
            big_endian,
            symbols,
        })
    }
}
