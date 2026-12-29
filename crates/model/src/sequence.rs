//! Turns a sequence of instructions into expressions.
//!
//! This is the only code that does so. The effects of each instruction come from
//! [`crate::form`], like those that the model is derived from.
//!
//! The state before the sequence is unknown: a register is a `ReadRegister` of
//! the ISA's register number, and memory is a `ReadMemory`. Everything else is
//! an expression over this state and over the caller's unknown values.
use std::collections::HashMap;

use isa_spec::{
    claim::Definition,
    instruction_semantics::{
        Effect, Expr, bool_const, concat, constant, extract, read_memory, read_register, sub,
        unsigned_less_than,
    },
    isa_specification::ArchitecturalRegister,
    semantic_matching::BitWord,
    syntax::OperandKind,
};

use crate::{
    TargetModel,
    context::{Context, all, any, both, constant_value, either, negate, number, same_number},
    form::{Reached, Read, choose, encodable, fold, offset, reads, resolve, written_value},
    instruction::is_multiple,
};

/// What the instructions of a target do, for sequences of them.
pub struct Semantics<'a> {
    model: &'a TargetModel<'a>,
    context: Context<'a>,
}

impl<'a> Semantics<'a> {
    pub fn new(model: &'a TargetModel<'a>) -> Self {
        Self {
            model,
            context: Context::new(model.machine, model.abi),
        }
    }

    /// A value that nothing is known about, for an operand or for anything else
    /// that a claim is about. The same number is always the same value.
    pub fn unknown(&self, number: u16, width: u16) -> Expr {
        self.context.unknown(number, width)
    }

    /// The empty sequence, in a state that nothing is known about.
    pub fn sequence(&self) -> Sequence<'_> {
        Sequence {
            semantics: self,
            length: 0,
            size: 0,
            definitions: vec![],
            names: HashMap::new(),
            register_writes: vec![],
            memory_writes: vec![],
            memory_reads: vec![],
            requirements: vec![],
        }
    }
}

/// A write to a register, also to the PC, which gets the target of a jump.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegisterWrite {
    /// Position in the sequence.
    pub instruction: usize,
    /// The write happens if this one-bit expression is 1.
    pub condition: Expr,
    /// The register's number, which can depend on unknown operands.
    pub register: Expr,
    pub value: Expr,
}

/// A store, wherever it goes. Stores to the stack are like all others.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryWrite {
    pub instruction: usize,
    pub condition: Expr,
    pub address: Expr,
    /// Has 8 bits for each byte, in the byte order of the machine.
    pub value: Expr,
    pub bytes: u16,
}

/// A load, also if the sequence itself has stored the bytes before.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryRead {
    pub instruction: usize,
    pub condition: Expr,
    pub address: Expr,
    pub bytes: u16,
}

/// Something without which the expressions do not describe the sequence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Requirement {
    pub instruction: usize,
    pub kind: RequirementKind,
    /// A one-bit expression that must be 1.
    pub holds: Expr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RequirementKind {
    /// The ISA has an encoding with these operands.
    Encodable,
    /// The instruction, which is not the last one, does not write the PC.
    Continues,
    /// The instruction writes no register and no byte twice. The ISA does not say
    /// which value would stay.
    DistinctWrites,
    /// Every access that the instruction makes is aligned, if the machine needs
    /// that.
    Aligned,
}

/// Instructions that run one after another, and what they do.
///
/// The expressions describe a run only if all [requirements](Self::requirements)
/// hold. They are not assumptions that a proof may simply make: whoever claims
/// that the sequence does something must also show that they hold.
///
/// Large values have names, which [`Self::definitions`] explains, so that
/// expressions stay small however long the sequence is. Every claim about them
/// needs these definitions.
///
/// Before an instruction runs, the PC has the instruction's own address, and the
/// instruction reads that plus the machine's offset. Delay slots are not
/// modelled. A jump writes the PC at once, so the instructions in its slots are
/// not part of the sequence.
#[derive(Clone)]
pub struct Sequence<'s> {
    semantics: &'s Semantics<'s>,
    /// Number of instructions.
    length: usize,
    /// Their size in bytes.
    size: i64,
    definitions: Vec<Definition>,
    /// The name of each value that has one.
    names: HashMap<Expr, Expr>,
    /// In the order in which they happen.
    register_writes: Vec<RegisterWrite>,
    memory_writes: Vec<MemoryWrite>,
    memory_reads: Vec<MemoryRead>,
    requirements: Vec<Requirement>,
}

impl Sequence<'_> {
    pub fn definitions(&self) -> &[Definition] {
        &self.definitions
    }

    /// Every write to a register, in the order in which they happen.
    pub fn register_writes(&self) -> &[RegisterWrite] {
        &self.register_writes
    }

    /// Every write to memory, in the order in which they happen.
    pub fn memory_writes(&self) -> &[MemoryWrite] {
        &self.memory_writes
    }

    /// Every read of memory. A load that the ISA makes only if its result is
    /// kept has a condition that says so.
    pub fn memory_reads(&self) -> &[MemoryRead] {
        &self.memory_reads
    }

    /// Without those that always hold.
    pub fn requirements(&self) -> &[Requirement] {
        &self.requirements
    }

    /// The address after the last instruction. If that is not a jump, the PC has
    /// this value.
    pub fn next_address(&self) -> Expr {
        let pc = self.semantics.context.machine.isa.pc;
        offset(read_register(number(pc), 32), self.size)
    }

    /// The value of a register after the sequence. Its number can be unknown.
    /// Then the value is right only for numbers of registers with this width, and
    /// says nothing about others, such as flags.
    ///
    /// Fails if the selector can name no register with this width. Nothing would
    /// have written that, so it would seem to keep its value.
    pub fn register(&mut self, selector: &Expr, width: u16) -> Result<Expr, String> {
        let mut nameable = self.semantics.context.nameable(selector);
        if !nameable.any(|register| u16::from(register.width) == width) {
            return Err(format!("{selector:?} names no register with {width} bits"));
        }
        let selector = self.name(selector.clone());
        let value = self.read(&selector, width, self.next_address());
        let context = &self.semantics.context;
        let value = context.unless_constant(selector, value, width, |_| true);
        Ok(self.name(value))
    }

    /// `bytes` bytes of memory after the sequence, as a load would read them.
    ///
    /// Fails if a load could not read them, for example because the address does
    /// not have 32 bits. No store has another kind of address, so memory would
    /// seem to keep its value there.
    pub fn memory(&mut self, address: &Expr, bytes: u16) -> Result<Expr, String> {
        check_access(address, bytes.saturating_mul(8))?;
        let address = self.name(address.clone());
        let value = self.load(&address, bytes);
        Ok(self.name(value))
    }

    /// The same value in a short form. Without a name, an expression that uses a
    /// value twice contains it twice.
    pub fn name(&mut self, value: Expr) -> Expr {
        let is_short = match &value {
            Expr::Const { .. } => true,
            Expr::ReadRegister { register, .. } => constant_value(register).is_some(),
            _ => false,
        };
        if is_short {
            return value;
        }
        if let Some(name) = self.names.get(&value) {
            return name.clone();
        }
        let width = value.expr_width().expect("the evaluator has checked it");
        let name = self.semantics.context.new_name();
        let read = Definition::read(name, width);
        self.names.insert(value.clone(), read.clone());
        self.definitions.push(Definition { name, value });
        read
    }

    /// Adds an instruction at the end. `form` is an index in the syntax table,
    /// and `operands` has the raw bits of each operand, as
    /// [`ResolvedOperand::encode`](isa_spec::syntax::ResolvedOperand::encode)
    /// gives them. A constant can stand beside any other expression over the
    /// state before the sequence and unknown values, but not over the names of
    /// another sequence.
    ///
    /// After an error, the sequence is as before.
    pub fn push(&mut self, form: usize, operands: &[Expr]) -> Result<(), String> {
        let model = self.semantics.model;
        let context = &self.semantics.context;
        let syntax = &model.syntax.forms[form];
        let at = |problem: &str| format!("{}: {problem}", syntax.form.name);
        if syntax.form.side_effects {
            return Err(at("it has effects that the ISA does not describe"));
        }
        let widths = syntax.operands.iter().map(|o| Some(o.bits.len() as u16));
        if !widths.eq(operands.iter().map(Expr::expr_width)) {
            return Err(at("the operands do not have the widths of its fields"));
        }
        let chosen = operands.iter().map(|operand| match operand {
            Expr::Const { value, .. } => Some(*value as u64),
            _ => None,
        });
        let chosen: Vec<_> = chosen.collect();
        let (effects, _) = resolve(context, syntax, &chosen)?
            .ok_or_else(|| at("the ISA does not allow these operands"))?;
        let reads = reads(context, &effects);
        let operands_named = |index: usize| {
            let kind = &syntax.operands[index].operand.kind;
            let registers = &model.instructions[form].operands[index].registers;
            (*kind == OperandKind::Register).then_some(&registers[..])
        };
        check_widths(context, operands_named, &effects, &reads).map_err(|e| at(&e))?;

        self.require_that_the_last_one_continues();
        let instruction = self.length;
        let operands = operands.iter().map(|operand| self.name(operand.clone()));
        let operands: Vec<_> = operands.collect();
        let encodable = encodable(syntax, &chosen, &operands);
        self.require(instruction, RequirementKind::Encodable, encodable);

        // All reads are from the state before the instruction, so its own writes
        // are added at the end.
        let mut accesses = vec![];
        for reached in reads {
            let Read::Memory { address, width } = reached.read else {
                continue;
            };
            let path = reached.path.iter().map(|part| self.insert(part, &operands));
            let condition = all(path.collect::<Vec<_>>());
            let address = self.insert(&address, &operands);
            let read = MemoryRead {
                instruction,
                condition: self.name(condition),
                address: self.name(address),
                bytes: width / 8,
            };
            if constant_value(&read.condition) != Some(BitWord::bool(false))
                && !accesses.contains(&read)
            {
                accesses.push(read);
            }
        }
        let (mut registers, mut memory) = (vec![], vec![]);
        for effect in &effects {
            let mut part = |expr: &Expr| {
                let part = self.insert(expr, &operands);
                self.name(part)
            };
            let (Effect::WriteRegister { guard, .. } | Effect::WriteMemory { guard, .. }) = effect;
            let condition = part(guard);
            if constant_value(&condition) == Some(BitWord::bool(false)) {
                continue;
            }
            match effect {
                Effect::WriteRegister {
                    register, value, ..
                } => registers.push(RegisterWrite {
                    instruction,
                    condition,
                    register: part(register),
                    value: part(value),
                }),
                Effect::WriteMemory {
                    address,
                    value,
                    width,
                    ..
                } => memory.push(MemoryWrite {
                    instruction,
                    condition,
                    address: part(address),
                    value: part(value),
                    bytes: width / 8,
                }),
            }
        }
        let distinct = distinct(&registers, &memory);
        self.require(instruction, RequirementKind::DistinctWrites, distinct);
        if context.machine.strict_alignment {
            let reads = accesses.iter().map(|r| (&r.condition, &r.address, r.bytes));
            let writes = memory.iter().map(|w| (&w.condition, &w.address, w.bytes));
            let aligned = reads.chain(writes).map(|(condition, address, bytes)| {
                let aligned = is_multiple(address.clone(), bytes.into());
                either(negate(condition.clone()), aligned)
            });
            self.require(instruction, RequirementKind::Aligned, all(aligned));
        }
        self.memory_reads.extend(accesses);
        self.register_writes.extend(registers);
        self.memory_writes.extend(memory);
        self.length += 1;
        self.size += i64::from(model.instructions[form].size);
        Ok(())
    }

    fn require(&mut self, instruction: usize, kind: RequirementKind, holds: Expr) {
        if constant_value(&holds) != Some(BitWord::bool(true)) {
            let holds = self.name(holds);
            self.requirements.push(Requirement {
                instruction,
                kind,
                holds,
            });
        }
    }

    /// The next instruction runs only if the last one did not jump.
    fn require_that_the_last_one_continues(&mut self) {
        let Some(last) = self.length.checked_sub(1) else {
            return;
        };
        let pc = number(self.semantics.context.machine.isa.pc);
        let writes = self.register_writes.iter();
        let jumps = any(writes
            .filter(|write| write.instruction == last)
            .map(|write| both(write.condition.clone(), same_number(&write.register, &pc))));
        self.require(last, RequirementKind::Continues, negate(jumps));
    }

    /// Replaces the operands and the state in an expression of the next
    /// instruction by what they are at this point.
    fn insert(&mut self, expr: &Expr, operands: &[Expr]) -> Expr {
        let context = &self.semantics.context;
        if let Some(index) = context.as_operand(expr) {
            return operands[index].clone();
        }
        match expr {
            Expr::ReadRegister { register, width } => {
                let selector = self.insert(register, operands);
                let selector = self.name(selector);
                let read_offset = context.machine.pc_read_offset;
                let pc = offset(self.next_address(), read_offset.into());
                // The effects already have the values of hard-wired registers.
                let value = self.read(&selector, *width, pc);
                self.name(value)
            }
            Expr::ReadMemory { address, width } => {
                let address = self.insert(address, operands);
                let address = self.name(address);
                let value = self.load(&address, width / 8);
                self.name(value)
            }
            Expr::Select {
                condition,
                when_true,
                when_false,
            } => {
                let [condition, when_true, when_false] =
                    [condition, when_true, when_false].map(|part| self.insert(part, operands));
                choose(condition, when_true, when_false)
            }
            _ => {
                let inserted = expr
                    .clone()
                    .map_children(|child| self.insert(&child, operands));
                fold(inserted).expect("the evaluator has checked the widths")
            }
        }
    }

    /// A register after the instructions so far, if it is not hard-wired. A read
    /// of the PC gives `pc`, unless the last instruction has written it.
    fn read(&self, selector: &Expr, width: u16, pc: Expr) -> Expr {
        let context = &self.semantics.context;
        let is_pc = match width {
            32 => same_number(selector, &number(context.machine.isa.pc)),
            _ => bool_const(false),
        };
        let before = choose(is_pc, pc, read_register(selector.clone(), width));
        let writes = self.register_writes.iter();
        let writes = writes.map(|write| (&write.condition, &write.register, &write.value));
        written_value(writes, selector, width, before)
    }

    /// Memory after the instructions so far. Every byte can come from another
    /// store, and addresses wrap around.
    fn load(&self, address: &Expr, bytes: u16) -> Expr {
        if self.memory_writes.is_empty() {
            return read_memory(address.clone(), 8 * bytes);
        }
        let order = self.semantics.context.machine.data_endianness;
        let count = usize::from(bytes);
        // The most significant byte comes first.
        let loaded = (0..count).rev().map(|position| {
            let distance = order.byte_position(position, count);
            self.load_byte(offset(address.clone(), distance as i64))
        });
        match bytes {
            1 => self.load_byte(address.clone()),
            _ => concat(loaded),
        }
    }

    fn load_byte(&self, address: Expr) -> Expr {
        let order = self.semantics.context.machine.data_endianness;
        let before = read_memory(address.clone(), 8);
        // The last store that covers the address counts.
        self.memory_writes.iter().fold(before, |before, write| {
            let count = usize::from(write.bytes);
            (0..count).fold(before, |before, index| {
                let stored = offset(write.address.clone(), index as i64);
                let here = both(write.condition.clone(), same_number(&stored, &address));
                let low = 8 * order.byte_position(index, count) as u16;
                let byte = match count {
                    1 => write.value.clone(),
                    _ => extract(write.value.clone(), low + 7, low),
                };
                choose(here, byte, before)
            })
        })
    }
}

/// Whether the enabled writes of one instruction have different places.
fn distinct(registers: &[RegisterWrite], memory: &[MemoryWrite]) -> Expr {
    let mut clashes = vec![];
    for (index, a) in registers.iter().enumerate() {
        for b in &registers[index + 1..] {
            clashes.push(all([
                same_number(&a.register, &b.register),
                a.condition.clone(),
                b.condition.clone(),
            ]));
        }
    }
    for (index, a) in memory.iter().enumerate() {
        for b in &memory[index + 1..] {
            // Two areas overlap if one of them contains the start of the other.
            let starts_in = |inner: &MemoryWrite, outer: &MemoryWrite| {
                let distance = sub(inner.address.clone(), outer.address.clone());
                unsigned_less_than(distance, constant(outer.bytes.into(), 32))
            };
            clashes.push(all([
                either(starts_in(a, b), starts_in(b, a)),
                a.condition.clone(),
                b.condition.clone(),
            ]));
        }
    }
    negate(any(clashes))
}

/// Refuses an access that no expression describes: the address must have 32
/// bits, and the number of bytes must be 1, 2, 4, 8 or 16.
fn check_access(address: &Expr, width: u16) -> Result<(), String> {
    match address.expr_width() {
        _ if width % 8 != 0 || !(width / 8).is_power_of_two() || width > 128 => {
            Err(format!("it accesses {width} bits at once"))
        }
        Some(32) => Ok(()),
        _ => Err("its addresses do not have 32 bits".to_owned()),
    }
}

/// Refuses what the expressions could not describe. Z3 would take a register
/// that is accessed with another width for a different one. `named` has the
/// registers that a register operand can name.
fn check_widths<'r>(
    context: &Context,
    named: impl Fn(usize) -> Option<&'r [(i64, ArchitecturalRegister)]>,
    effects: &[Effect],
    reads: &[Reached],
) -> Result<(), String> {
    let check_register = |selector: &Expr, width: Option<u16>| {
        // An operand that some encoding has never names the others, and every
        // claim about the sequence requires such an encoding.
        let by_operand = match Vec::from_iter(context.operands_in(selector))[..] {
            [index] => named(index),
            _ => None,
        };
        let registers: Vec<_> = match by_operand {
            Some(named) => named.iter().map(|(_, register)| *register).collect(),
            None => context.nameable(selector).collect(),
        };
        let mut widths = registers.iter().map(|r| Some(u16::from(r.width)));
        match !registers.is_empty() && widths.all(|known| known == width) {
            true => Ok(()),
            false => Err("it uses a register with a width that is not its own".to_owned()),
        }
    };
    for effect in effects {
        match effect {
            Effect::WriteRegister {
                register, value, ..
            } => check_register(register, value.expr_width())?,
            Effect::WriteMemory { address, width, .. } => check_access(address, *width)?,
        }
    }
    for reached in reads {
        match &reached.read {
            Read::Register { selector, width } => check_register(selector, Some(*width))?,
            Read::Memory { address, width } => check_access(address, *width)?,
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use isa_spec::instruction_semantics::{add, zero_extend};

    use super::*;

    /// RV32IM has no such instruction, so the effects are made up. The flag is
    /// numbered like the general registers, and the operand cannot name it.
    #[test]
    fn accesses_that_no_expression_describes_are_refused() {
        let (mut machine, abi) = (isa_riscv::machine(), isa_riscv::abi::ilp32());
        let register = |identifier, identifier_width, width| ArchitecturalRegister {
            identifier,
            identifier_width,
            width,
        };
        let flag = register(31, 5, 1);
        let isa = &mut machine.isa;
        isa.registers.retain(|r| *r != register(31, 5, 32));
        isa.registers.push(flag);
        let context = Context::new(&machine, &abi);
        let named = [(1, register(1, 5, 32)), (2, register(2, 5, 32))];
        let with_flag = [(1, register(1, 5, 32)), (31, flag)];
        let [operand, other, anything] = [0, 1, 2].map(|index| context.operand(index, 5));
        let x1 = constant(1, 5);
        let read = |selector: &Expr, width| read_register(selector.clone(), width);
        let word = || read(&x1, 32);
        let half = || constant(0, 16);
        let store = |address, value, width| Effect::write_memory(address, value, width);
        let set = |selector: &Expr, value| Effect::write_register(selector.clone(), value);
        let load = |address, width| {
            let loaded = read_memory(address, width);
            set(
                &x1,
                if width < 32 {
                    zero_extend(loaded, 32)
                } else {
                    loaded
                },
            )
        };
        let good = [
            set(&x1, word()),
            set(&operand, read(&operand, 32)),
            set(&number(flag), read(&number(flag), 1)),
            store(word(), word(), 32),
            load(add(word(), word()), 16),
        ];
        let register_width = "width that is not its own";
        let bad = [
            (set(&x1, half()), register_width),
            (set(&x1, zero_extend(read(&x1, 16), 32)), register_width),
            (set(&operand, half()), register_width),
            // It can name the flag too, or anything.
            (set(&other, word()), register_width),
            (set(&anything, word()), register_width),
            (set(&number(flag), word()), register_width),
            // No register has this number.
            (set(&constant(1, 6), word()), register_width),
            (store(half(), word(), 32), "do not have 32 bits"),
            (load(half(), 16), "do not have 32 bits"),
            (store(word(), constant(0, 24), 24), "24 bits at once"),
            (load(word(), 24), "24 bits at once"),
        ];
        let check = |effect| {
            let effects = [effect];
            let named = |index| [Some(&named[..]), Some(&with_flag[..]), None][index];
            check_widths(&context, named, &effects, &reads(&context, &effects))
        };
        for effect in good {
            assert_eq!(check(effect.clone()), Ok(()), "{effect:?}");
        }
        for (effect, message) in bad {
            let error = check(effect.clone()).unwrap_err();
            assert!(error.contains(message), "{error} for {effect:?}");
        }
    }
}
