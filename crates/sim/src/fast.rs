//! Runs usual instructions much faster than isa-spec's evaluator, with the same result.
//!
//! Each instruction in read-only memory is decoded and [translated](crate::translate)
//! once. Code that the program can change is left to isa-spec, which reads it again at
//! every step.
use std::collections::HashMap;

use isa_spec::{
    evaluator::{PreparedInstruction, Transfer},
    machine::Endianness,
};

use crate::{
    Program,
    load::Region,
    state::State,
    translate::{Constants, NOWHERE, Op, Translation, calculate, translate},
};

/// Runs instructions of one program, or leaves them to isa-spec: every fault, every
/// undefined case, every register that gets an unknown value, every store to a device,
/// and what cannot be translated. So all errors and unknown values come from isa-spec.
pub struct Fast<'a> {
    program: &'a Program<'a>,
    code: Vec<Code>,
    instructions: Vec<Instruction>,
    /// By the bytes, because many programs have the same instruction at many addresses.
    /// `None` if isa-spec refuses it.
    prepared: HashMap<Vec<u8>, Option<(usize, PreparedInstruction)>>,
    constants: Constants,
    /// Address, number and bytes of each store of an instruction.
    stores: Vec<(u64, u64, u8)>,
    /// A jump of this version that waits: how many delay slots are left, and where it
    /// goes, or [`NOWHERE`].
    transfer: Option<(u8, u64)>,
}

/// The instructions in one region of read-only memory.
struct Code {
    region: usize,
    start: u32,
    /// For each address that an instruction can have: its place in
    /// [`Fast::instructions`] and 1 more, or [`UNKNOWN`] or [`LEFT`].
    places: Vec<u32>,
}

/// Not decoded yet.
const UNKNOWN: u32 = 0;
/// Always left to isa-spec.
const LEFT: u32 = u32::MAX;

struct Instruction {
    translation: Translation,
    /// The address after it.
    after: u32,
    is_control_transfer: bool,
    delay_slots: u8,
}

impl<'a> Fast<'a> {
    pub fn new(program: &'a Program<'a>) -> Self {
        let mut fast = Self {
            program,
            code: vec![],
            instructions: vec![],
            prepared: HashMap::new(),
            constants: Constants::new(program.registers.len()),
            stores: vec![],
            transfer: None,
        };
        // Otherwise addresses would not be numbers of 32 bits.
        if program.machine.isa.pc.width == 32 {
            let regions = program.regions.iter().enumerate();
            let code = regions.filter(|(_, region)| !region.writable);
            fast.code = code
                .map(|(index, region)| fast.code_in(index, region))
                .collect();
        }
        fast
    }

    fn code_in(&self, index: usize, region: &Region) -> Code {
        Code {
            region: index,
            start: region.start as u32,
            places: vec![UNKNOWN; region.data.len().div_ceil(1 << self.shift())],
        }
    }

    /// Instruction addresses are multiples of this power of two.
    fn shift(&self) -> u32 {
        self.program.machine.instruction_alignment.trailing_zeros()
    }

    /// The jump that waits for its delay slots, if there is one. Then it only waits at
    /// the caller.
    pub fn take_transfer(&mut self) -> Option<Transfer> {
        let (slots, target) = self.transfer.take()?;
        let target = (target != NOWHERE).then_some(target.into());
        Some(Transfer { slots, target })
    }

    /// Runs the instruction at the PC, and returns its cycles. `None` if isa-spec must
    /// run it. Then nothing has changed, except that loads may be recorded, which
    /// isa-spec records too.
    #[inline]
    pub fn step(&mut self, state: &mut State) -> Option<u32> {
        let pc = self.program.machine.isa.pc;
        let index = self.instruction_at(state, state.get(pc))?;
        let instruction = &self.instructions[index];
        if self.transfer.is_some() && instruction.is_control_transfer {
            return None;
        }
        let translation = &instruction.translation;
        let value = |state: &State, place: u32| state.values[place as usize];
        self.stores.clear();
        let mut next = 0;
        while let Some(step) = translation.steps.get(next) {
            next += 1;
            let (a, b, c) = (
                value(state, step.a),
                value(state, step.b),
                value(state, step.c),
            );
            let result = match step.op {
                Op::Load => self.load(state, a, step.width)?,
                Op::Store => {
                    self.check_store(state, a, step.width)?;
                    self.stores.push((a, b, step.width));
                    continue;
                }
                Op::Skip => {
                    if a == 0 {
                        next += b as usize;
                    }
                    continue;
                }
                Op::Leave if a == 0 => continue,
                Op::Leave => return None,
                op => calculate(op, step.width, a, b, c),
            };
            state.values[step.to as usize] = result;
        }

        // Nothing can fail from here on.
        for &(address, number, bytes) in &self.stores {
            let size = usize::from(bytes);
            match self.program.machine.data_endianness {
                Endianness::Little => state.store(address, &number.to_le_bytes()[..size]),
                Endianness::Big => state.store(address, &number.to_be_bytes()[8 - size..]),
            }
        }
        let target = translation
            .target
            .map_or(NOWHERE, |place| value(state, place));
        // A jump without delay slots happens at once.
        let (slots, target) = match self.transfer {
            Some((slots, target)) => (slots - 1, target),
            None => (instruction.delay_slots, target),
        };
        self.transfer = (slots > 0).then_some((slots, target));
        let next = match target {
            target if slots == 0 && target != NOWHERE => target as u32,
            _ => instruction.after,
        };
        let cycles = value(state, translation.cycles) as u32;
        state.values[usize::from(pc.identifier)] = next.into();
        Some(cycles)
    }

    fn load(&self, state: &State, address: u64, bytes: u8) -> Option<u64> {
        self.check_alignment(address, bytes)?;
        let loaded = state.load(address, bytes)?;
        Some(match self.program.machine.data_endianness {
            Endianness::Little => loaded
                .iter()
                .rfold(0, |all, byte| all << 8 | u64::from(*byte)),
            Endianness::Big => loaded
                .iter()
                .fold(0, |all, byte| all << 8 | u64::from(*byte)),
        })
    }

    /// `None` if this store fails, goes to a device, or changes the same bytes as another
    /// one of this instruction.
    fn check_store(&self, state: &State, address: u64, bytes: u8) -> Option<()> {
        self.check_alignment(address, bytes)?;
        let is_apart = |&(other, _, size): &(u64, u64, u8)| {
            other + u64::from(size) <= address || address + u64::from(bytes) <= other
        };
        (state.can_store(address, bytes) && self.stores.iter().all(is_apart)).then_some(())
    }

    fn check_alignment(&self, address: u64, bytes: u8) -> Option<()> {
        let is_strict = self.program.machine.strict_alignment;
        (!is_strict || address.is_multiple_of(bytes.into())).then_some(())
    }

    fn instruction_at(&mut self, state: &mut State, address: u32) -> Option<usize> {
        let shift = self.shift();
        if address.trailing_zeros() < shift {
            return None;
        }
        let find = |code: &Code| {
            let index = (address.checked_sub(code.start)? >> shift) as usize;
            Some((index, *code.places.get(index)?))
        };
        let mut all = self.code.iter().enumerate();
        let (code, (index, place)) = all.find_map(|(code, c)| Some((code, find(c)?)))?;
        match place {
            LEFT => None,
            UNKNOWN => {
                let instruction = self.translate(self.code[code].region, address);
                // `state` gets the constants of all instructions, also of those that
                // earlier calls have translated.
                self.constants.add_to(&mut state.values);
                self.code[code].places[index] = match instruction {
                    None => LEFT,
                    Some(instruction) => {
                        self.instructions.push(instruction);
                        self.instructions.len() as u32
                    }
                };
                self.instruction_at(state, address)
            }
            place => Some(place as usize - 1),
        }
    }

    /// Gives a new state the constants of the instructions that are translated already.
    pub fn prepare(&self, state: &mut State) {
        self.constants.add_to(&mut state.values);
    }

    fn translate(&mut self, region: usize, address: u32) -> Option<Instruction> {
        let Program {
            machine, decoder, ..
        } = self.program;
        if !address.is_multiple_of(machine.instruction_alignment) {
            return None;
        }
        // The last instruction of a region is left to isa-spec if a longer one would not
        // fit, because what follows the region could change.
        let region = &self.program.regions[region];
        let start = (u64::from(address) - region.start) as usize;
        let bytes = region.data.get(start..start + decoder.max_bytes())?;
        if !self.prepared.contains_key(bytes) {
            let prepare = || {
                let decoded = decoder.decode(bytes).ok()?;
                let prepared = PreparedInstruction::for_machine(&decoded, machine).ok()?;
                Some((decoded.bits.len() / 8, prepared))
            };
            self.prepared.insert(bytes.to_vec(), prepare());
        }
        let (size, prepared) = self.prepared[bytes].as_ref()?;
        let read = address.wrapping_add(machine.pc_read_offset);
        let pc = (machine.isa.pc.identifier.into(), read.into());
        let registers = &self.program.registers;
        Some(Instruction {
            translation: translate(prepared, pc, registers, &mut self.constants)?,
            after: address.wrapping_add(*size as u32),
            is_control_transfer: prepared.is_control_transfer(),
            delay_slots: prepared.delay_slots(),
        })
    }
}
