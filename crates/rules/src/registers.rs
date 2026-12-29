//! The registers that a rule's values can be in, and a random choice as LLVM's
//! register allocator may make it.
//!
//! This is the only place that says which choices matter. A choice that is left
//! out either cannot happen, or is harmless for this reason:
//!
//! LLVM can calculate a value of a rule elsewhere, for example once before a
//! loop, or use an equal value that exists already. Then it can be in a register
//! that this file counts as in use. This happens only to rules without a
//! pseudo-instruction. Of these, LLVM knows every register that each instruction
//! reads and writes, and keeps the right value in each. So each instruction
//! reads the same values as with a choice from here. What can be new is only
//! which registers of one instruction are the same one. That matters only if the
//! instruction does something else for equal registers than for equal values.
//!
//! The operands and the result of the pattern can also be in some registers that
//! LLVM does not allocate. See `can_be_given`.
use std::collections::BTreeMap;

use isa_abi::registers::ReturnAddress;
use isa_spec::isa_specification::ArchitecturalRegister;
use model::{TargetModel, Write};
use rand::{RngExt, rngs::StdRng, seq::IndexedRandom};

use crate::{Node, Operand, Place, RESULT, Rule};

/// The register of each value that a rule names.
pub type Assignment = BTreeMap<String, ArchitecturalRegister>;

struct Value {
    name: String,
    /// Registers that every instruction using it can name.
    candidates: Vec<ArchitecturalRegister>,
    /// Whether it is an operand of the pattern.
    is_input: bool,
}

/// Two places that must not be one register, because writing the first destroys
/// what is in the second one while it is still needed. At least one is virtual.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Overlap {
    pub written: Place,
    pub other: Place,
    /// If the only reason is that the old value of `written` is copied there
    /// before the instruction, this is the place of the old value. Nothing is
    /// destroyed if that is the same register as `other`.
    pub copied: Option<Place>,
    /// Whether the same instruction only replaces `other` too. LLVM can copy that
    /// first, so its register allocator may choose one register for both. The
    /// code that inserts copies after register allocation cannot do this.
    pub is_replaced: bool,
}

/// Whether the generated compiler can apply rules to a value in this register.
/// Besides the registers that LLVM allocates, these are the stack pointer, which
/// it moves, copies and uses as the base of addresses, the frame pointer, and the
/// return address, which it saves. LLVM can also read the stack pointer in place
/// of a copy of it. No other register is given to a rule.
fn can_be_given(model: &TargetModel, register: ArchitecturalRegister) -> bool {
    let abi = &model.abi.registers;
    model.is_allocatable(register)
        || [abi.stack_pointer, abi.frame_pointer].contains(&register)
        || abi.return_address == ReturnAddress::Register(register)
}

pub struct Registers {
    /// In the order of their definitions.
    values: Vec<Value>,
    overlaps: Vec<Overlap>,
    distinct: Vec<[String; 2]>,
}

impl Registers {
    /// Fails if no register can hold some value.
    pub fn new(model: &TargetModel, rule: &Rule) -> Result<Self, String> {
        let implicit = rule.steps().iter().flat_map(|step| {
            let implicit = &model.instructions[step.form].implicit;
            implicit.iter().map(|(register, _)| *register)
        });
        let implicit: Vec<_> = implicit.collect();
        let given = model.abi.registers.roles.iter().map(|role| role.register);
        let given = given.filter(|r| can_be_given(model, *r) && !implicit.contains(r));
        let given: Vec<_> = given.collect();
        let allocated = given.iter().copied().filter(|r| model.is_allocatable(*r));
        let allocated: Vec<_> = allocated.collect();
        // A value that the result replaces can be in the result's register.
        let mut results = vec![RESULT];
        for operand in rule.steps().iter().rev().flat_map(|step| &step.operands) {
            if let Operand::Register {
                input: Some(Place::Virtual(old)),
                output: Some(Place::Virtual(new)),
            } = operand
                && results.contains(&&**new)
            {
                results.push(old);
            }
        }

        let mut registers = Self {
            values: vec![],
            overlaps: overlaps(model, rule),
            distinct: vec![],
        };
        rule.pattern.visit(&mut |node| {
            if let Node::Register(name) = node {
                registers.define(name, &given, true);
            }
        });
        for step in rule.steps() {
            let facts = &model.instructions[step.form].operands;
            let operands = || step.operands.iter().zip(facts);
            for (operand, facts) in operands() {
                if let Operand::Register {
                    input: Some(Place::Virtual(name)),
                    ..
                } = operand
                {
                    registers.restrict(name, &facts.registers);
                }
            }
            for (operand, facts) in operands() {
                if let Operand::Register {
                    output: Some(Place::Virtual(name)),
                    ..
                } = operand
                {
                    debug_assert!(facts.access.write != Write::Never);
                    let candidates = match results.contains(&&**name) {
                        true => &given,
                        false => &allocated,
                    };
                    registers.define(name, candidates, false);
                    registers.restrict(name, &facts.registers);
                }
            }
            for pair in &model.syntax.forms[step.form].distinct {
                registers.keep_apart(pair.map(|operand| step.operands[operand].register()));
            }
        }
        for overlap in registers.overlaps.clone() {
            if overlap.copied.is_none() {
                registers.exclude(&overlap.written, &overlap.other);
            }
        }
        for value in &registers.values {
            if value.candidates.is_empty() {
                return Err(format!("no register can hold `${}`", value.name));
            }
        }
        Ok(registers)
    }

    fn define(&mut self, name: &str, candidates: &[ArchitecturalRegister], is_input: bool) {
        if self.values.iter().all(|value| value.name != name) {
            self.values.push(Value {
                name: name.into(),
                candidates: candidates.into(),
                is_input,
            });
        }
    }

    /// If one place is a fixed register, the value in the other one cannot be in
    /// it.
    fn exclude(&mut self, a: &Place, b: &Place) {
        if let (Place::Virtual(name), Place::Fixed(register))
        | (Place::Fixed(register), Place::Virtual(name)) = (a, b)
        {
            self.value(name).candidates.retain(|r| r != register);
        }
    }

    /// Two operands of an instruction must be different registers. `check` has
    /// refused two fixed ones that are equal.
    fn keep_apart(&mut self, places: [Option<&Place>; 2]) {
        let [Some(a), Some(b)] = places else {
            return;
        };
        self.exclude(a, b);
        if let [Place::Virtual(a), Place::Virtual(b)] = [a, b] {
            self.distinct.push([a.clone(), b.clone()]);
        }
    }

    /// Leaves only registers that an operand can name.
    fn restrict(&mut self, name: &str, named: &[(i64, ArchitecturalRegister)]) {
        let value = self.value(name);
        let is_named = |register: &_| named.iter().any(|(_, r)| r == register);
        value.candidates.retain(is_named);
    }

    fn value(&mut self, name: &str) -> &mut Value {
        let mut values = self.values.iter_mut();
        let value = values.find(|value| value.name == name);
        value.expect("rules are checked before")
    }

    /// Pairs of values that are never in the same register, because operands of
    /// an instruction must differ. Values that are needed at the same time are
    /// not listed.
    pub fn distinct(&self) -> &[[String; 2]] {
        &self.distinct
    }

    /// Every pair that must not be one register to keep the values. The generator
    /// derives `@earlyclobber` from these, and `Rules.cpp` checks them where
    /// registers are chosen already.
    pub fn overlaps(&self) -> &[Overlap] {
        &self.overlaps
    }

    /// Whether the registers chosen so far break none of the conditions between
    /// two places.
    fn are_possible(&self, assignment: &Assignment) -> bool {
        let register = |place: &Place| match place {
            Place::Virtual(name) => assignment.get(name).copied(),
            Place::Fixed(register) => Some(*register),
        };
        let is_kept = |overlap: &Overlap| {
            let written = register(&overlap.written);
            // If the old value has no register yet, this is checked again when
            // it gets one.
            let needs_no_copy = |old| [None, written].contains(&register(old));
            overlap.is_replaced
                || written.is_none()
                || written != register(&overlap.other)
                || overlap.copied.as_ref().is_some_and(needs_no_copy)
        };
        let differ = |[a, b]: &[String; 2]| {
            let a = assignment.get(a);
            a.is_none() || a != assignment.get(b)
        };
        self.overlaps.iter().all(is_kept) && self.distinct.iter().all(differ)
    }

    /// The registers that can hold each value, by its name. A register that
    /// [`Self::distinct`] rules out for only some choices is included, and so are
    /// registers that LLVM does not allocate.
    pub fn classes(&self) -> impl Iterator<Item = (&str, &[ArchitecturalRegister])> {
        let values = self.values.iter();
        values.map(|value| (&*value.name, &*value.candidates))
    }

    /// A random choice. Values share a register where that is possible more
    /// often than chance would have it.
    pub fn assign(&self, rng: &mut StdRng) -> Result<Assignment, String> {
        'attempt: for _ in 0..100 {
            let mut assignment = Assignment::new();
            // Of the pattern's operands, and of those with other uses after the
            // rule.
            let mut inputs = vec![];
            let mut kept = vec![];
            for value in &self.values {
                // Two operands can be the same value.
                let same_input = value.is_input && rng.random_range(0..8) == 0;
                let conflicts = match value.is_input {
                    true if same_input => &vec![],
                    true => &inputs,
                    false => &kept,
                };
                let mut free = value.candidates.clone();
                let mut trial = assignment.clone();
                free.retain(|register| {
                    trial.insert(value.name.clone(), *register);
                    !conflicts.contains(register) && self.are_possible(&trial)
                });
                let used = free
                    .iter()
                    .filter(|r| assignment.values().any(|used| used == *r));
                let used: Vec<_> = used.copied().collect();
                let choice = match rng.random_range(0..2) {
                    0 if !used.is_empty() => used.choose(rng),
                    _ => free.choose(rng),
                };
                let Some(register) = choice else {
                    continue 'attempt;
                };
                if value.is_input {
                    inputs.push(*register);
                    if rng.random_range(0..3) == 0 {
                        kept.push(*register);
                    }
                }
                assignment.insert(value.name.clone(), *register);
            }
            return Ok(assignment);
        }
        Err("there are too few registers for its values".into())
    }
}

/// See [`Registers::overlaps`].
fn overlaps(model: &TargetModel, rule: &Rule) -> Vec<Overlap> {
    // From where a place has its value to the last step that reads it.
    let mut lives: Vec<(Place, isize, isize)> = vec![];
    let live = |lives: &mut Vec<(Place, isize, isize)>, place: &Place, defined| {
        let is_constant = |r| model.abi.registers.constant(r).is_some();
        let is_known = lives.iter().any(|(known, ..)| known == place);
        if !is_known && !matches!(place, Place::Fixed(r) if is_constant(*r)) {
            lives.push((place.clone(), defined, defined));
        }
    };
    rule.pattern.visit(&mut |node| match node {
        Node::Register(name) => live(&mut lives, &Place::Virtual(name.clone()), -1),
        Node::Fixed(register) => live(&mut lives, &Place::Fixed(*register), -1),
        _ => {}
    });
    // The place, the step, and what it replaces.
    let mut writes = vec![];
    // The place and the step, if the instruction only reads it.
    let mut reads = vec![];
    for (index, step) in (0..).zip(rule.steps()) {
        for operand in &step.operands {
            let Operand::Register { input, output } = operand else {
                continue;
            };
            for (place, _, last) in &mut lives {
                if Some(&*place) == input.as_ref() {
                    *last = index;
                }
            }
            match (input, output) {
                (Some(input), None) => reads.push((input, index)),
                (input, Some(output)) => writes.push((output, index, input.as_ref())),
                (None, None) => {}
            }
        }
        for (place, defined, _) in writes.iter().filter(|(_, step, _)| *step == index) {
            live(&mut lives, place, *defined);
        }
    }
    for (place, _, last) in &mut lives {
        let is_result = match place {
            Place::Virtual(name) => name == RESULT,
            Place::Fixed(register) => Some(*register) == rule.into,
        };
        if is_result {
            *last = isize::MAX;
        }
    }

    let mut overlaps = vec![];
    for &(written, step, old) in &writes {
        if !lives.iter().any(|(place, ..)| place == written) {
            continue;
        }
        for (other, defined, last) in &lives {
            let is_fixed = |place: &Place| matches!(place, Place::Fixed(_));
            if other == written || is_fixed(other) && is_fixed(written) {
                continue;
            }
            let copied = match old {
                _ if *defined == step || *defined < step && *last > step => None,
                Some(old) if *last == step && old != other => Some(old.clone()),
                _ => continue,
            };
            let is_replaced = copied.is_some() && !reads.contains(&(other, step));
            overlaps.push(Overlap {
                written: written.clone(),
                other: other.clone(),
                copied,
                is_replaced,
            });
        }
    }
    overlaps
}
