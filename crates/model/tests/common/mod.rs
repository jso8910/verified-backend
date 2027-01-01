//! Compares a model with runs of single instructions, and builds test ISAs.
//!
//! Nothing here uses the code that derives a model. Encodings come from the
//! syntax table, and what they do comes from the evaluator and the analysis of
//! one concrete instruction.
#![allow(dead_code)] // Each test file uses a part of this.

pub mod toys;

use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque},
};

use isa_abi::{
    elf::{ByteOrder, Formula},
    registers::{Preservation, ReturnAddress},
};
use isa_spec::{
    bit::Bit,
    claim::Example,
    effect_analysis::{Accesses, KnownAccesses, analyze},
    evaluator::{
        EvalError, Fault, PreparedInstruction, ReadState, WriteSet, evaluate_with_endianness,
    },
    instruction_semantics::Expr,
    isa_specification::{ArchitecturalRegister, DecodeMatch, DecodedInstruction},
    machine::{Machine, word_to_bits},
    semantic_matching::BitWord,
    syntax::{OperandKind, ResolvedForm},
};
use model::{
    Access, Address, Base, Destination, Idiom, IdiomOperand, TargetModel, Write,
    sequence::{RequirementKind, Sequence},
};
use rand::{RngExt, SeedableRng, rngs::StdRng, seq::IndexedRandom};

/// Random register and memory contents, which records every load.
#[derive(Clone)]
pub struct TestState<'a> {
    machine: &'a Machine,
    registers: BTreeMap<u8, u32>,
    memory: u64,
    /// Bytes that differ from the random contents.
    stored: BTreeMap<u32, u8>,
    loads: RefCell<BTreeSet<u32>>,
    /// What the next instruction leaves where the manual does not say it. Without any, or
    /// after these, it gets random values.
    answers: RefCell<VecDeque<BitWord>>,
    /// The selectors of the registers that got such values, with these.
    left: RefCell<Vec<(BitWord, BitWord)>>,
}

impl<'a> TestState<'a> {
    pub fn new(machine: &'a Machine, rng: &mut StdRng) -> Self {
        let isa = &machine.isa;
        let shared = rng.random();
        let mut registers = BTreeMap::new();
        for register in isa.registers.iter().chain([&isa.pc]) {
            let value = match rng.random_range(0..5) {
                0 => [0, 1, 4, 0x7fff_ffff, 0x8000_0000, u32::MAX][rng.random_range(0..6)],
                1 | 2 => shared,
                _ => rng.random(),
            };
            registers.insert(register.identifier, value);
        }
        let mut state = Self {
            machine,
            registers,
            memory: rng.random(),
            stored: BTreeMap::new(),
            loads: RefCell::default(),
            answers: RefCell::default(),
            left: RefCell::default(),
        };
        let own = rng.random::<u32>() / machine.instruction_alignment;
        state.set_own_address(own.wrapping_mul(machine.instruction_alignment));
        state
    }

    /// Many addresses are close to each other or to 0, with distances that are
    /// multiples of `unit`. Hard-wired registers have their values.
    pub fn close(model: &TargetModel<'a>, unit: i64, rng: &mut StdRng) -> Self {
        let mut state = Self::new(model.machine, rng);
        let base = [0, 0xffff_fffc, rng.random::<u32>() & !3];
        let base = *base.choose(rng).unwrap();
        let isa = &model.machine.isa;
        for &register in &isa.registers {
            if let Some(value) = model.abi.registers.constant(register) {
                state.set(register, value);
            } else if register.width == 1 {
                state.set(register, rng.random_range(0..2));
            } else if register != isa.pc && rng.random_ratio(4, 5) {
                let distance = rng.random_range(-2..=2) * unit;
                state.set(register, base.wrapping_add(distance as u32));
            }
        }
        state
    }

    pub fn set(&mut self, register: ArchitecturalRegister, value: u32) {
        self.registers.insert(register.identifier, value);
    }

    /// The addresses that were loaded since the last call.
    pub fn take_loads(&self) -> BTreeSet<u32> {
        self.loads.take()
    }

    /// The registers that got an unknown value since the last call, with the value.
    pub fn take_left(&self) -> Vec<(BitWord, BitWord)> {
        self.left.take()
    }

    /// The next instruction leaves these values.
    pub fn set_answers(&self, left: &[(BitWord, BitWord)]) {
        *self.answers.borrow_mut() = left.iter().map(|(_, value)| *value).collect();
    }

    pub fn stored(&self) -> &BTreeMap<u32, u8> {
        &self.stored
    }

    pub fn set_own_address(&mut self, address: u32) {
        let value = address.wrapping_add(self.machine.pc_read_offset);
        self.registers.insert(self.machine.isa.pc.identifier, value);
    }

    pub fn own_address(&self) -> u32 {
        self.get(self.machine.isa.pc)
            .wrapping_sub(self.machine.pc_read_offset)
    }

    pub fn get(&self, register: ArchitecturalRegister) -> u32 {
        self.registers[&register.identifier]
    }

    pub fn is_big_endian(&self) -> bool {
        self.machine.data_endianness == isa_spec::machine::Endianness::Big
    }

    pub fn word(&self, address: u32) -> u32 {
        let bytes = (0..4).map(|i| self.byte(address.wrapping_add(i)));
        let bytes: Vec<u8> = bytes.collect();
        let bytes = bytes.try_into().unwrap();
        match self.is_big_endian() {
            true => u32::from_be_bytes(bytes),
            false => u32::from_le_bytes(bytes),
        }
    }

    pub fn byte(&self, address: u32) -> u8 {
        let random = || {
            let mut rng = StdRng::seed_from_u64(self.memory ^ u64::from(address));
            // Often zero, so that a loaded target is often aligned.
            if rng.random() { 0 } else { rng.random() }
        };
        self.stored.get(&address).copied().unwrap_or_else(random)
    }

    pub fn set_byte(&mut self, address: u32, byte: u8) {
        self.stored.insert(address, byte);
    }

    /// Makes the writes of an instruction with this many bytes, and goes to the
    /// next one. Returns whether that is where a jump goes.
    pub fn step(&mut self, writes: &WriteSet, bytes: u8) -> bool {
        let next = self.own_address().wrapping_add(bytes.into());
        self.commit(writes);
        self.set_own_address(writes.pc().map_or(next, |target| target as u32));
        writes.pc().is_some()
    }

    fn commit(&mut self, writes: &WriteSet) {
        for (selector, value) in writes.registers() {
            self.registers
                .insert(selector.value as u8, value.value as u32);
        }
        for (address, byte) in writes.memory() {
            self.stored.insert(*address as u32, *byte);
        }
    }
}

impl ReadState for TestState<'_> {
    fn read_register(&self, selector: BitWord) -> Result<BitWord, Fault> {
        let width = self.register_width(selector)?;
        let value = self.registers[&(selector.value as u8)];
        Ok(BitWord::new(value.into(), width))
    }

    fn register_width(&self, selector: BitWord) -> Result<u16, Fault> {
        let isa = &self.machine.isa;
        let mut registers = isa.registers.iter().chain([&isa.pc]);
        let found = registers.find(|r| {
            u128::from(r.identifier) == selector.value
                && u16::from(r.identifier_width) == selector.width
        });
        Ok(found.ok_or(Fault::Unmapped)?.width.into())
    }

    fn unknown_value(&self, selector: BitWord) -> Result<BitWord, Fault> {
        let width = self.register_width(selector)?;
        let mut left = self.left.borrow_mut();
        let answer = self.answers.borrow_mut().pop_front();
        let value = answer.unwrap_or_else(|| {
            let seed = self.memory ^ (left.len() as u64) << 32;
            BitWord::new(StdRng::seed_from_u64(seed).random(), width)
        });
        left.push((selector, value));
        Ok(value)
    }

    fn read_byte(&self, address: u128) -> Result<u8, Fault> {
        self.loads.borrow_mut().insert(address as u32);
        Ok(self.byte(address as u32))
    }

    fn check_store(&self, _address: u128) -> Result<(), Fault> {
        Ok(())
    }
}

/// What the runs of one form have shown to be possible.
#[derive(Default)]
struct Seen {
    /// Places that once named a register that no other place named.
    alone: BTreeSet<Place>,
    read: BTreeSet<Place>,
    written: BTreeSet<Place>,
    unwritten: BTreeSet<Place>,
    loads_or_stores: BTreeSet<usize>,
    /// The manual did not define what a run did.
    undefined: bool,
    transferred: bool,
    /// Went where the model says.
    arrived: bool,
    continued: bool,
}

/// An operand, or a register that no operand names.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Place {
    Operand(usize),
    Implicit(u8),
}

pub struct Checker<'m> {
    pub model: &'m TargetModel<'m>,
    pub rng: StdRng,
}

impl<'m> Checker<'m> {
    pub fn new(model: &'m TargetModel<'m>) -> Self {
        Self {
            model,
            rng: StdRng::seed_from_u64(1),
        }
    }

    fn machine(&self) -> &'m Machine {
        self.model.machine
    }

    pub fn is_constant(&self, register: ArchitecturalRegister) -> bool {
        self.model.abi.registers.constant(register).is_some()
    }

    /// Operand values that the form can encode, often extreme or equal.
    pub fn operands(&mut self, form: usize) -> Vec<i64> {
        let forms = &self.model.syntax.forms;
        let registers = &self.model.abi.registers;
        let mut special = vec![registers.stack_pointer, self.machine().isa.pc];
        special.extend(registers.constants.iter().map(|(register, _)| *register));
        if let ReturnAddress::Register(link) = registers.return_address {
            special.push(link);
        }
        for _ in 0..100_000 {
            let mut previous = 0;
            let raw = forms[form].operands.iter().map(|operand| {
                let mask = (1u64 << operand.bits.len()) - 1;
                previous = mask
                    & match self.rng.random_range(0..8) {
                        0 => 0,
                        1 => u64::MAX,
                        2 => previous,
                        3 => special[self.rng.random_range(0..special.len())]
                            .identifier
                            .into(),
                        _ => self.rng.random(),
                    };
                operand.decode(previous).ok()
            });
            if let Some(values) = raw.collect::<Option<Vec<_>>>()
                && forms[form].encode(&values).is_ok()
            {
                return values;
            }
        }
        panic!("{}: no encodable operands", forms[form].form.name);
    }

    pub fn decoded(&self, form: usize, operands: &[i64]) -> DecodedInstruction {
        let form = &self.model.syntax.forms[form];
        let raw = form.operands.iter().zip(operands);
        let raw = raw.map(|(operand, value)| operand.encode(*value).unwrap());
        decoded(form, &raw.collect::<Vec<_>>()).unwrap()
    }

    /// The registers that an operand names with this value.
    fn named(&self, form: usize, operand: usize, value: i64) -> Vec<ArchitecturalRegister> {
        let resolved = &self.model.syntax.forms[form].operands[operand];
        let registers = self.model.instructions[form].operands[operand]
            .registers
            .iter();
        let is_list = resolved.operand.kind == OperandKind::RegisterList;
        registers
            .filter(|(number, _)| match is_list {
                true => value >> number & 1 == 1,
                false => value == *number,
            })
            .map(|(_, register)| *register)
            .collect()
    }

    fn base(&self, form: usize, operands: &[i64], base: Base, state: &TestState) -> u32 {
        let register = match base {
            Base::Fixed(register) => register,
            Base::Operand(index) => self.named(form, index, operands[index])[0],
        };
        let constant = self.model.abi.registers.constant(register);
        constant.unwrap_or_else(|| state.get(register))
    }

    fn address(&self, form: usize, operands: &[i64], address: &Address, state: &TestState) -> u32 {
        let offset = address.offset.map_or(0, |index| operands[index] as u32);
        self.base(form, operands, address.base, state)
            .wrapping_add(offset)
            .wrapping_add(address.constant as u32)
    }

    /// Checks every fact about a form on `runs` random encodings and states.
    pub fn check_form(&mut self, form: usize, runs: usize) {
        let model = self.model;
        let facts = &model.instructions[form];
        let name = &model.syntax.forms[form].form.name;
        let isa = &self.machine().isa;
        assert_eq!(
            usize::from(facts.size) * 8,
            model.syntax.forms[form].pattern.len()
        );
        let mut seen = Seen::default();
        for _ in 0..runs {
            let operands = self.operands(form);
            let context = format!("{name} {operands:?}");
            let decoded = self.decoded(form, &operands);
            let Accesses::Known(known) = analyze(isa, &decoded) else {
                panic!("{context}: unknown accesses");
            };
            let prepared = PreparedInstruction::for_machine(&decoded, self.machine()).unwrap();
            let state = TestState::new(self.machine(), &mut self.rng);
            let names_pc = (0..operands.len())
                .filter(|&i| facts.operands[i].access.write != Write::Never)
                .any(|i| self.named(form, i, operands[i]).contains(&isa.pc));
            if !names_pc {
                assert_eq!(
                    facts.delay_slots,
                    prepared.delay_slots(),
                    "{context}: slots"
                );
            }
            // Only these states have the right values in hard-wired registers,
            // without which another case could happen.
            let close = TestState::close(model, 4, &mut self.rng);
            if let Ok(writes) = prepared.writes(&close)
                && let Some(reason) = writes.undefined()
            {
                let is_listed = facts.undefined.iter().any(|listed| listed == reason);
                assert!(is_listed, "{context}: an unlisted undefined case, {reason}");
                seen.undefined = true;
            }
            // Only alignment can fail, and the model does not cover it.
            let Ok(writes) = prepared.writes(&state) else {
                continue;
            };
            self.check_registers(form, &operands, &known, &writes, &mut seen, &context);
            self.check_memory(form, &operands, &state, &writes, &mut seen, &context);
            if !names_pc {
                self.check_transfer(form, &operands, &state, &writes, &mut seen, &context);
            }
        }
        self.check_witnesses(form, &seen, name);
    }

    fn check_registers(
        &self,
        form: usize,
        operands: &[i64],
        known: &KnownAccesses,
        writes: &WriteSet,
        seen: &mut Seen,
        context: &str,
    ) {
        let model = &self.model.instructions[form];
        let pc = self.machine().isa.pc;
        let mut places: Vec<(Place, Access, ArchitecturalRegister)> = vec![];
        for (register, access) in &model.implicit {
            assert!(
                *register != pc && !self.is_constant(*register),
                "{context}: {register:?} is listed as implicit"
            );
            places.push((Place::Implicit(register.identifier), *access, *register));
        }
        for (index, facts) in model.operands.iter().enumerate() {
            for register in self.named(form, index, operands[index]) {
                places.push((Place::Operand(index), facts.access, register));
            }
        }
        let written: HashSet<_> = writes.registers().iter().map(|(r, _)| r.value).collect();
        let is_written = |r: &ArchitecturalRegister| written.contains(&r.identifier.into());
        let hidden = |r: &ArchitecturalRegister| *r == pc || self.is_constant(*r);

        for register in known.registers_read.iter().filter(|r| !hidden(r)) {
            assert!(
                places.iter().any(|(_, a, r)| a.read && r == register),
                "{context}: an unlisted read of {register:?}"
            );
        }
        for register in known
            .registers_possibly_written
            .iter()
            .filter(|r| !hidden(r))
        {
            assert!(
                places
                    .iter()
                    .any(|(_, a, r)| a.write != Write::Never && r == register),
                "{context}: an unlisted write of {register:?}"
            );
        }
        for (place, access, register) in &places {
            if self.is_constant(*register) {
                assert!(!is_written(register), "{context}: writes a constant");
                continue;
            }
            if access.write == Write::Always {
                assert!(is_written(register), "{context}: {place:?} keeps its value");
            }
            // Another operand could be the cause if it names the same register.
            let alone = places.iter().filter(|(_, _, r)| r == register).count() == 1;
            if alone {
                seen.alone.insert(*place);
                if known.registers_read.contains(register) {
                    seen.read.insert(*place);
                }
                if is_written(register) {
                    seen.written.insert(*place);
                } else {
                    seen.unwritten.insert(*place);
                }
            }
        }
    }

    fn check_memory(
        &self,
        form: usize,
        operands: &[i64],
        state: &TestState,
        writes: &WriteSet,
        seen: &mut Seen,
        context: &str,
    ) {
        let model = &self.model.instructions[form];
        let loaded = state.loads.borrow().clone();
        let stored: BTreeSet<u32> = writes.memory().iter().map(|(a, _)| *a as u32).collect();
        for (is_write, actual) in [(false, &loaded), (true, &stored)] {
            let accesses = model.memory.iter().enumerate();
            let accesses: Vec<_> = accesses.filter(|(_, m)| m.write == is_write).collect();
            assert!(
                !accesses.is_empty() || actual.is_empty(),
                "{context}: an unlisted memory access"
            );
            // A load into a hard-wired register does not happen.
            let discards = !is_write
                && (0..operands.len()).any(|i| {
                    let mut named = self.named(form, i, operands[i]).into_iter();
                    model.operands[i].access.write != Write::Never
                        && named.any(|register| self.is_constant(register))
                });
            let mut expected = BTreeSet::new();
            for (index, access) in &accesses {
                let Some(address) = &access.address else {
                    if !actual.is_empty() {
                        seen.loads_or_stores.insert(*index);
                    }
                    assert!(actual.len() >= access.bytes.into() || !access.definite || discards);
                    continue;
                };
                let start = self.address(form, operands, address, state);
                let bytes = (0..access.bytes).map(|i| start.wrapping_add(i.into()));
                let bytes: BTreeSet<_> = bytes.collect();
                if bytes.is_subset(actual) {
                    seen.loads_or_stores.insert(*index);
                } else {
                    assert!(
                        !access.definite || discards,
                        "{context}: no access at {start:#x}"
                    );
                }
                expected.extend(bytes);
            }
            if accesses.iter().all(|(_, access)| access.address.is_some()) {
                assert!(
                    actual.is_subset(&expected),
                    "{context}: accesses {actual:x?}"
                );
            }
        }
    }

    fn check_transfer(
        &self,
        form: usize,
        operands: &[i64],
        state: &TestState,
        writes: &WriteSet,
        seen: &mut Seen,
        context: &str,
    ) {
        let facts = &self.model.instructions[form];
        let Some(target) = self.jump(form, state, writes) else {
            seen.continued = true;
            let transfer = facts.transfer.as_ref();
            assert!(
                transfer.is_none_or(|t| t.conditional),
                "{context}: continues"
            );
            return;
        };
        let own = state.own_address();
        let transfer = facts.transfer.as_ref();
        let transfer = transfer.unwrap_or_else(|| panic!("{context}: transfers"));
        seen.transferred = true;
        let expected = match &transfer.target {
            Destination::Label(index) => Some(own.wrapping_add(operands[*index] as u32)),
            Destination::Absolute(index) => Some(operands[*index] as u32),
            Destination::Register(address) => Some(self.address(form, operands, address, state)),
            Destination::Memory(index) => {
                let address = facts.memory[*index].address.as_ref();
                let address = address.map(|a| self.address(form, operands, a, state));
                // Where else it could load from is not known, unless it loads
                // one word.
                let loads = state.loads.borrow().clone();
                let only = loads.first().filter(|_| loads.len() == 4).copied();
                address.or(only).map(|a| state.word(a))
            }
            Destination::Other => None,
        };
        if let Some(expected) = expected
            && expected.is_multiple_of(self.machine().instruction_alignment)
        {
            assert_eq!(target, expected, "{context}: target");
            seen.arrived = true;
        }
        if let Some(link) = transfer.link {
            let register = match link {
                Base::Fixed(register) => register,
                Base::Operand(index) => self.named(form, index, operands[index])[0],
            };
            if !self.is_constant(register) {
                let mut writes = writes.registers().iter();
                let value = writes.find(|(r, _)| r.value == register.identifier.into());
                let (_, value) = value.unwrap_or_else(|| panic!("{context}: no link"));
                assert_eq!(value.value as u32, own.wrapping_add(self.after(form)));
            }
        }
    }

    /// Where the instruction goes. `None` if a conditional one goes to the next
    /// instruction, which some specifications write as a jump.
    fn jump(&self, form: usize, state: &TestState, writes: &WriteSet) -> Option<u32> {
        let target = writes.pc()? as u32;
        let next = state.own_address().wrapping_add(self.after(form));
        let transfer = self.model.instructions[form].transfer.as_ref();
        let conditional = transfer.is_some_and(|t| t.conditional);
        (!conditional || target != next).then_some(target)
    }

    /// Distance from an instruction to the one after its delay slots.
    fn after(&self, form: usize) -> u32 {
        let facts = &self.model.instructions[form];
        let slot = self.model.instructions[self.model.idioms.nop.form].size;
        u32::from(facts.size) + u32::from(facts.delay_slots) * u32::from(slot)
    }

    /// Everything that the model says can happen must have happened.
    fn check_witnesses(&self, form: usize, seen: &Seen, name: &str) {
        let model = &self.model.instructions[form];
        let operands = model.operands.iter().enumerate();
        let operands = operands.map(|(i, facts)| (Place::Operand(i), facts.access));
        let implicit = model.implicit.iter();
        let implicit = implicit.map(|(r, access)| (Place::Implicit(r.identifier), *access));
        // Some operands can only name the same register as another.
        let places = operands.chain(implicit);
        for (place, access) in places.filter(|(place, _)| seen.alone.contains(place)) {
            let expect = |ok: bool, what: &str| assert!(ok, "{name}: {place:?} is never {what}");
            expect(!access.read || seen.read.contains(&place), "read");
            if access.write != Write::Never {
                expect(seen.written.contains(&place), "written");
            }
            if access.write == Write::Sometimes {
                expect(seen.unwritten.contains(&place), "kept");
            }
        }
        for index in 0..model.memory.len() {
            assert!(
                seen.loads_or_stores.contains(&index),
                "{name}: memory access {index} never happens"
            );
        }
        assert!(
            model.undefined.is_empty() || seen.undefined,
            "{name}: no undefined case ever happens"
        );
        if let Some(transfer) = &model.transfer {
            assert!(seen.transferred, "{name}: never transfers");
            // Loaded targets are often unaligned.
            assert!(
                seen.arrived || transfer.target == Destination::Other,
                "{name}: never goes to its target"
            );
            assert!(
                !transfer.conditional || seen.continued,
                "{name}: always transfers"
            );
        }
    }

    /// The two forms must never both transfer, or both continue.
    fn check_inverse(&mut self, form: usize, inverse: usize) {
        for _ in 0..200 {
            let operands = self.operands(form);
            // A branch to the next instruction looks as if it was not taken.
            if operands.contains(&self.after(form).into()) {
                continue;
            }
            let state = TestState::new(self.machine(), &mut self.rng);
            let [ours, theirs] = [form, inverse].map(|form| {
                let decoded = self.decoded(form, &operands);
                let prepared = PreparedInstruction::for_machine(&decoded, self.machine());
                let writes = prepared.unwrap().writes(&state).unwrap();
                self.jump(form, &state, &writes)
            });
            assert_ne!(ours.is_some(), theirs.is_some(), "{operands:?}");
        }
    }

    /// Checks relocations by applying them. `Relocation::apply` shows which
    /// bits a relocation patches, whatever its fields say.
    fn check_relocations(&mut self, form: usize) {
        let machine = self.machine();
        let resolved = &self.model.syntax.forms[form];
        let order = machine.instruction_endianness;
        let bytes = |bits: u64| {
            order
                .bytes_from_bits(&word_to_bits(bits.into(), resolved.pattern.len()))
                .unwrap()
        };
        let word = |bytes: &[u8]| {
            let bits = order.bits_from_bytes(bytes);
            isa_spec::bit::BitPattern::new(bits).to_int() as u64
        };
        // The linker can change an operand only if the form has other values of it.
        let samples: Vec<_> = (0..40).map(|_| self.operands(form)).collect();
        for (index, relocation) in self.model.abi.elf.relocations.iter().enumerate() {
            let endianness = match relocation.byte_order {
                ByteOrder::Data => machine.data_endianness,
                ByteOrder::Instruction => order,
            };
            // Where each bit of the value goes, in the order of the value's bits.
            let size = resolved.pattern.len() / 8;
            let fits = relocation.size() <= size;
            let mut bare = relocation.clone();
            bare.range = isa_abi::elf::Range::Wrapping;
            bare.alignment = 1;
            for patch in &mut bare.patches {
                patch.rounding = 0;
            }
            let place_of = |bit: u32| {
                let mut place = vec![0; size.max(relocation.size())];
                bare.apply(1 << bit, endianness, &mut place).unwrap();
                word(&place[..size])
            };
            let places: Vec<u64> = (0..64).map(place_of).collect();
            let first = places.iter().take_while(|p| **p == 0).count();
            let last = 64 - places.iter().rev().take_while(|p| **p == 0).count();
            let patched = places.get(first..last).unwrap_or_default();
            for (i, operand) in resolved.operands.iter().enumerate() {
                let context = format!(
                    "{} {} {}",
                    resolved.form.name, operand.operand.name, relocation.name
                );
                let listed = self.model.instructions[form].operands[i]
                    .relocations
                    .contains(&index);
                let linear = matches!(
                    operand.operand.kind,
                    OperandKind::Immediate { .. } | OperandKind::PcRelative { .. }
                );
                let is_label = matches!(operand.operand.kind, OperandKind::PcRelative { .. });
                let whole = relocation.formula == Formula::PcRelative
                    && first == usize::from(operand.operand.low_zeros)
                    && relocation.patches.iter().all(|p| p.rounding == 0);
                let bits: Vec<u64> = operand.bits.iter().map(|bit| 1 << bit).collect();
                let whole = if is_label {
                    whole
                } else {
                    first >= operand.operand.low_zeros.into()
                };
                let varies = samples.iter().any(|values| values[i] != samples[0][i]);
                let expected = fits && linear && varies && bits == patched && whole;
                assert_eq!(listed, expected, "{context}");
                if !listed {
                    continue;
                }
                let mut applied = false;
                for _ in 0..200 {
                    let mut values = self.operands(form);
                    let encoded = resolved.encode(&values).unwrap();
                    let wide: i64 = self.rng.random::<i32>().into();
                    let value = (wide >> self.rng.random_range(0..31))
                        & !(i64::from(relocation.alignment) - 1);
                    let mut place = bytes(encoded);
                    if relocation.apply(value, endianness, &mut place).is_err() {
                        continue;
                    }
                    let rounded = value.wrapping_add(relocation.patches[0].rounding);
                    let (width, zeros) = (operand.bits.len() as u32, operand.operand.low_zeros);
                    let part = (rounded >> first) << zeros;
                    let expected = match operand.operand.kind {
                        OperandKind::Immediate { signed: false } => {
                            part & ((1 << (width + u32::from(zeros))) - 1)
                        }
                        OperandKind::PcRelative { offset } => value + i64::from(offset),
                        _ => {
                            let unused = 64 - width - u32::from(zeros);
                            part << unused >> unused
                        }
                    };
                    values[i] = expected;
                    // Text with this value belongs to another form.
                    if resolved.encode(&values).is_err() {
                        continue;
                    }
                    // The other operands keep their values.
                    let decoded = resolved.decode(word(&place)).unwrap();
                    assert_eq!(decoded, values, "{context} {value:#x}");
                    applied = true;
                }
                assert!(applied, "{context}: never applied");
            }
        }
    }

    /// Runs the steps of an idiom in random states. `check` gets the argument
    /// of the last step, the states before and after, and where the last step
    /// jumps. Only the last may jump.
    fn run_idiom(
        &mut self,
        steps: &[Idiom],
        mut check: impl FnMut(&Self, Option<i64>, &TestState, &TestState, Option<u128>),
    ) {
        for _ in 0..300 {
            let mut state = TestState::new(self.machine(), &mut self.rng);
            // Every register can hold a code address.
            let alignment = self.machine().instruction_alignment;
            for (_, value) in state.registers.iter_mut() {
                *value &= !(alignment.max(4) - 1);
            }
            let own = self.rng.random_range(0..1u32 << 20) * alignment;
            state.set_own_address(own);
            let mut after = state.clone();
            let (mut argument, mut target) = (None, None);
            for (index, idiom) in steps.iter().enumerate() {
                let random = self.operands(idiom.form);
                let operands = idiom.operands.iter().zip(random);
                let operands: Vec<_> = operands
                    .map(|(operand, random)| match operand {
                        IdiomOperand::Value(value) => *value,
                        IdiomOperand::Argument => *argument.insert(random),
                    })
                    .collect();
                let decoded = self.decoded(idiom.form, &operands);
                let prepared = PreparedInstruction::for_machine(&decoded, self.machine());
                let writes = prepared.unwrap().writes(&after).unwrap();
                target = writes.pc();
                after.commit(&writes);
                if index + 1 < steps.len() {
                    assert_eq!((argument, target), (None, None));
                    after.set_own_address(after.own_address().wrapping_add(self.after(idiom.form)));
                }
            }
            check(self, argument, &state, &after, target);
        }
    }

    /// Checks every idiom by running it.
    pub fn check_idioms(&mut self) {
        let model = self.model;
        let abi = model.abi;
        let isa = &self.machine().isa;
        let alignment = self.machine().instruction_alignment;
        let changed = move |before: &TestState, after: &TestState, except: &[_]| {
            let registers = isa.registers.iter().chain([&isa.pc]);
            let mut registers = registers.filter(|r| !except.contains(*r));
            registers.any(|r| before.get(*r) != after.get(*r))
        };
        let one = std::slice::from_ref;
        self.run_idiom(
            one(&model.idioms.nop),
            |_, argument, before, after, target| {
                assert_eq!((argument, target), (None, None));
                assert!(!changed(before, after, &[]) && after.stored.is_empty());
            },
        );

        let sp = isa.sp.register;
        let mut pushed = None;
        let idioms = [
            (Some(one(&model.idioms.jump)), true, false),
            (Some(one(&model.idioms.jump_register)), false, false),
            (Some(&model.idioms.call[..]), true, true),
            (model.idioms.call_register.as_deref(), false, true),
        ];
        // Steps before the jump change the PC, and may change registers that a
        // call may change.
        let is_free = |register: &ArchitecturalRegister| {
            let role = abi.registers.get(*register);
            role.is_some_and(|role| role.preservation == Preservation::Caller)
                && !abi.call.arguments.contains(register)
        };
        for (steps, is_label, is_call) in idioms {
            let Some(steps) = steps else { continue };
            let last = steps.last().unwrap();
            let free = isa.registers.iter().copied();
            let free = free.filter(is_free).chain([isa.pc]);
            let free: Vec<_> = free.filter(|_| steps.len() > 1).collect();
            let sizes = steps.iter().map(|idiom| self.after(idiom.form));
            let size: u32 = sizes.sum();
            let mut arrived = false;
            self.run_idiom(steps, |this, argument, before, after, actual| {
                let argument = argument.expect("an argument");
                let index = last.operands.iter();
                let index = index.clone().position(|o| *o == IdiomOperand::Argument);
                let index = index.unwrap();
                let resolved = &model.syntax.forms[last.form].operands[index];
                let target = if !is_label {
                    // A push changes the stack pointer.
                    let changed = |r| free.contains(r) || steps.len() > 1 && *r == sp;
                    if this.named(last.form, index, argument).iter().any(changed) {
                        return;
                    }
                    let values = vec![argument; last.operands.len()];
                    this.base(last.form, &values, Base::Operand(index), before)
                } else if let OperandKind::PcRelative { .. } = resolved.operand.kind {
                    // The last step has the label.
                    let jump = size - this.after(last.form);
                    before
                        .own_address()
                        .wrapping_add(jump)
                        .wrapping_add(argument as u32)
                } else {
                    argument as u32
                };
                if !target.is_multiple_of(alignment) {
                    return;
                }
                arrived = true;
                assert_eq!(actual, Some(target.into()));
                let link = before.own_address().wrapping_add(size);
                let changed = |except: &[_]| changed(before, after, &[except, &free].concat());
                match abi.registers.return_address {
                    ReturnAddress::Register(register) if is_call => {
                        assert_eq!(after.get(register), link);
                        assert!(!changed(&[isa.pc, register]));
                        assert!(after.stored.is_empty());
                    }
                    ReturnAddress::Stack { offset } if is_call => {
                        let slot = after.get(sp).wrapping_add(offset as u32);
                        assert_eq!(after.word(slot), link);
                        assert_eq!(after.stored.len(), 4);
                        let distance = before.get(sp).wrapping_sub(after.get(sp));
                        assert_eq!(*pushed.get_or_insert(distance), distance);
                        assert!(!changed(&[isa.pc, sp]));
                    }
                    _ => {
                        assert!(!changed(&[isa.pc]));
                        assert!(after.stored.is_empty());
                    }
                }
            });
            assert!(arrived, "no run went to an aligned target");
        }
        self.run_idiom(one(&model.idioms.ret), |_, _, before, after, actual| {
            let target = match abi.registers.return_address {
                ReturnAddress::Register(register) => before.get(register),
                ReturnAddress::Stack { offset } => {
                    let popped = after.get(sp).wrapping_sub(before.get(sp));
                    assert_eq!(pushed, Some(popped));
                    before.word(before.get(sp).wrapping_add(offset as u32))
                }
            };
            if target.is_multiple_of(alignment) {
                assert_eq!(actual, Some(target.into()));
            }
            assert!(!changed(before, after, &[isa.pc, sp]));
            assert!(after.stored.is_empty());
        });
    }

    /// Every check on every form.
    pub fn check_all(&mut self, runs: usize) {
        self.check_forms(0..self.model.instructions.len(), runs);
        self.check_idioms();
    }

    pub fn check_forms(&mut self, forms: impl Iterator<Item = usize>, runs: usize) {
        for form in forms {
            self.check_form(form, runs);
            self.check_relocations(form);
            let transfer = self.model.instructions[form].transfer.as_ref();
            if let Some(inverse) = transfer.and_then(|t| t.inverse) {
                self.check_inverse(form, inverse);
            }
        }
    }
}

/// An instruction with the raw bits of its operands.
#[derive(Clone, Debug)]
pub struct Step {
    pub form: usize,
    pub raw: Vec<u64>,
}

impl Step {
    /// The instruction, if these operands encode one.
    pub fn decoded(&self, model: &TargetModel) -> Option<DecodedInstruction> {
        decoded(&model.syntax.forms[self.form], &self.raw)
    }

    /// What the instruction writes, or the requirement that it breaks.
    pub fn writes(
        &self,
        model: &TargetModel,
        state: &TestState,
    ) -> Result<WriteSet, RequirementKind> {
        let decoded = self.decoded(model).ok_or(RequirementKind::Encodable)?;
        let prepared = PreparedInstruction::for_machine(&decoded, model.machine).unwrap();
        let writes = prepared.writes(state).map_err(|error| match error {
            EvalError::Memory {
                fault: Fault::Misaligned,
                ..
            } => RequirementKind::Aligned,
            EvalError::ConflictingRegisterWrite { .. }
            | EvalError::ConflictingMemoryWrite { .. } => RequirementKind::DistinctWrites,
            _ => panic!("{decoded:?}: {error}"),
        })?;
        if self.loses_access(model, state, &writes) {
            return Err(RequirementKind::Accesses);
        }
        match writes.undefined() {
            Some(reason) => Err(RequirementKind::Defined(reason.into())),
            None => Ok(writes),
        }
    }
}

/// The raw values with which a register operand names a hard-wired register, and
/// all others.
pub fn registers(model: &TargetModel, form: usize, operand: usize) -> (Vec<u64>, Vec<u64>) {
    let resolved = &model.syntax.forms[form].operands[operand];
    if resolved.operand.kind != OperandKind::Register {
        return (vec![], vec![]);
    }
    let named = &model.instructions[form].operands[operand].registers;
    let is_hard_wired = |r| model.abi.registers.constant(r).is_some();
    let (hard_wired, others): (Vec<_>, Vec<_>) = named
        .iter()
        .partition(|(_, register)| is_hard_wired(*register));
    let raw = |named: Vec<&(i64, _)>| {
        let raw = named.iter().map(|(value, _)| resolved.encode(*value));
        raw.collect::<Result<_, _>>().unwrap()
    };
    (raw(hard_wired), raw(others))
}

impl Step {
    /// Whether the instruction accesses more memory if a hard-wired register in
    /// an operand is replaced by another one. `writes` is what it does now.
    fn loses_access(&self, model: &TargetModel, state: &TestState, writes: &WriteSet) -> bool {
        let state = state.clone();
        let accessed = |writes: &WriteSet| state.take_loads().len() + writes.memory().len();
        let run = |step: &Self| {
            let decoded = step.decoded(model)?;
            let prepared = PreparedInstruction::for_machine(&decoded, model.machine).unwrap();
            Some(prepared.writes(&state))
        };
        state.take_loads();
        run(self);
        let now = accessed(writes);
        let facts = &model.instructions[self.form].operands;
        (0..self.raw.len()).any(|position| {
            let (hard_wired, others) = registers(model, self.form, position);
            if !hard_wired.contains(&self.raw[position]) {
                return false;
            }
            // Some can be impossible together with the other operands.
            others.iter().step_by(7).any(|raw| {
                let mut other = self.clone();
                other.raw[position] = *raw;
                state.take_loads();
                match run(&other) {
                    Some(Ok(writes)) => accessed(&writes) > now,
                    // It gets to an access that did not happen before. But another
                    // base register just gives another address.
                    Some(Err(EvalError::Memory { .. })) => !facts[position].access.read,
                    _ => false,
                }
            })
        })
    }
}

/// The state before a sequence, together with values for the unknown ones.
#[derive(Clone)]
pub struct Before<'m> {
    pub state: TestState<'m>,
    unknown: HashMap<BitWord, BitWord>,
}

impl<'m> Before<'m> {
    pub fn new(state: TestState<'m>) -> Self {
        Self {
            state,
            unknown: HashMap::new(),
        }
    }

    pub fn set(&mut self, unknown: &Expr, value: u128) {
        let width = unknown.expr_width().unwrap();
        let number = unknown_selector(unknown);
        self.unknown.insert(number, BitWord::new(value, width));
    }

    /// Chooses a value for everything that the instructions leave unknown, if it has none.
    pub fn fill_unknown(&mut self, sequence: &Sequence, rng: &mut StdRng) {
        for write in sequence.unknown_writes() {
            if self.read_register(unknown_selector(&write.value)).is_err() {
                self.set(&write.value, rng.random());
            }
        }
    }

    /// What this instruction of the sequence leaves unknown: the selectors of the registers,
    /// and their values.
    pub fn left(&self, sequence: &Sequence, instruction: usize) -> Vec<(BitWord, BitWord)> {
        let order = self.state.machine.data_endianness;
        let defined = sequence.in_state(self).unwrap();
        let value = |expr: &Expr| evaluate_with_endianness(expr, &defined, order).unwrap();
        let writes = sequence.unknown_writes().iter();
        let writes = writes.filter(|w| w.instruction == instruction);
        let writes = writes.filter(|w| value(&w.condition).value == 1);
        writes
            .map(|w| (value(&w.register), value(&w.value)))
            .collect()
    }

    /// Takes everything that a counterexample has, and leaves the rest. What it
    /// has for a hard-wired register is what nothing can ever read.
    pub fn set_example(&mut self, model: &TargetModel, example: &Example) {
        let isa = &self.state.machine.isa;
        for (&selector, &value) in &example.registers {
            let mut registers = isa.registers.iter();
            if selector == selector_of(isa.pc) {
                self.state.set_own_address(value.value as u32);
            } else if let Some(register) = registers.find(|r| selector_of(**r) == selector) {
                let constant = model.abi.registers.constant(*register);
                let value = constant.unwrap_or(value.value as u32);
                self.state.set(*register, value);
            } else {
                self.unknown.insert(selector, value);
            }
        }
        for (&address, &byte) in &example.memory {
            self.state.set_byte(address as u32, byte);
        }
    }
}

impl ReadState for Before<'_> {
    fn read_register(&self, selector: BitWord) -> Result<BitWord, Fault> {
        if let Some(value) = self.unknown.get(&selector) {
            return Ok(*value);
        }
        let value = self.state.read_register(selector)?;
        let pc = self.state.machine.isa.pc;
        // Between instructions, the PC is an address without an offset.
        Ok(match selector == selector_of(pc) {
            true => BitWord::new(self.state.own_address().into(), 32),
            false => value,
        })
    }

    fn register_width(&self, selector: BitWord) -> Result<u16, Fault> {
        self.read_register(selector).map(|value| value.width)
    }

    fn read_byte(&self, address: u128) -> Result<u8, Fault> {
        Ok(self.state.byte(address as u32))
    }

    fn check_store(&self, _address: u128) -> Result<(), Fault> {
        Ok(())
    }
}

/// The register that no ISA has and that stands for an unknown value.
fn unknown_selector(unknown: &Expr) -> BitWord {
    if let Expr::ReadRegister { register, .. } = unknown
        && let Expr::Const { value, width } = **register
    {
        return BitWord::new(value, width);
    }
    panic!("{unknown:?} is not an unknown value");
}

/// How instructions name a register.
fn selector_of(register: ArchitecturalRegister) -> BitWord {
    BitWord::new(register.identifier.into(), register.identifier_width.into())
}

/// The instruction with these raw operands, if they encode one.
fn decoded(form: &ResolvedForm, raw: &[u64]) -> Option<DecodedInstruction> {
    let fixed = form.pattern.bits.iter();
    let fixed = fixed.fold(0, |bits: u64, bit| bits << 1 | u64::from(*bit == Bit::High));
    let operands = form.operands.iter().zip(raw);
    let word = operands.fold(fixed, |word, (operand, raw)| word | operand.insert(*raw));
    form.is_encoding(word).then(|| {
        let found = DecodeMatch {
            instruction: form.instruction,
            form: form.encoding,
        };
        found.decode(&word_to_bits(word.into(), form.pattern.len()))
    })
}

/// Index of a form, by name.
pub fn form_index(model: &TargetModel, name: &str) -> usize {
    let mut forms = model.syntax.forms.iter();
    let index = forms.position(|f| f.form.name == name);
    index.unwrap_or_else(|| panic!("no form {name}"))
}

/// The facts about a form, by name.
pub fn form<'m>(model: &'m TargetModel, name: &str) -> &'m model::InstructionModel {
    &model.instructions[form_index(model, name)]
}

/// The name of a transfer's inverse.
pub fn inverse<'m>(model: &'m TargetModel, name: &str) -> Option<&'m str> {
    let inverse = form(model, name).transfer.as_ref()?.inverse?;
    Some(&model.syntax.forms[inverse].form.name)
}

/// Names of a form's relocations, for the operand with this name.
pub fn relocations<'m>(model: &'m TargetModel, name: &str, operand: &str) -> Vec<&'m str> {
    let index = form_index(model, name);
    let mut operands = model.syntax.forms[index].operands.iter();
    let operand = operands.position(|o| o.operand.name == operand).unwrap();
    let relocations = &model.instructions[index].operands[operand].relocations;
    let all = &model.abi.elf.relocations;
    relocations.iter().map(|&r| all[r].name.as_str()).collect()
}
