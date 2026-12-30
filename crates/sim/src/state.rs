//! Registers, memory and devices of a running program.
use std::{
    cell::RefCell,
    collections::{BTreeSet, HashSet},
};

use isa_spec::{
    bit::Bit,
    evaluator::{Fault, ReadState, State as WriteState},
    isa_specification::ArchitecturalRegister,
    semantic_matching::BitWord,
};
use rand::{prelude::*, rngs::StdRng};

use crate::{Device, Program, load::Region};

pub struct State<'a> {
    program: &'a Program,
    /// Indexed by identifier.
    registers: Vec<Option<BitWord>>,
    regions: Vec<Region>,
    pub output: Vec<u8>,
    /// The addresses of the instructions that ran, if they are wanted.
    pub executed: Option<HashSet<u32>>,
    pub cycles: u64,
    /// Bytes stored to the exit device, in memory order.
    exit: Vec<u8>,
    /// How many instructions ran before this one.
    pub step: u64,
    /// The step, address and size of each load and store, if they are wanted. It
    /// is a set because a specification can name the same load twice.
    pub accesses: Option<RefCell<BTreeSet<(u64, u32, u16)>>>,
}

/// See [`State::first`].
pub type First = (Vec<Option<BitWord>>, Vec<Region>);

impl<'a> State<'a> {
    /// Registers and the stack hold arbitrary values that are the same in every
    /// run, so that a program which reads them too early is likely to fail.
    fn first(program: &Program) -> First {
        let mut rng = StdRng::seed_from_u64(0);
        let mut registers = vec![];
        let isa = &program.machine.isa;
        for register in isa.registers.iter().chain([&isa.pc]) {
            let index = usize::from(register.identifier);
            registers.resize(registers.len().max(index + 1), None);
            let value = rng.random::<u128>() >> (128 - u32::from(register.width));
            registers[index] = Some(BitWord::new(value, register.width.into()));
        }
        let mut regions = program.regions.clone();
        let stack = regions.last_mut().expect("the stack is the last region");
        rng.fill(&mut stack.data[..]);
        (registers, regions)
    }

    pub fn new(program: &'a Program) -> Self {
        // TRIAL: as it was with VB_TRIAL_FIRST=0.
        let (registers, regions) = match std::env::var_os("VB_TRIAL_FIRST") {
            Some(_) => Self::first(program),
            None => program.first.get_or_init(|| Self::first(program)).clone(),
        };
        Self {
            program,
            registers,
            regions,
            output: vec![],
            executed: None,
            cycles: 0,
            exit: vec![],
            step: 0,
            accesses: None,
        }
    }

    pub fn get(&self, register: ArchitecturalRegister) -> u32 {
        let value = self.registers[usize::from(register.identifier)];
        value.expect("the ISA has the register").value as u32
    }

    pub fn set(&mut self, register: ArchitecturalRegister, value: u32) {
        let value = BitWord::new(value.into(), register.width.into());
        self.registers[usize::from(register.identifier)] = Some(value);
    }

    pub fn exit_status(&self) -> Option<u32> {
        if self.exit.is_empty() {
            return None;
        }
        let order = self.program.machine.data_endianness;
        Some(number(&order.bits_from_bytes(&self.exit)) as u32)
    }

    /// The bytes from `address` up to the end of its region.
    pub fn bytes_at(&self, address: u32) -> &[u8] {
        let region = self.region(address.into());
        region.map_or(&[], |(region, offset)| &region.data[offset..])
    }

    pub fn bytes_at_mut(&mut self, address: u32, bytes: usize) -> &mut [u8] {
        let address = u64::from(address);
        let mut regions = self.regions.iter_mut();
        let region = regions.find(|r| r.range().contains(&address)).unwrap();
        &mut region.data[(address - region.start) as usize..][..bytes]
    }

    pub fn is_writable(&self, address: u32, bytes: usize) -> bool {
        self.region64(address.into())
            .is_some_and(|(r, offset)| r.writable && offset + bytes <= r.data.len())
    }

    pub fn copy_memory_from(&mut self, other: &Self) {
        self.regions.clone_from(&other.regions);
    }

    pub fn same_memory(&self, other: &Self) -> bool {
        self.regions.iter().zip(&other.regions).all(|(a, b)| a.data == b.data)
    }

    pub fn load(&self, address: u32, bytes: usize) -> Option<&[u8]> {
        let (region, offset) = self.region64(address.into())?;
        region.data.get(offset..offset + bytes)
    }

    /// The stack and its first address.
    pub fn stack(&mut self) -> (u32, &mut [u8]) {
        let stack = self.regions.last_mut();
        let stack = stack.expect("the stack is the last region");
        (stack.start as u32, &mut stack.data)
    }

    fn region(&self, address: u128) -> Option<(&Region, usize)> {
        self.region64(u64::try_from(address).ok()?)
    }

    #[inline(always)]
    pub fn region64(&self, address: u64) -> Option<(&Region, usize)> {
        let region = self.regions.iter().find(|r| r.range().contains(&address))?;
        Some((region, (address - region.start) as usize))
    }
}

/// The number with these bits, most significant first.
pub fn number(bits: &[Bit]) -> u64 {
    let bits = bits.iter().map(|bit| u64::from(*bit == Bit::High));
    bits.fold(0, |number, bit| number << 1 | bit)
}

impl ReadState for State<'_> {
    fn read_register(&self, selector: BitWord) -> Result<BitWord, Fault> {
        let register = self.registers.get(selector.value as usize);
        register.copied().flatten().ok_or(Fault::Unmapped)
    }

    fn register_width(&self, selector: BitWord) -> Result<u16, Fault> {
        self.read_register(selector).map(|value| value.width)
    }

    fn read_byte(&self, address: u128) -> Result<u8, Fault> {
        let (region, offset) = self.region(address).ok_or(Fault::Unmapped)?;
        Ok(region.data[offset])
    }

    fn check_store(&self, address: u128) -> Result<(), Fault> {
        match self.region(address) {
            Some((region, _)) if !region.writable => Err(Fault::ReadOnly),
            // `check_access` has already refused other sizes.
            None if self.program.device_at(address as u32).is_none() => Err(Fault::Unmapped),
            _ => Ok(()),
        }
    }

    fn check_access(&self, address: u128, bytes: u16) -> Result<(), Fault> {
        let fits = match self.program.device_at(address as u32) {
            Some((start, device)) => {
                u128::from(start) == address && u16::from(device.bytes()) == bytes
            }
            // Bytes of another region or a device may follow.
            None => self
                .region(address)
                .is_some_and(|(region, offset)| offset + usize::from(bytes) <= region.data.len()),
        };
        if !fits {
            return Err(Fault::Unmapped);
        }
        if let Some(accesses) = &self.accesses {
            let access = (self.step, address as u32, bytes);
            accesses.borrow_mut().insert(access);
        }
        Ok(())
    }
}

impl WriteState for State<'_> {
    fn write_register(&mut self, selector: BitWord, value: BitWord) {
        self.registers[selector.value as usize] = Some(value);
    }

    fn write_byte(&mut self, address: u128, value: u8) {
        match self.program.device_at(address as u32) {
            Some((_, Device::Output)) => self.output.push(value),
            Some((_, Device::Exit)) => self.exit.push(value),
            None => {
                let mut regions = self.regions.iter_mut();
                let region = regions.find(|r| r.range().contains(&(address as u64)));
                let region = region.expect("the store was checked");
                region.data[(address as u64 - region.start) as usize] = value;
            }
        }
    }
}
