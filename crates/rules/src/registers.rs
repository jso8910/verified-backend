//! The registers that a rule's values can be in, and a random choice as LLVM's
//! register allocator may make it.
//!
//! This is the only place that says which choices are possible. A choice that is
//! not cannot happen in the compiler, so nothing has to hold for it.
use std::collections::BTreeMap;

use isa_spec::isa_specification::ArchitecturalRegister;
use model::{TargetModel, Write};
use rand::{RngExt, rngs::StdRng, seq::IndexedRandom};

use crate::{Node, Operand, Place, RESULT, Rule};

/// The register of each value that a rule names.
pub type Assignment = BTreeMap<String, ArchitecturalRegister>;

/// A value, from the step that defines it to the last one that reads it. The
/// pattern's operands exist before step 0, so they are defined at -1.
struct Value {
    name: String,
    /// Registers that every instruction using it can name.
    candidates: Vec<ArchitecturalRegister>,
    defined: isize,
    last_use: isize,
    /// The value that was in the same register, if the instruction both reads
    /// and writes it. Another operand of that instruction needs another one.
    replaces: Option<String>,
}

pub struct Registers {
    /// In the order of their definitions.
    values: Vec<Value>,
    distinct: Vec<[String; 2]>,
}

impl Registers {
    /// Fails if no register can hold some value.
    pub fn new(model: &TargetModel, rule: &Rule) -> Result<Self, String> {
        let abi = &model.abi.registers;
        let mut taken = vec![];
        rule.pattern.visit(&mut |node| {
            if let Node::Fixed(register) = node {
                taken.push(*register);
            }
        });
        for step in rule.steps() {
            let implicit = &model.instructions[step.form].implicit;
            taken.extend(implicit.iter().map(|(register, _)| *register));
        }
        let all: Vec<_> = abi
            .roles
            .iter()
            .map(|role| role.register)
            .filter(|register| model.is_allocatable(*register) && !taken.contains(register))
            .collect();

        let mut registers = Self {
            values: vec![],
            distinct: vec![],
        };
        rule.pattern.visit(&mut |node| {
            if let Node::Register(name) = node {
                registers.define(name, &all, -1, None);
            }
        });
        for (index, step) in (0..).zip(rule.steps()) {
            let facts = &model.instructions[step.form].operands;
            let operands = || step.operands.iter().zip(facts);
            for (operand, facts) in operands() {
                if let Operand::Register {
                    input: Some(Place::Virtual(name)),
                    ..
                } = operand
                {
                    registers.restrict(name, &facts.registers).last_use = index;
                }
            }
            for (operand, facts) in operands() {
                if let Operand::Register {
                    input,
                    output: Some(Place::Virtual(name)),
                } = operand
                {
                    debug_assert!(facts.access.write != Write::Never);
                    let replaces = match input {
                        Some(Place::Virtual(old)) => Some(old.clone()),
                        // A copy of a fixed register comes first.
                        Some(Place::Fixed(_)) => Some(String::new()),
                        None => None,
                    };
                    registers.define(name, &all, index, replaces);
                    registers.restrict(name, &facts.registers);
                }
            }
            for pair in &model.syntax.forms[step.form].distinct {
                registers.keep_apart(pair.map(|operand| step.operands[operand].register()));
            }
        }
        for value in &mut registers.values {
            if value.name == RESULT {
                value.last_use = isize::MAX;
            }
            if value.candidates.is_empty() {
                return Err(format!("no register can hold `${}`", value.name));
            }
        }
        Ok(registers)
    }

    fn define(
        &mut self,
        name: &str,
        all: &[ArchitecturalRegister],
        step: isize,
        replaces: Option<String>,
    ) {
        if self.values.iter().all(|value| value.name != name) {
            self.values.push(Value {
                name: name.into(),
                candidates: all.into(),
                defined: step,
                last_use: step,
                replaces,
            });
        }
    }

    /// Two operands of an instruction must be different registers. `check` has
    /// refused two fixed ones that are equal.
    fn keep_apart(&mut self, places: [Option<&Place>; 2]) {
        match places {
            [Some(Place::Virtual(a)), Some(Place::Virtual(b))] => {
                self.distinct.push([a.clone(), b.clone()]);
            }
            [Some(Place::Virtual(name)), Some(Place::Fixed(register))]
            | [Some(Place::Fixed(register)), Some(Place::Virtual(name))] => {
                self.value(name).candidates.retain(|r| r != register);
            }
            _ => {}
        }
    }

    /// Leaves only registers that an operand can name.
    fn restrict(&mut self, name: &str, named: &[(i64, ArchitecturalRegister)]) -> &mut Value {
        let value = self.value(name);
        let is_named = |register: &_| named.iter().any(|(_, r)| r == register);
        value.candidates.retain(is_named);
        value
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

    fn must_differ(&self, a: &Value, b: &Value) -> bool {
        let is_pair =
            |[x, y]: &[String; 2]| (x, y) == (&a.name, &b.name) || (x, y) == (&b.name, &a.name);
        self.distinct.iter().any(is_pair)
    }

    /// The registers that can hold each value, by its name. A register that
    /// [`Self::distinct`] rules out for only some choices is included.
    pub fn classes(&self) -> impl Iterator<Item = (&str, &[ArchitecturalRegister])> {
        let values = self.values.iter();
        values.map(|value| (&*value.name, &*value.candidates))
    }

    /// A random choice. Values share a register where that is possible more
    /// often than chance would have it.
    pub fn assign(&self, rng: &mut StdRng) -> Result<Assignment, String> {
        'attempt: for _ in 0..100 {
            // An operand may have other uses after the rule.
            let ends: Vec<_> = self
                .values
                .iter()
                .map(
                    |value| match value.defined < 0 && rng.random_range(0..3) == 0 {
                        true => isize::MAX,
                        false => value.last_use,
                    },
                )
                .collect();
            let mut assignment = Assignment::new();
            for (index, value) in self.values.iter().enumerate() {
                let earlier = || self.values[..index].iter().zip(&ends);
                // Two operands can be the same value.
                let same_input = value.defined < 0 && rng.random_range(0..8) == 0;
                let conflicts = earlier().filter(|(other, end)| {
                    let same_step = other.defined == value.defined;
                    let read_with_it = **end == value.defined
                        && value
                            .replaces
                            .as_ref()
                            .is_some_and(|old| *old != other.name);
                    let needed_together = match same_step {
                        true => !same_input,
                        false => **end > value.defined || read_with_it,
                    };
                    needed_together || self.must_differ(other, value)
                });
                let conflicts: Vec<_> = conflicts.map(|(v, _)| assignment[&v.name]).collect();
                let free = value.candidates.iter().filter(|r| !conflicts.contains(r));
                let free: Vec<_> = free.copied().collect();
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
                assignment.insert(value.name.clone(), *register);
            }
            return Ok(assignment);
        }
        Err("there are too few registers for its values".into())
    }
}
