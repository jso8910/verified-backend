//! Registers, memory and devices of a running program.
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeSet, HashMap},
};

use isa_spec::{
    bit::Bit,
    evaluator::{Fault, ReadState, State as WriteState},
    isa_specification::{ArchitecturalRegister, ISA},
    semantic_matching::BitWord,
};
use rand::{prelude::*, rngs::StdRng};

use crate::{Device, Exit, Program, load::Region};

#[derive(Clone)]
pub struct State<'a> {
    program: &'a Program<'a>,
    /// The lowest 64 bits of each register, by identifier. Behind them are the other
    /// numbers of the [fast version](crate::fast::Fast).
    pub values: Vec<u64>,
    /// The other bits of each register, by identifier.
    high: Vec<u64>,
    regions: Vec<Region>,
    pub output: Vec<u8>,
    /// See [`Exit::executed`].
    pub executed: Option<HashMap<u32, u64>>,
    pub cycles: u64,
    /// Bytes stored to the exit device, in memory order.
    exit: Vec<u8>,
    /// How many instructions ran before this one.
    pub step: u64,
    /// The step, address and size of each load and store, if they are wanted. It
    /// is a set because a specification can name the same load twice.
    pub accesses: Option<RefCell<BTreeSet<(u64, u32, u16)>>>,
    /// How many [unknown values](ReadState::unknown_value) registers have got.
    pub unknown_values: Cell<u64>,
}

/// Fills the stack, and returns the registers by identifier. Both get arbitrary
/// values that are the same in every run, so that a program which reads them too
/// early is likely to fail.
pub fn first_values(isa: &ISA, stack: &mut [u8]) -> Vec<Option<BitWord>> {
    let mut rng = StdRng::seed_from_u64(0);
    let mut registers = vec![];
    for register in isa.registers.iter().chain([&isa.pc]) {
        let index = usize::from(register.identifier);
        registers.resize(registers.len().max(index + 1), None);
        let value = rng.random::<u128>() >> (128 - u32::from(register.width));
        registers[index] = Some(BitWord::new(value, register.width.into()));
    }
    rng.fill(stack);
    registers
}

impl<'a> State<'a> {
    pub fn new(program: &'a Program) -> Self {
        let first = || program.registers.iter().map(|r| r.map_or(0, |r| r.value));
        Self {
            program,
            values: first().map(|value| value as u64).collect(),
            high: first().map(|value| (value >> 64) as u64).collect(),
            regions: program.regions.clone(),
            output: vec![],
            executed: None,
            cycles: 0,
            exit: vec![],
            step: 0,
            accesses: None,
            unknown_values: Cell::new(0),
        }
    }

    pub fn get(&self, register: ArchitecturalRegister) -> u32 {
        self.values[usize::from(register.identifier)] as u32
    }

    pub fn set(&mut self, register: ArchitecturalRegister, value: u32) {
        let selector = BitWord::new(register.identifier.into(), register.identifier_width.into());
        let value = BitWord::new(value.into(), register.width.into());
        self.write_register(selector, value);
    }

    pub fn exit_status(&self) -> Option<u32> {
        if self.exit.is_empty() {
            return None;
        }
        let order = self.program.machine.data_endianness;
        Some(number(&order.bits_from_bytes(&self.exit)) as u32)
    }

    pub fn into_exit(self, status: Option<u32>, steps: u64) -> Exit {
        Exit {
            status: status.expect("only an exit stops the program"),
            output: self.output,
            steps,
            cycles: self.cycles,
            executed: self.executed,
        }
    }

    /// What differs from `other`, if anything does. Forgets the loads and stores.
    ///
    /// In memory, it compares only the places of these loads and stores, unless
    /// `all_memory` holds.
    pub fn difference(&self, other: &Self, all_memory: bool) -> Option<String> {
        let registers = self.program.registers.len();
        for index in 0..registers {
            let numbers = [self, other].map(|state| (state.high[index], state.values[index]));
            if numbers[0] != numbers[1] {
                return Some(format!("register {index} is {numbers:#x?}"));
            }
        }
        let [accesses, others] = [self, other].map(|state| {
            let accesses = state.accesses.as_ref();
            accesses.expect("they are wanted").take()
        });
        if accesses != others {
            return Some(format!("they access {accesses:#x?} and {others:#x?}"));
        }
        for (_, address, bytes) in accesses {
            let [found, wanted] = [self, other].map(|state| {
                let bytes_at = state.bytes_at(address);
                &bytes_at[..bytes_at.len().min(bytes.into())]
            });
            if found != wanted {
                return Some(format!(
                    "memory at {address:#x} has {found:x?} and {wanted:x?}"
                ));
            }
        }
        let rest = |state: &Self| {
            let last = state.output.last().copied();
            (state.cycles, state.output.len(), last, state.exit.clone())
        };
        let rests = [self, other].map(rest);
        if rests[0] != rests[1] {
            return Some(format!("cycles, output and status are {rests:?}"));
        }
        let regions = || self.regions.iter().zip(&other.regions);
        let is_same = !all_memory
            || self.output == other.output
                && self.executed == other.executed
                && regions().all(|(a, b)| a.data == b.data);
        (!is_same).then(|| "the memory, output or executed addresses at the end".into())
    }

    /// The bytes from `address` up to the end of its region.
    pub fn bytes_at(&self, address: u32) -> &[u8] {
        let region = self.region(address.into());
        region.map_or(&[], |(region, offset)| &region.data[offset..])
    }

    /// The stack and its first address.
    pub fn stack(&mut self) -> (u32, &mut [u8]) {
        let stack = self.regions.last_mut();
        let stack = stack.expect("the stack is the last region");
        (stack.start as u32, &mut stack.data)
    }

    /// The bytes of a load. `None` if they are not in one region.
    pub fn load(&self, address: u64, bytes: u8) -> Option<&[u8]> {
        let (region, offset) = self.region(address.into())?;
        let loaded = region.data.get(offset..offset + usize::from(bytes))?;
        self.record(address as u32, bytes.into());
        Some(loaded)
    }

    /// Whether all bytes of a store are in one region that is not read-only.
    pub fn can_store(&self, address: u64, bytes: u8) -> bool {
        let can_store = self
            .region(address.into())
            .is_some_and(|(r, offset)| r.writable && offset + usize::from(bytes) <= r.data.len());
        if can_store {
            self.record(address as u32, bytes.into());
        }
        can_store
    }

    /// Stores `bytes` where [`Self::can_store`] holds.
    pub fn store(&mut self, address: u64, bytes: &[u8]) {
        let mut regions = self.regions.iter_mut();
        let region = regions.find(|r| r.range().contains(&address));
        let region = region.expect("the store was checked");
        let offset = (address - region.start) as usize;
        region.data[offset..offset + bytes.len()].copy_from_slice(bytes);
    }

    fn record(&self, address: u32, bytes: u16) {
        if let Some(accesses) = &self.accesses {
            accesses.borrow_mut().insert((self.step, address, bytes));
        }
    }

    fn region(&self, address: u128) -> Option<(&Region, usize)> {
        let address = u64::try_from(address).ok()?;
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
        let index = selector.value as usize;
        let first = self.program.registers.get(index).copied().flatten();
        let width = first.ok_or(Fault::Unmapped)?.width;
        let value = u128::from(self.high[index]) << 64 | u128::from(self.values[index]);
        Ok(BitWord { value, width })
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
        self.record(address as u32, bytes);
        Ok(())
    }

    /// Another arbitrary value each time, so that a program which uses one is likely to
    /// fail. They are the same in every run.
    fn unknown_value(&self, selector: BitWord) -> Result<BitWord, Fault> {
        let width = self.register_width(selector)?;
        let number = self.unknown_values.get();
        self.unknown_values.set(number + 1);
        let value = StdRng::seed_from_u64(number).random();
        Ok(BitWord::new(value, width))
    }
}

impl WriteState for State<'_> {
    fn write_register(&mut self, selector: BitWord, value: BitWord) {
        let index = selector.value as usize;
        self.values[index] = value.value as u64;
        self.high[index] = (value.value >> 64) as u64;
    }

    fn write_byte(&mut self, address: u128, value: u8) {
        match self.program.device_at(address as u32) {
            Some((_, Device::Output)) => self.output.push(value),
            Some((_, Device::Exit)) => self.exit.push(value),
            None => self.store(address as u64, &[value]),
        }
    }
}
