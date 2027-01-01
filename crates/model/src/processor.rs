//! Answers to questions that LLVM asks each backend about its processor.
//!
//! LLVM's general passes choose with them between programs that do the same, above all
//! for loops. So a wrong answer makes slower code, and not a wrong program. There is one
//! exception: LLVM relies on a yes for an address that is only a register. So the generated
//! backend says yes to it by itself, whatever is found here.
//!
//! All answers come from the ISA description and the ABI, and none from the rules of a
//! compiler. So LLVM can choose an address for which a rule is missing, and then needs one
//! more instruction.
use std::collections::{BTreeSet, HashSet};

use isa_spec::{
    instruction_semantics::{Effect, Expr, add, constant, equal, mul, not_expr, sub},
    isa_specification::ArchitecturalRegister,
    syntax::{OperandKind, ResolvedForm},
};

use crate::{
    Base, InstructionModel, TargetModel, Write,
    context::{Context, Sample, any, is_bool, number, same_number},
    form::{Form, Named, Read, is_allowed, reads, reads_in},
    instruction::Facts,
    undescribed_effect,
};

/// Operands with more bits are only read if every value is allowed.
const LISTED_BITS: usize = 16;
/// Address calculations with more choices, such as shifts, are not looked at.
const CHOICES: usize = 1 << 12;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Processor {
    /// Of loads and stores of 1, 2 and 4 bytes. A load of less than 4 bytes counts whether
    /// it extends the sign or not, also if only one of the two has an address.
    pub loads: [Addresses; 3],
    pub stores: [Addresses; 3],
    /// What one instruction can add to a register, also by subtracting.
    pub added: Numbers,
    /// The numbers for which one instruction finds out whether a register is equal to
    /// them, so that a conditional branch can use the result.
    pub compared: Numbers,
    /// How many registers the allocator may use.
    pub registers: usize,
    /// How many bits each of them has.
    pub register_bits: u8,
}

impl Processor {
    /// The largest number N so that one instruction can go from a register to everything in
    /// the N bytes after it: each load and store can add every multiple of its size up to N,
    /// and an addition every number up to N. LLVM's pass GlobalMerge puts variables together
    /// up to this size. 0 if the ISA has no such number.
    pub fn common_offset(&self) -> i32 {
        let accesses = [&self.loads, &self.stores].into_iter().flat_map(|sizes| {
            let sizes = [1, 2, 4].into_iter().zip(sizes);
            sizes.map(|(bytes, addresses)| addresses.offsets.reach(bytes))
        });
        accesses.fold(self.added.reach(1), i32::min)
    }
}

/// How the instructions with one kind of access calculate their address.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Addresses {
    /// What they can add to a register.
    pub offsets: Numbers,
    /// Whether the offset alone can be the address, because the register can be one that
    /// is always 0.
    pub absolute: bool,
    /// Bit N: they can add another register, shifted left by N, without an offset.
    pub shifts: u32,
    /// The same for subtracting it.
    pub subtracted_shifts: u32,
}

/// Signed 32-bit numbers, in ascending order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Numbers(pub Vec<Range>);

/// `first`, `first + step` and so on up to `last`. The step of a single number is 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    pub first: i32,
    pub last: i32,
    pub step: u32,
}

impl Range {
    fn contains(&self, value: i32) -> bool {
        (self.first..=self.last).contains(&value)
            && value.abs_diff(self.first).is_multiple_of(self.step)
    }
}

impl Numbers {
    pub fn contains(&self, value: i32) -> bool {
        self.0.iter().any(|range| range.contains(value))
    }

    /// The largest number N so that these numbers have every multiple of `step` from 0 to N.
    /// 0 if they do not even have 0. `step` is a power of two.
    fn reach(&self, step: u32) -> i32 {
        let mut next = 0i32;
        // Each round goes to the end of a range that has all multiples, or one further.
        while let Some(range) = self.0.iter().find(|range| range.contains(next)) {
            let last = match step.is_multiple_of(range.step) {
                true => range.last - (range.last - next) % step as i32,
                false => next,
            };
            match last.checked_add(step as i32) {
                Some(after) => next = after,
                None => return i32::MAX,
            }
        }
        // The next multiple is missing, but those between are none.
        (next - 1).max(0)
    }
}

/// Collects [`Numbers`].
#[derive(Default)]
struct Found {
    listed: BTreeSet<i32>,
    /// Of operands with too many values for a list.
    ranges: Vec<Range>,
}

impl Found {
    fn numbers(self) -> Numbers {
        let mut result = self.ranges;
        let covered = |ranges: &[Range], value| ranges.iter().any(|r| r.contains(value));
        let listed = self.listed.into_iter();
        let listed: Vec<_> = listed.filter(|value| !covered(&result, *value)).collect();
        let mut rest = &listed[..];
        while let [first, others @ ..] = rest {
            let step = others.first().map_or(1, |second| second.abs_diff(*first));
            let same = rest.windows(2).take_while(|w| w[1].abs_diff(w[0]) == step);
            let count = same.count();
            result.push(Range {
                first: *first,
                last: rest[count],
                step,
            });
            rest = &rest[count + 1..];
        }
        result.sort_by_key(|range| (range.first, range.last));
        result.dedup();
        Numbers(result)
    }
}

/// What the instructions with one kind of access have.
#[derive(Default)]
struct Access {
    offsets: Found,
    /// Of each instruction with offsets.
    absolute: Vec<bool>,
    shifts: u32,
    subtracted_shifts: u32,
}

impl Access {
    fn addresses(self) -> Addresses {
        Addresses {
            offsets: self.offsets.numbers(),
            absolute: !self.absolute.is_empty() && self.absolute.iter().all(|is| *is),
            shifts: self.shifts,
            subtracted_shifts: self.subtracted_shifts,
        }
    }
}

struct Search<'a> {
    context: &'a Context<'a>,
    allocatable: HashSet<ArchitecturalRegister>,
    zero: Option<ArchitecturalRegister>,
}

/// An instruction that an address or a calculation with any registers can use.
struct Usable<'m> {
    facts: &'m InstructionModel,
    /// Register operands that it reads, and those that it writes.
    read: Vec<usize>,
    written: Vec<usize>,
}

impl Processor {
    /// The largest number N so that one instruction can go from a register to everything in
    /// the N bytes after it: each load and store can add every multiple of its size up to N,
    /// and an addition every number up to N. LLVM's pass GlobalMerge puts variables together
    /// up to this size. 0 if the ISA has no such number.
    pub fn common_offset(&self) -> i32 {
        let accesses = [&self.loads, &self.stores].into_iter().flat_map(|sizes| {
            let sizes = [1, 2, 4].into_iter().zip(sizes);
            sizes.map(|(bytes, addresses)| addresses.offsets.reach(bytes))
        });
        accesses.fold(self.added.reach(1), i32::min)
    }
}

/// How the instructions with one kind of access calculate their address.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Addresses {
    /// What they can add to a register.
    pub offsets: Numbers,
    /// Whether the offset alone can be the address, because the register can be one that
    /// is always 0.
    pub absolute: bool,
    /// Bit N: they can add another register, shifted left by N, without an offset.
    pub shifts: u32,
    /// The same for subtracting it.
    pub subtracted_shifts: u32,
}

/// Signed 32-bit numbers, in ascending order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Numbers(pub Vec<Range>);

/// `first`, `first + step` and so on up to `last`. The step of a single number is 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    pub first: i32,
    pub last: i32,
    pub step: u32,
}

impl Range {
    fn contains(&self, value: i32) -> bool {
        (self.first..=self.last).contains(&value)
            && value.abs_diff(self.first).is_multiple_of(self.step)
    }
}

impl Numbers {
    pub fn contains(&self, value: i32) -> bool {
        self.0.iter().any(|range| range.contains(value))
    }

    /// The largest number N so that these numbers have every multiple of `step` from 0 to N.
    /// 0 if they do not even have 0. `step` is a power of two.
    fn reach(&self, step: u32) -> i32 {
        let mut next = 0i32;
        // Each round goes to the end of a range that has all multiples, or one further.
        while let Some(range) = self.0.iter().find(|range| range.contains(next)) {
            let last = match step.is_multiple_of(range.step) {
                true => range.last - (range.last - next) % step as i32,
                false => next,
            };
            match last.checked_add(step as i32) {
                Some(after) => next = after,
                None => return i32::MAX,
            }
        }
        // The next multiple is missing, but those between are none.
        (next - 1).max(0)
    }
}

/// Collects [`Numbers`].
#[derive(Default)]
struct Found {
    listed: BTreeSet<i32>,
    /// Of operands with too many values for a list.
    ranges: Vec<Range>,
}

impl Found {
    fn numbers(self) -> Numbers {
        let mut result = self.ranges;
        let covered = |ranges: &[Range], value| ranges.iter().any(|r| r.contains(value));
        let listed = self.listed.into_iter();
        let listed: Vec<_> = listed.filter(|value| !covered(&result, *value)).collect();
        let mut rest = &listed[..];
        while let [first, others @ ..] = rest {
            let step = others.first().map_or(1, |second| second.abs_diff(*first));
            let same = rest.windows(2).take_while(|w| w[1].abs_diff(w[0]) == step);
            let count = same.count();
            result.push(Range {
                first: *first,
                last: rest[count],
                step,
            });
            rest = &rest[count + 1..];
        }
        result.sort_by_key(|range| (range.first, range.last));
        result.dedup();
        Numbers(result)
    }
}

/// What the instructions with one kind of access have.
#[derive(Default)]
struct Access {
    offsets: Found,
    /// Of each instruction with offsets.
    absolute: Vec<bool>,
    shifts: u32,
    subtracted_shifts: u32,
}

impl Access {
    fn addresses(self) -> Addresses {
        Addresses {
            offsets: self.offsets.numbers(),
            absolute: !self.absolute.is_empty() && self.absolute.iter().all(|is| *is),
            shifts: self.shifts,
            subtracted_shifts: self.subtracted_shifts,
        }
    }
}

struct Search<'a> {
    context: &'a Context<'a>,
    allocatable: HashSet<ArchitecturalRegister>,
    zero: Option<ArchitecturalRegister>,
}

/// An instruction that an address or a calculation with any registers can use.
struct Usable<'m> {
    facts: &'m InstructionModel,
    /// Register operands that it reads, and those that it writes.
    read: Vec<usize>,
    written: Vec<usize>,
}

impl Usable<'_> {
    /// Whether the instruction reads no flag with these raw operand values. What is in a
    /// flag is not known where LLVM chooses an address.
    fn reads_no_flag(&self, syntax: &ResolvedForm, chosen: &[Option<u64>]) -> bool {
        let value = |index: usize| {
            let raw = chosen[index]?;
            let mut known = self.facts.reads_no_flag.iter();
            let is_chosen = |value: &i64| syntax.operands[index].encode(*value) == Ok(raw);
            known.find_map(|(i, value)| (*i == index && is_chosen(value)).then_some(*value))
        };
        let implicit = self.facts.implicit_with(value);
        !implicit.iter().any(|(_, access)| access.read)
    }
}

impl Processor {
    pub fn derive(model: &TargetModel) -> Result<Self, String> {
        let context = Context::new(model.machine, model.abi, model.question_limit);
        let registers = model.machine.isa.registers.iter().copied();
        let allocatable: HashSet<_> = registers.filter(|r| model.is_allocatable(*r)).collect();
        let count = allocatable.len();
        let widths: BTreeSet<_> = allocatable.iter().map(|register| register.width).collect();
        let [register_bits] = Vec::from_iter(widths)[..] else {
            return Err("the allocatable registers do not all have the same width".into());
        };
        let search = Search {
            context: &context,
            allocatable,
            zero: model.abi.registers.zero(),
        };
        let conditional = || {
            let all = model.instructions.iter().enumerate();
            all.filter(|(_, facts)| facts.transfer.as_ref().is_some_and(|t| t.conditional))
        };
        let flags = conditional().flat_map(|(_, facts)| &facts.implicit);
        let flags = flags.filter(|(register, access)| register.width == 1 && access.read);
        let flags: HashSet<_> = flags.map(|(register, _)| *register).collect();
        let mut tests_registers = false;
        for (index, facts) in conditional() {
            tests_registers =
                tests_registers || search.tests_for_zero(&model.syntax.forms[index], facts)?;
        }

        let mut accesses = [(); 2].map(|()| [(); 3].map(|()| Access::default()));
        let mut added = Found::default();
        let mut compared = Found::default();
        for (syntax, facts) in model.syntax.forms.iter().zip(&model.instructions) {
            let Some(usable) = search.usable(syntax, facts) else {
                continue;
            };
            match &facts.memory[..] {
                [] => {
                    for form in search.without_flags(syntax, facts)? {
                        search.added(&form, &usable, &mut added)?;
                        search.compared(&form, &usable, &flags, tests_registers, &mut compared)?;
                    }
                }
                [memory] => {
                    let Some(size) = [1, 2, 4].iter().position(|n| *n == memory.bytes) else {
                        continue;
                    };
                    let access = &mut accesses[usize::from(memory.write)][size];
                    search.address(syntax, &usable, access)?;
                }
                _ => {}
            }
        }
        let [loads, stores] = accesses.map(|sizes| sizes.map(Access::addresses));
        Ok(Self {
            loads,
            stores,
            added: added.numbers(),
            compared: compared.numbers(),
            registers: count,
            register_bits,
        })
    }
}

impl Search<'_> {
    /// `None` for an instruction that goes somewhere else, is not described completely,
    /// uses a certain register, or always reads a flag.
    fn usable<'m>(&self, syntax: &ResolvedForm, facts: &'m InstructionModel) -> Option<Usable<'m>> {
        let is_large = |register: &ArchitecturalRegister| register.width != 1;
        let is_unusable = facts.transfer.is_some()
            || facts.reads_pc
            || undescribed_effect(syntax.form).is_some()
            || facts.implicit.iter().any(|(register, _)| is_large(register))
            // Some read a flag only for some of their operators, such as Lanai's loads from
            // the sum of two registers. `reads_no_flag` has the others.
            || facts.can_read_flag() && facts.reads_no_flag.is_empty();
        if is_unusable {
            return None;
        }
        let (mut read, mut written) = (vec![], vec![]);
        for (index, operand) in facts.operands.iter().enumerate() {
            if operand.registers.is_empty() {
                continue;
            }
            let names: HashSet<_> = operand.registers.iter().map(|(_, r)| *r).collect();
            // Some short instructions can only name a part of the registers.
            let is_register = syntax.operands[index].operand.kind == OperandKind::Register;
            let usual = self.allocatable.intersection(&names).count();
            if !is_register || 2 * usual < self.allocatable.len() {
                return None;
            }
            if operand.access.read {
                read.push(index);
            }
            match operand.access.write {
                Write::Never => {}
                Write::Sometimes => return None,
                Write::Always => written.push(index),
            }
        }
        Some(Usable {
            facts,
            read,
            written,
        })
    }

    fn read(&self, form: &Form, operand: usize) -> Expr {
        self.context
            .read(form.selector(Named::Operand(operand)), 32)
    }

    /// That these operands name registers which the allocator may use. Others can have
    /// their own meaning, such as the program counter.
    fn usual(&self, form: &Form, operands: &[usize]) -> Vec<Expr> {
        let names = |operand: &usize| {
            let selector = form.selector(Named::Operand(*operand));
            let registers = form.registers[*operand]
                .iter()
                .map(|(_, register)| *register);
            let usual = registers.filter(|register| self.allocatable.contains(register));
            any(usual.map(|register| same_number(&selector, &number(register))))
        };
        operands.iter().map(names).collect()
    }

    /// Whether a conditional branch can test if any register is 0.
    fn tests_for_zero(
        &self,
        syntax: &ResolvedForm,
        facts: &InstructionModel,
    ) -> Result<bool, String> {
        let read = facts.operands.iter().enumerate();
        let read: Vec<_> = read
            .filter(|(_, operand)| operand.access.read && !operand.registers.is_empty())
            .collect();
        let can_be_0 = |index: usize| {
            let (_, operand) = read[index];
            operand.registers.iter().any(|(_, r)| Some(*r) == self.zero)
        };
        if read.is_empty() || read.len() > 2 || read.len() == 2 && !(can_be_0(0) || can_be_0(1)) {
            return Ok(false);
        }
        let facts = Facts::new(Form::new(self.context, syntax)?)?;
        let first = self.read(&facts.form, read[0].0);
        let second = match read.get(1) {
            Some((index, _)) => self.read(&facts.form, *index),
            None => constant(0, 32),
        };
        let read: Vec<_> = read.iter().map(|(index, _)| *index).collect();
        let usual = self.usual(&facts.form, &read);
        is_or_is_not(&facts.form, &usual, &facts.taken, &equal(first, second))
    }

    /// The instruction, once for each way in which it reads no flag.
    fn without_flags<'f>(
        &'f self,
        syntax: &'f ResolvedForm<'f>,
        facts: &InstructionModel,
    ) -> Result<Vec<Form<'f>>, String> {
        let form = Form::new(self.context, syntax)?;
        if !facts.can_read_flag() {
            return Ok(vec![form]);
        }
        let mut forms = vec![];
        for (operand, value) in &facts.reads_no_flag {
            let mut chosen = vec![None; syntax.operands.len()];
            chosen[*operand] = Some(syntax.operands[*operand].encode(*value)?);
            forms.extend(form.with_operands(&chosen)?);
        }
        Ok(forms)
    }

    /// Adds the ways to calculate the address of a load or store.
    fn address(
        &self,
        syntax: &ResolvedForm,
        usable: &Usable,
        found: &mut Access,
    ) -> Result<(), String> {
        let [memory] = &usable.facts.memory[..] else {
            return Err("an instruction has several accesses, or none".into());
        };
        // A store also reads the register that it stores. An instruction that calculates
        // with what it loads, or that changes the address, does not count.
        let (stored, written) = match memory.write {
            true => (1, 0),
            false => (0, 1),
        };
        if !memory.definite || usable.written.len() != written {
            return Ok(());
        }
        if let Some(address) = &memory.address {
            let Base::Operand(base) = address.base else {
                return Ok(());
            };
            if usable.read.len() != 1 + stored {
                return Ok(());
            }
            let mut offsets = Found::default();
            match address.offset {
                Some(offset) => {
                    let form = Form::new(self.context, syntax)?;
                    self.values(&form, offset, false, &mut offsets)?;
                }
                None => _ = offsets.listed.insert(0),
            }
            if address.constant != 0 {
                if !offsets.ranges.is_empty() {
                    return Ok(());
                }
                let moved = offsets.listed.iter();
                let moved = moved.map(|n| n.wrapping_add(address.constant as i32));
                offsets.listed = moved.collect();
            }
            found.offsets.listed.append(&mut offsets.listed);
            found.offsets.ranges.append(&mut offsets.ranges);
            let bases = &usable.facts.operands[base].registers;
            let is_zero = |(_, register): &(_, _)| Some(*register) == self.zero;
            found.absolute.push(bases.iter().any(is_zero));
            return Ok(());
        }
        if usable.read.len() != 2 + stored {
            return Ok(());
        }
        let form = Form::new(self.context, syntax)?;
        let Some(address) = address_of(&form) else {
            return Ok(());
        };
        let mut registers = vec![];
        reads_in(self.context, &address, &mut vec![], &mut |read, _| {
            if let Read::Register { selector, .. } = read
                && let Ok(Named::Operand(index)) = form.name(&selector)
                && !registers.contains(&index)
            {
                registers.push(index);
            }
        });
        let [a, b] = registers[..] else {
            return Ok(());
        };
        let numeric = self.context.operands_in(&address).into_iter();
        let numeric: Vec<_> = numeric.filter(|i| form.registers[*i].is_empty()).collect();
        for chosen in choices(syntax, &numeric) {
            // With an operator that adds a flag, the address is none of those below for every
            // value of the flag, so it does not count.
            let Some(form) = form.with_operands(&chosen)? else {
                continue;
            };
            let Some(address) = address_of(&form) else {
                continue;
            };
            let usual = self.usual(&form, &usable.read);
            for (base, index) in [(a, b), (b, a)] {
                let (base, index) = (self.read(&form, base), self.read(&form, index));
                for (shifts, is_negative) in [
                    (&mut found.shifts, false),
                    (&mut found.subtracted_shifts, true),
                ] {
                    let mut possible = !*shifts;
                    for sample in &form.samples {
                        if self.context.all_hold(&usual, sample)? {
                            let value = |expr| self.context.evaluate(expr, sample);
                            let [address, base] = [value(&address)?, value(&base)?];
                            let [address, base] = [address, base].map(|word| word.value as u32);
                            let distance = match is_negative {
                                false => address.wrapping_sub(base),
                                true => base.wrapping_sub(address),
                            };
                            let index = value(&index)?.value as u32;
                            let fits = |shift: &u32| index << shift == distance;
                            let fitting = (0..32).filter(fits);
                            possible &= fitting.fold(0, |bits, shift| bits | 1 << shift);
                        }
                    }
                    for shift in (0..32).filter(|shift| possible >> shift & 1 == 1) {
                        let index = mul(index.clone(), constant(1 << shift, 32));
                        let sum = match is_negative {
                            false => add(base.clone(), index),
                            true => sub(base.clone(), index),
                        };
                        if form.implies(&usual, &equal(address.clone(), sum))? {
                            *shifts |= 1 << shift;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// The numeric operands, and whether they are subtracted, in the order in which to try
    /// them.
    fn signed_operands(form: &Form) -> Vec<(usize, bool)> {
        let operands = 0..form.syntax.operands.len();
        let numeric = operands.filter(|i| form.value(*i).is_some());
        numeric.flat_map(|i| [(i, false), (i, true)]).collect()
    }

    /// Adds the numbers that the instruction adds to a register.
    fn added(&self, form: &Form, usable: &Usable, found: &mut Found) -> Result<(), String> {
        let ([source], [_]) = (&usable.read[..], &usable.written[..]) else {
            return Ok(());
        };
        let Some((guard, value)) = result(form) else {
            return Ok(());
        };
        let mut premises = self.usual(form, &[&usable.read[..], &usable.written].concat());
        premises.push(guard);
        let source = self.read(form, *source);
        for (operand, is_negative) in Self::signed_operands(form) {
            let number = form.value(operand).expect("it is a number");
            let sum = match is_negative {
                false => add(source.clone(), number),
                true => sub(source.clone(), number),
            };
            if form.implies(&premises, &equal(value.clone(), sum))? {
                self.values(form, operand, is_negative, found)?;
            }
        }
        Ok(())
    }

    /// Adds the numbers that the instruction compares a register with.
    fn compared(
        &self,
        form: &Form,
        usable: &Usable,
        flags: &HashSet<ArchitecturalRegister>,
        tests_registers: bool,
        found: &mut Found,
    ) -> Result<(), String> {
        let [source] = &usable.read[..] else {
            return Ok(());
        };
        let mut results = vec![];
        for flag in flags {
            let writes = form.register_writes();
            let mut writes = writes.filter(|(_, register, _)| **register == number(*flag));
            // A flag that can be unknown never says how two numbers compare.
            if let (Some((guard, _, value)), None) = (writes.next(), writes.next())
                && let Some(value) = value.known()
            {
                results.push((guard.clone(), value.clone()));
            }
        }
        if tests_registers
            && usable.written.len() == 1
            && let Some((guard, value)) = result(form)
        {
            results.push((guard, equal(value, constant(0, 32))));
        }
        let usual = self.usual(form, &[&usable.read[..], &usable.written].concat());
        let source = self.read(form, *source);
        for (operand, is_negative) in Self::signed_operands(form) {
            let number = form.value(operand).expect("it is a number");
            let number = match is_negative {
                false => number,
                true => sub(constant(0, 32), number),
            };
            let is_equal = equal(source.clone(), number);
            for (guard, value) in &results {
                // A guard that can be false would leave an old result.
                if form.implies(&usual, guard)? && is_or_is_not(form, &usual, value, &is_equal)? {
                    self.values(form, operand, is_negative, found)?;
                    break;
                }
            }
        }
        Ok(())
    }

    /// Adds all values of a numeric operand, or their negatives.
    fn values(
        &self,
        form: &Form,
        operand: usize,
        is_negative: bool,
        found: &mut Found,
    ) -> Result<(), String> {
        let resolved = form.operand(operand);
        let bits = resolved.bits.len();
        let sign = |value: i32| match is_negative {
            false => value,
            true => value.wrapping_neg(),
        };
        let is_allowed = is_allowed(form.syntax, operand);
        if bits <= LISTED_BITS {
            let value = form.value(operand).ok_or("an operand has no value")?;
            let mut sample: Sample = form.samples[0].clone();
            for raw in (0..1 << bits).filter(|raw| is_allowed(*raw)) {
                sample.operands[operand].value = raw.into();
                let value = self.context.evaluate(&value, &sample)?.value as u32;
                found.listed.insert(sign(value as i32));
            }
            return Ok(());
        }
        let zeros = u32::from(resolved.operand.low_zeros);
        let width = bits as u32 + zeros;
        let OperandKind::Immediate { signed } = resolved.operand.kind else {
            return Ok(());
        };
        if width > 32 || !is_bool(&form.allowed[operand], true) {
            return Ok(());
        }
        let step = 1 << zeros;
        let (first, last) = match signed || width == 32 {
            true => (
                -1i64 << (width - 1),
                (1i64 << (width - 1)) - i64::from(step),
            ),
            false => (0, (1i64 << width) - i64::from(step)),
        };
        // The negatives of all numbers are the same numbers.
        let (first, last) = match is_negative && width < 32 {
            true => (-last, -first),
            false => (first, last),
        };
        let (first, last) = (first as i32, last as i32);
        found.ranges.push(Range { first, last, step });
        Ok(())
    }
}

/// Whether two conditions always agree, or never do.
fn is_or_is_not(form: &Form, premises: &[Expr], a: &Expr, b: &Expr) -> Result<bool, String> {
    Ok(form.implies(premises, &equal(a.clone(), b.clone()))?
        || form.implies(premises, &equal(a.clone(), not_expr(b.clone())))?)
}

/// The only 32-bit value that an instruction writes to a register, after its guard. None if it
/// can be unknown.
fn result(form: &Form) -> Option<(Expr, Expr)> {
    let writes = form.register_writes();
    let mut writes = writes.filter(|(_, _, value)| value.width() == Some(32));
    let (guard, _, value) = writes.next()?;
    let value = value.known()?;
    writes
        .next()
        .is_none()
        .then(|| (guard.clone(), value.clone()))
}

/// The address of the only access.
fn address_of(form: &Form) -> Option<Expr> {
    let stored = form.effects.iter().find_map(|effect| match effect {
        Effect::WriteMemory { address, .. } => Some(address.clone()),
        Effect::WriteRegister { .. } => None,
    });
    stored.or_else(|| {
        let reads = reads(form.context, &form.effects, &[]);
        reads.into_iter().find_map(|reached| match reached.read {
            Read::Memory { address, .. } => Some(address),
            Read::Register { .. } => None,
        })
    })
}

/// All allowed values of these operands together, or none if there are too many.
fn choices(syntax: &ResolvedForm, operands: &[usize]) -> Vec<Vec<Option<u64>>> {
    let mut all = vec![vec![None; syntax.operands.len()]];
    for &operand in operands {
        let bits = syntax.operands[operand].bits.len();
        if bits > LISTED_BITS {
            return vec![];
        }
        let is_allowed = is_allowed(syntax, operand);
        let values: Vec<_> = (0..1u64 << bits).filter(|raw| is_allowed(*raw)).collect();
        if all.len() * values.len() > CHOICES {
            return vec![];
        }
        let longer = all.iter().flat_map(|chosen| {
            values.iter().map(|value| {
                let mut chosen = chosen.clone();
                chosen[operand] = Some(*value);
                chosen
            })
        });
        all = longer.collect();
    }
    all
}
