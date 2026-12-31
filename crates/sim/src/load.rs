//! Loads a linked ELF program.
use std::{collections::HashMap, ops::Range};

use isa_spec::machine::Endianness;
use object::{
    FileKind, Object, ObjectSegment, ObjectSymbol, SegmentFlags, SymbolSection, elf,
    read::elf::{ElfFile32, FileHeader},
};

use crate::{Device, Program, Simulator, state::first_values};

/// Memory that the program can use.
#[derive(Clone)]
pub struct Region {
    pub start: u64,
    pub writable: bool,
    pub data: Vec<u8>,
}

impl Region {
    pub fn range(&self) -> Range<u64> {
        self.start..self.start + self.data.len() as u64
    }
}

const STACK_BYTES: usize = 1 << 20;

pub fn load<'a>(simulator: &Simulator<'a>, file: &[u8]) -> Result<Program<'a>, String> {
    let Simulator { machine, abi, .. } = simulator;
    let invalid = |e: object::Error| format!("invalid ELF file: {e}");
    match FileKind::parse(file).map_err(invalid)? {
        FileKind::Elf32 => {}
        kind => return Err(format!("expected a 32-bit ELF file, not {kind:?}")),
    }
    let elf = ElfFile32::<object::Endianness>::parse(file).map_err(invalid)?;
    let endian = elf.endian();
    let header = elf.elf_header();

    let endianness = match endian {
        object::Endianness::Little => Endianness::Little,
        object::Endianness::Big => Endianness::Big,
    };
    if endianness != machine.data_endianness {
        return Err(format!("the file is {endianness:?} endian"));
    }
    let (found, expected) = (header.e_machine(endian).0, abi.elf.machine);
    if found != expected {
        return Err(format!(
            "the file is for ELF machine {found}, not {expected}"
        ));
    }
    if header.e_type(endian) != elf::ET_EXEC {
        return Err("the file is not a linked executable".into());
    }

    let mut regions = vec![];
    for segment in elf.segments() {
        let contents = segment.data().map_err(invalid)?;
        let mut data = vec![0; segment.size() as usize];
        let Some(start) = data.get_mut(..contents.len()) else {
            return Err("a segment is larger in the file than in memory".into());
        };
        start.copy_from_slice(contents);
        let writable = matches!(
            segment.flags(),
            SegmentFlags::Elf { p_flags, .. } if p_flags.contains(elf::PF_W)
        );
        regions.push(Region {
            start: segment.address(),
            writable,
            data,
        });
    }

    let mut symbols = HashMap::new();
    let mut places = vec![];
    for symbol in elf.symbols().filter(|symbol| !symbol.is_undefined()) {
        let name = symbol.name().map_err(invalid)?;
        let address = symbol.address() as u32;
        // Files may have local symbols with the same name.
        if symbol.is_global() || !symbols.contains_key(name) {
            symbols.insert(name.to_owned(), address);
        }
        // Absolute symbols are numbers or devices, not places in the program.
        // Names with `$` mark where instructions and data start.
        let is_place = !name.is_empty() && !name.starts_with('$');
        if is_place && symbol.section() != SymbolSection::Absolute {
            places.push((address, name.to_owned()));
        }
    }
    places.sort();
    let find = |name: &str| {
        let address = symbols.get(name).copied();
        address.ok_or_else(|| format!("the program has no symbol `{name}`"))
    };
    let devices = [Device::Output, Device::Exit]
        .into_iter()
        .map(|device| Ok((find(device.symbol())?, device)))
        .collect::<Result<Vec<_>, String>>()?;
    let stack_top = find("vb_stack_top")?;
    let mut stack = vec![0; STACK_BYTES];
    let registers = first_values(&machine.isa, &mut stack);
    let stack_start = u64::from(stack_top).checked_sub(STACK_BYTES as u64);
    regions.push(Region {
        start: stack_start.ok_or("the stack would start below address 0")?,
        writable: true,
        data: stack,
    });

    // Two owners of one address would make a wrong store look right.
    let devices_used = devices.iter().map(|(address, device)| {
        let start = u64::from(*address);
        start..start + u64::from(device.bytes())
    });
    let mut used: Vec<_> = regions
        .iter()
        .map(Region::range)
        .chain(devices_used)
        .collect();
    used.sort_by_key(|range| range.start);
    if let Some(pair) = used.windows(2).find(|pair| pair[0].end > pair[1].start) {
        return Err(format!(
            "addresses {:#x?} and {:#x?} overlap",
            pair[0], pair[1]
        ));
    }
    if used.iter().any(|range| range.end > 1 << 32) {
        return Err("the program does not fit in 32-bit addresses".into());
    }

    Ok(Program {
        machine,
        abi: abi.clone(),
        runner: simulator.runner.clone(),
        decoder: simulator.decoder.clone(),
        syntax: simulator.syntax,
        entry: header.e_entry(endian),
        registers,
        regions,
        symbols,
        places,
        devices,
        stack_top,
    })
}
