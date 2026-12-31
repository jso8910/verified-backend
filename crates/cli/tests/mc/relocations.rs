//! Links objects with random relocations. `Relocation::apply` gives the
//! expected bytes.
use std::{fmt::Write, fs, path::PathBuf};

use isa_abi::elf::{AddendStorage, ByteOrder, Formula, Range, Relocation, RelocationError};
use isa_spec::machine::Endianness;
use model::TargetModel;
use rand::{RngExt, SeedableRng, rngs::StdRng};

use crate::tools::{ElfFile, Tools};

/// Places on both sides of the smallest negative address, seen as a signed
/// number.
pub const TEXT: u32 = 0x7fff_f000;
const RANDOM_VALUES: usize = 50;

fn order(model: &TargetModel, relocation: &Relocation) -> Endianness {
    match relocation.byte_order {
        ByteOrder::Data => model.machine.data_endianness,
        ByteOrder::Instruction => model.machine.instruction_endianness,
    }
}

/// Stores a 32-bit address or distance. Addresses wrap around, so the value may
/// also be the unsigned number with the same bits.
pub fn apply(
    model: &TargetModel,
    relocation: &Relocation,
    value: u32,
    place: &mut [u8],
) -> Result<(), RelocationError> {
    let order = order(model, relocation);
    match relocation.apply(value.cast_signed().into(), order, place) {
        Err(RelocationError::OutOfRange) => relocation.apply(value.into(), order, place),
        result => result,
    }
}

/// Values at the ends of the relocation's range and random ones, aligned and
/// not. Some do not fit.
pub fn values(relocation: &Relocation, rng: &mut StdRng) -> Vec<u32> {
    let power = |bits: u8| 1i64 << bits.min(32);
    let (min, max) = match relocation.range {
        Range::Wrapping => (-power(31), power(32) - 1),
        Range::Signed(bits) => (-power(bits - 1), power(bits - 1) - 1),
        Range::Unsigned(bits) => (0, power(bits) - 1),
        Range::SignedOrUnsigned(bits) => (-power(bits - 1), power(bits) - 1),
    };
    let step = i64::from(relocation.alignment);
    let last = max + 1 - step;
    let mut values = vec![0, step, -step, min, min - step, last, last + step, step / 2];
    values.extend([min + step / 2, 0x7ff, 0x800, 0xfff, 0x1000, 0x7fff, 0x8000]);
    for _ in 0..RANDOM_VALUES {
        values.push(rng.random_range(min..=max) / step * step);
        values.push(rng.random_range(min..=max));
        values.push(rng.random::<i32>().into());
    }
    values.into_iter().map(|value| value as u32).collect()
}

/// One relocation in `.text`.
#[derive(Clone)]
struct Place {
    offset: usize,
    kind: usize,
    symbol: String,
    addend: i64,
    /// The bytes after linking, or a part of the expected error.
    result: Result<Vec<u8>, &'static str>,
}

/// An object file under construction.
struct Case<'m> {
    model: &'m TargetModel<'m>,
    rng: StdRng,
    text: Vec<u8>,
    places: Vec<Place>,
    /// Definitions in YAML.
    symbols: String,
}

impl<'m> Case<'m> {
    fn new(model: &'m TargetModel<'m>) -> Self {
        Self {
            model,
            rng: StdRng::seed_from_u64(3),
            text: vec![],
            places: vec![],
            symbols: String::new(),
        }
    }

    fn relocation(&self, kind: usize) -> &'m Relocation {
        &self.model.abi.elf.relocations[kind]
    }

    /// Adds random bytes for a relocation, and returns their offset.
    fn reserve(&mut self, kind: usize) -> usize {
        let offset = self.text.len();
        let size = self.relocation(kind).size().next_multiple_of(8);
        self.text.extend((0..size).map(|_| self.rng.random::<u8>()));
        offset
    }

    /// The bytes of the next place after it is relocated with `value`.
    fn expect(&self, offset: usize, kind: usize, value: u32) -> Result<Vec<u8>, &'static str> {
        let relocation = self.relocation(kind);
        let mut bytes = self.text[offset..offset + relocation.size()].to_vec();
        match apply(self.model, relocation, value, &mut bytes) {
            Ok(()) => Ok(bytes),
            Err(RelocationError::OutOfRange) => Err("out of range"),
            Err(RelocationError::Misaligned) => Err("improper alignment"),
        }
    }

    /// A random addend. If the ABI keeps it in the relocated bits, puts it
    /// there too.
    fn addend(&mut self, offset: usize, kind: usize) -> i64 {
        if self.model.abi.elf.addends == AddendStorage::Record {
            return self.rng.random::<i32>().into();
        }
        let relocation = self.relocation(kind);
        let order = order(self.model, relocation);
        loop {
            let limit = 1i64 << self.rng.random_range(1..32);
            let addend = self.rng.random_range(-limit..limit);
            let mut place = self.text[offset..offset + relocation.size()].to_vec();
            // A narrow unsigned addend would read back as a negative one.
            let signed = match relocation.range {
                Range::SignedOrUnsigned(bits) => addend < 1 << (bits - 1),
                _ => true,
            };
            if signed && relocation.apply(addend, order, &mut place).is_ok() {
                self.text[offset..offset + place.len()].copy_from_slice(&place);
                return addend;
            }
        }
    }

    /// Adds a place whose relocation gives `value`, and returns its offset.
    fn push(&mut self, kind: usize, value: u32) -> usize {
        let offset = self.reserve(kind);
        let addend = self.addend(offset, kind);
        let mut address = value.wrapping_sub(addend as u32);
        if self.relocation(kind).formula == Formula::PcRelative {
            address = address.wrapping_add(TEXT).wrapping_add(offset as u32);
        }
        let symbol = format!("absolute{offset}");
        writeln!(
            self.symbols,
            "  - {{Name: {symbol}, Index: SHN_ABS, Value: {address:#x}, Binding: STB_GLOBAL}}"
        )
        .unwrap();
        let result = self.expect(offset, kind, value);
        self.places.push(Place {
            offset,
            kind,
            symbol,
            addend,
            result,
        });
        offset
    }

    /// Adds a place that names a weak symbol, which no file defines. Its address
    /// is 0. If a branch cannot reach that, it goes to its own place.
    fn push_weak(&mut self, kind: usize) {
        let offset = self.reserve(kind);
        let addend = match self.model.abi.elf.addends {
            AddendStorage::Record => 0,
            AddendStorage::InPlace => self.addend(offset, kind),
        };
        let symbol = format!("weak{offset}");
        writeln!(self.symbols, "  - {{Name: {symbol}, Binding: STB_WEAK}}").unwrap();
        let distance = (addend as u32)
            .wrapping_sub(TEXT)
            .wrapping_sub(offset as u32);
        let result = match self.expect(offset, kind, distance) {
            Err("out of range") => self.expect(offset, kind, addend as u32),
            result => result,
        };
        self.places.push(Place {
            offset,
            kind,
            symbol,
            addend,
            result,
        });
    }

    /// Adds a low part that names the place at `high`.
    fn push_low(
        &mut self,
        kind: usize,
        high: usize,
        addend: i64,
        value: Result<u32, &'static str>,
    ) {
        let offset = self.reserve(kind);
        let symbol = format!("label{offset}");
        writeln!(
            self.symbols,
            "  - {{Name: {symbol}, Section: .text, Value: {high:#x}, Binding: STB_GLOBAL}}"
        )
        .unwrap();
        let result = value.and_then(|value| self.expect(offset, kind, value));
        self.places.push(Place {
            offset,
            kind,
            symbol,
            addend,
            result,
        });
    }

    /// Writes the object file.
    fn write(&self, tools: &Tools, name: &str, machine: u16, flags: u32) -> PathBuf {
        let model = self.model;
        let in_place = model.abi.elf.addends == AddendStorage::InPlace;
        let (section, kind) = match in_place {
            true => (".rel.text", "SHT_REL"),
            false => (".rela.text", "SHT_RELA"),
        };
        let order = match model.machine.data_endianness {
            Endianness::Little => "ELFDATA2LSB",
            Endianness::Big => "ELFDATA2MSB",
        };
        let content: String = self.text.iter().map(|byte| format!("{byte:02x}")).collect();
        let mut yaml = format!(
            "--- !ELF\n\
             FileHeader: {{Class: ELFCLASS32, Data: {order}, Type: ET_REL, Machine: {machine}}}\n\
             Sections:\n\
             \x20 - Name: .text\n\
             \x20   Type: SHT_PROGBITS\n\
             \x20   Flags: [SHF_ALLOC, SHF_EXECINSTR]\n\
             \x20   Content: \"{content}\"\n\
             \x20 - Name: {section}\n\
             \x20   Type: {kind}\n\
             \x20   Info: .text\n\
             \x20   Relocations:\n"
        );
        for place in &self.places {
            let Place { offset, symbol, .. } = place;
            let number = self.relocation(place.kind).number;
            write!(
                yaml,
                "      - {{Offset: {offset:#x}, Symbol: {symbol}, Type: {number}"
            )
            .unwrap();
            if !in_place {
                write!(yaml, ", Addend: {}", place.addend).unwrap();
            }
            yaml += "}\n";
        }
        yaml += "Symbols:\n";
        yaml += &self.symbols;
        let yaml = tools.write(&format!("{name}.yaml"), &yaml);
        let object = tools.path(&format!("{name}.o"));
        tools
            .run("yaml2obj", &["-o", object.to_str().unwrap()], &[&yaml])
            .succeeded();
        // yaml2obj knows no flags for private machine numbers.
        let mut bytes = fs::read(&object).unwrap();
        const E_FLAGS: std::ops::Range<usize> = 36..40;
        bytes[E_FLAGS].copy_from_slice(&match model.machine.data_endianness {
            Endianness::Little => flags.to_le_bytes(),
            Endianness::Big => flags.to_be_bytes(),
        });
        fs::write(&object, bytes).unwrap();
        object
    }
}

/// Writes an object with only code.
pub fn write_code(model: &TargetModel, machine: u16, tools: &Tools, text: Vec<u8>) -> PathBuf {
    let case = Case {
        text,
        ..Case::new(model)
    };
    case.write(tools, "code", machine, model.abi.elf.flags)
}

pub fn check(model: &TargetModel, machine_number: u16, tools: &Tools) {
    let elf = &model.abi.elf;
    let linked = tools.path("relocations.linked");
    let link = |case: &Case, flags: u32| {
        let object = case.write(tools, "relocations", machine_number, flags);
        tools.link(TEXT, &[], &[&object], &linked)
    };
    let mut rng = StdRng::seed_from_u64(4);
    let is_low = |kind: &usize| elf.relocations[*kind].formula == Formula::SameAsHighPart;
    let (low, other): (Vec<_>, Vec<_>) = (0..elf.relocations.len()).partition(is_low);
    let [mut good, mut bad, mut unpaired] = [(); 3].map(|()| Case::new(model));
    for &kind in &other {
        for value in values(&elf.relocations[kind], &mut rng) {
            let high = good.push(kind, value);
            if good.places.last().unwrap().result.is_err() {
                good.places.pop();
                bad.push(kind, value);
                continue;
            }
            for &low in &low {
                good.push_low(low, high, 0, Ok(value));
            }
        }
    }
    let relative = other.iter().filter(|kind| {
        let relocation = &elf.relocations[**kind];
        // All places have an alignment of 8.
        relocation.formula == Formula::PcRelative && relocation.alignment <= 8
    });
    for &kind in relative {
        good.push_weak(kind);
    }
    for &low in &low {
        let problem = Err("must name an instruction with one high part");
        let nothing = unpaired.reserve(low);
        unpaired.push_low(low, nothing, 0, problem);
        // The value 0 always fits.
        let high = unpaired.push(other[0], 0);
        unpaired.push_low(low, high, 4, problem);
        let high = unpaired.push(other[0], 0);
        let second = unpaired.places[unpaired.places.len() - 1].clone();
        unpaired.places.push(second);
        unpaired.push_low(low, high, 0, problem);
    }

    link(&good, elf.flags).succeeded();
    let result = ElfFile::read(&linked).unwrap();
    assert_eq!(result.flags, elf.flags);
    let mut expected = good.text.clone();
    for place in &good.places {
        let bytes = place.result.as_ref().unwrap();
        let range = place.offset..place.offset + bytes.len();
        let name = &elf.relocations[place.kind].name;
        assert_eq!(&result.text[range.clone()], bytes, "{name} at {range:x?}");
        expected[range].copy_from_slice(bytes);
    }
    // Nothing else changed.
    assert_eq!(result.text, expected);

    let mut refused = 0;
    for case in [&bad, &unpaired] {
        let run = link(case, elf.flags);
        let places = case.places.iter().filter_map(|place| {
            let problem = *place.result.as_ref().err()?;
            Some((place, problem))
        });
        let places: Vec<_> = places.collect();
        for (place, problem) in &places {
            let at = format!(":(.text+{:#x}): ", place.offset);
            let error = run.errors.lines().find(|line| line.contains(&at));
            let error = error.unwrap_or_else(|| panic!("no error at {at}"));
            let name = &elf.relocations[place.kind].name;
            assert!(error.contains(problem) && error.contains(name), "{error}");
        }
        let errors = run.errors.lines().filter(|l| l.contains("error: ")).count();
        assert_eq!(errors, places.len(), "{}", run.errors);
        assert_eq!(run.success, places.is_empty(), "{}", run.errors);
        refused += places.len();
    }

    let run = link(&good, elf.flags ^ 1);
    assert!(!run.success && run.errors.contains("belong to another ABI"));
    println!(
        "{} relocations linked, {refused} refused",
        good.places.len()
    );
}
