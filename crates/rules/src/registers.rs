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
//! which registers of one instruction are the same one, also for two operands that
//! read the same value. That matters only if the instruction does something else
//! for equal registers than for equal values. The random tester does not try this,
//! but the prover does. It proves every rule a second time with new registers for
//! every operand.
//!
//! The operands and the result of the pattern can also be in some registers that
//! LLVM does not allocate. See `can_be_given` and [`Registers::constants`].
use std::collections::{BTreeMap, HashSet};

use isa_abi::registers::ReturnAddress;
use isa_spec::isa_specification::ArchitecturalRegister;
use model::{TargetModel, Write};
use rand::{RngExt, rngs::StdRng, seq::IndexedRandom};

use crate::{
    Node, Operand, Place, RESULT, Rule, Step, pseudo::Pseudo, stack_pointer::StackPointer,
};

/// The register of each value that a rule names.
pub type Assignment = BTreeMap<String, ArchitecturalRegister>;

struct Value {
    name: String,
    /// Registers that every instruction using it can name.
    candidates: Vec<ArchitecturalRegister>,
    /// See [`Registers::constants`].
    constants: Vec<ArchitecturalRegister>,
    /// Whether it is an operand of the pattern.
    is_input: bool,
}

impl Value {
    fn retain(&mut self, is_possible: impl Fn(&ArchitecturalRegister) -> bool) {
        self.candidates.retain(&is_possible);
        self.constants.retain(is_possible);
    }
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
/// return address, which it saves. The only others that a rule can get are those that
/// never change, and only to read them. They are not here, because the rule check, the
/// generator and the prover also ask this about registers that are written. See
/// [`Registers::constants`].
pub fn can_be_given(model: &TargetModel, register: ArchitecturalRegister) -> bool {
    let abi = &model.abi.registers;
    model.is_allocatable(register)
        || [abi.stack_pointer, abi.frame_pointer].contains(&register)
        || abi.return_address == ReturnAddress::Register(register)
}

/// Every register for which [`can_be_given`] says yes.
pub fn given(model: &TargetModel) -> impl Iterator<Item = ArchitecturalRegister> {
    let roles = model.abi.registers.roles.iter().map(|role| role.register);
    roles.filter(|register| can_be_given(model, *register))
}

/// A condition that every choice of registers meets: `written` and `other` are
/// different registers. If `copied` is there, `written` can also be the register
/// of `copied`, whatever `other` is.
pub struct Apart {
    pub written: Place,
    pub other: Place,
    pub copied: Option<Place>,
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
        let given: Vec<_> = given(model).collect();
        let allocated = given.iter().copied().filter(|r| model.is_allocatable(*r));
        let allocated: Vec<_> = allocated.collect();
        let results = replaced(rule, rule.result());
        // Without an answer, the prover and the random tester must try it too.
        let sp = model.abi.registers.stack_pointer;
        let may_be_sp = matches!(rule.moves_sp, None | Some(StackPointer::May));
        let given_to_result = given.iter().copied().filter(|r| may_be_sp || *r != sp);
        let given_to_result: Vec<_> = given_to_result.collect();

        let mut registers = Self {
            values: vec![],
            overlaps: overlaps(model, rule),
            distinct: vec![],
        };
        rule.pattern.visit(&mut |node| {
            if let Node::Register(name) = node {
                let constants = never_changing(model).map(|(register, _)| register);
                registers.define(name, &given, constants.collect(), true);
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
                    let candidates = match results.contains(&Place::Virtual(name.clone())) {
                        true => &given_to_result,
                        false => &allocated,
                    };
                    registers.define(name, candidates, vec![], false);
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
                return Err(no_register(&value.name));
            }
        }
        Ok(registers)
    }

    fn define(
        &mut self,
        name: &str,
        candidates: &[ArchitecturalRegister],
        constants: Vec<ArchitecturalRegister>,
        is_input: bool,
    ) {
        if self.values.iter().all(|value| value.name != name) {
            self.values.push(Value {
                name: name.into(),
                candidates: candidates.into(),
                constants,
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
            self.value(name).retain(|r| r != register);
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
        value.retain(is_named);
    }

    fn value(&mut self, name: &str) -> &mut Value {
        let mut values = self.values.iter_mut();
        let value = values.find(|value| value.name == name);
        value.expect("rules are checked before")
    }

    /// Whether the compiler can put the result `$dst` in this register.
    pub fn result_can_be(&self, register: ArchitecturalRegister) -> bool {
        let class = self.result_class();
        class.is_some_and(|class| class.contains(&register))
    }

    /// Only the choices with `$dst` in this register, if the rule has a `$dst`.
    pub fn with_result_in(mut self, register: ArchitecturalRegister) -> Self {
        // If an instruction replaces a value in this register while another place still
        // needs it, that is only possible for the same value. So the old value must be
        // here too. [`Self::assign`] would find that only by chance.
        let mut here = vec![Place::Fixed(register), Place::Virtual(RESULT.into())];
        while let Some(old) = self.conditions().find_map(|apart| {
            let is_shared = here.contains(&apart.written) && here.contains(&apart.other);
            apart.copied.filter(|old| is_shared && !here.contains(old))
        }) {
            here.push(old);
        }
        for value in &mut self.values {
            // If the old value cannot be here, no choice is left, and the conditions
            // say so.
            let is_possible = value.candidates.contains(&register);
            if is_possible && here.contains(&Place::Virtual(value.name.clone())) {
                value.candidates = vec![register];
                value.constants = vec![];
            }
        }
        self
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

    /// What a choice must meet besides [`Self::classes`] and [`Self::constants`]. These
    /// are the only conditions between places: [`Self::assign`] tries every other choice
    /// of the classes, and the prover assumes nothing else.
    pub fn conditions(&self) -> impl Iterator<Item = Apart> {
        let kept = self.overlaps.iter().filter(|overlap| !overlap.is_replaced);
        let kept = kept.map(|overlap| Apart {
            written: overlap.written.clone(),
            other: overlap.other.clone(),
            copied: overlap.copied.clone(),
        });
        kept.chain(self.distinct.iter().map(|[a, b]| Apart {
            written: Place::Virtual(a.clone()),
            other: Place::Virtual(b.clone()),
            copied: None,
        }))
    }

    /// Whether the registers chosen so far break none of the conditions between
    /// two places.
    fn are_possible(&self, assignment: &Assignment) -> bool {
        let register = |place: &Place| match place {
            Place::Virtual(name) => assignment.get(name).copied(),
            Place::Fixed(register) => Some(*register),
        };
        self.conditions().all(|apart| {
            let written = register(&apart.written);
            // If the old value has no register yet, this is checked again when
            // it gets one.
            let needs_no_copy = |old| [None, written].contains(&register(old));
            written.is_none()
                || written != register(&apart.other)
                || apart.copied.as_ref().is_some_and(needs_no_copy)
        })
    }

    /// The registers that can hold each value, by its name. A register that
    /// [`Self::distinct`] rules out for only some choices is included, and so are
    /// registers that LLVM does not allocate.
    pub fn classes(&self) -> impl Iterator<Item = (&str, &[ArchitecturalRegister])> {
        let values = self.values.iter();
        values.map(|value| (&*value.name, &*value.candidates))
    }

    /// [`Self::classes`] of the operands of the pattern.
    pub fn input_classes(&self) -> impl Iterator<Item = &[ArchitecturalRegister]> {
        let inputs = self.values.iter().filter(|value| value.is_input);
        inputs.map(|value| &*value.candidates)
    }

    /// The registers that the compiler can put the result `$dst` in, if the rule has one.
    pub fn result_class(&self) -> Option<&[ArchitecturalRegister]> {
        let mut classes = self.classes();
        classes.find_map(|(name, class)| (name == RESULT).then_some(class))
    }

    /// The registers that never change and that can hold each operand of the pattern, by
    /// its name. The compiler puts one there if the replacement of a rewrite names it
    /// (`replacement` and `allows` in `Rules.cpp`), so only if the operand has the same
    /// value. Every instruction with the operand must be able to name it. A value that an
    /// instruction writes is never there.
    ///
    /// They are not in [`Self::classes`], because LLVM gets those for its own choice, and
    /// never chooses one of these. See `docs/register-choices.md`.
    pub fn constants(&self) -> impl Iterator<Item = (&str, &[ArchitecturalRegister])> {
        let inputs = self.values.iter().filter(|value| value.is_input);
        inputs.map(|value| (&*value.name, &*value.constants))
    }

    /// [`Self::additional`] if the result is in this register. None if it cannot be there. It can be
    /// more than for any result: a value in between can usually share the register of the result,
    /// but never the stack pointer.
    pub fn additional_with_result_in(
        self,
        register: ArchitecturalRegister,
        model: &TargetModel,
        rule: &Rule,
    ) -> Result<Option<usize>, String> {
        if rule.into != Some(register) && !self.result_can_be(register) {
            return Ok(None);
        }
        // What LLVM reserves for a pseudo-instruction does not depend on the result.
        let registers = match rule.is_pseudo(model) {
            true => self,
            false => self.with_result_in(register),
        };
        registers.additional(model, rule).map(Some)
    }

    /// How many registers the rule needs at the same time besides its operands, its
    /// result and flags, with one for each fixed register that it overwrites. For a
    /// pseudo-instruction, this is what LLVM reserves.
    ///
    /// [`crate::frame_values`] counts something else: the new values of all rules for one
    /// access together, in the registers that the compiler gives them, where a constant or
    /// an address has a value of its own and a fixed register is none.
    pub fn additional(&self, model: &TargetModel, rule: &Rule) -> Result<usize, String> {
        let pseudo = Pseudo::new(model, rule, &rule.slots(), self)?;
        let values = pseudo.map_or_else(|| self.fewest(model, rule), |pseudo| pseudo.additional());
        let changed = rule.changes(model).into_iter();
        Ok(values + changed.filter(|register| register.width != 1).count())
    }

    /// The least number of registers for the values in between. A value can take the
    /// place of the one before, in the same register, and be in the result's before
    /// that is written. It cannot take the register of an operand, because the
    /// program may need the operand again.
    fn fewest(&self, model: &TargetModel, rule: &Rule) -> usize {
        let in_between = self.values.iter().filter(|value| !value.is_input);
        let (result, values): (Vec<_>, Vec<_>) = in_between.partition(|v| v.name == RESULT);
        let mut shared: Vec<_> = result.into_iter().map(Shared::new).collect();
        shared.extend(rule.into.map(|register| Shared {
            places: vec![Place::Fixed(register)],
            candidates: vec![register],
        }));
        let results = shared.len();

        let kept_apart_by_llvm = early_clobbers(model, rule);
        let conditions: Vec<_> = self.conditions().chain(kept_apart_by_llvm).collect();
        // With a register of its own for each value.
        let mut search = Search {
            conditions: &conditions,
            fewest: results + values.len(),
            seen: HashSet::new(),
        };
        search.share(&values, &mut shared);
        search.fewest - results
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

pub(crate) fn no_register(name: &str) -> String {
    format!("no register can hold `${name}`")
}

/// The registers that always hold the same number, such as RISC-V's `x0`.
pub fn never_changing(model: &TargetModel) -> impl Iterator<Item = (ArchitecturalRegister, u32)> {
    let constants = model.abi.registers.constants.iter().copied();
    constants.filter(|(register, _)| register.width == 32)
}

/// Whether LLVM keeps the result in this operand apart from all that the instruction only
/// reads. The ISA may only need that for one of them, but `@earlyclobber` in the generated
/// description (`instruction` in `crates/emit/src/description.rs`) is for all.
pub(crate) fn is_early_clobber(model: &TargetModel, step: &Step, operand: usize) -> bool {
    let is_only_read = |operand: &usize| {
        let operand = &step.operands[*operand];
        matches!(operand, Operand::Register { output: None, .. })
    };
    let mut pairs = model.syntax.forms[step.form].distinct.iter();
    pairs.any(|pair| pair.contains(&operand) && pair.iter().any(is_only_read))
}

/// What [`is_early_clobber`] keeps apart in the instructions of the rule. This only counts
/// for the number of registers, and not for the choices that the prover looks at.
fn early_clobbers(model: &TargetModel, rule: &Rule) -> Vec<Apart> {
    let mut found = vec![];
    for step in rule.steps() {
        let only_read = || {
            step.operands.iter().filter_map(|operand| match operand {
                Operand::Register {
                    input: Some(read),
                    output: None,
                } => Some(read.clone()),
                _ => None,
            })
        };
        for (index, operand) in step.operands.iter().enumerate() {
            if let Operand::Register {
                output: Some(written),
                ..
            } = operand
                && is_early_clobber(model, step, index)
            {
                found.extend(only_read().map(|other| Apart {
                    written: written.clone(),
                    other,
                    copied: None,
                }));
            }
        }
    }
    found
}

/// Values that are in the same register, one after the other.
struct Shared {
    places: Vec<Place>,
    /// The registers that can hold all of them.
    candidates: Vec<ArchitecturalRegister>,
}

impl Shared {
    fn new(value: &Value) -> Self {
        Self {
            places: vec![Place::Virtual(value.name.clone())],
            candidates: value.candidates.clone(),
        }
    }

    /// Whether a condition keeps the value out of this register.
    fn is_apart(&self, value: &Value, conditions: &[Apart]) -> bool {
        let new = Place::Virtual(value.name.clone());
        // `Apart::copied` changes nothing. Its value and `other` are read by the same
        // instruction, so they are in different registers, and `written` can never be
        // in both.
        conditions.iter().any(|apart| {
            let pair = [&apart.written, &apart.other];
            pair.contains(&&new) && pair.iter().any(|place| self.places.contains(place))
        })
    }

    /// With one more value, if that is possible.
    fn with(&self, value: &Value, conditions: &[Apart]) -> Option<Self> {
        let new = Self::new(value);
        let mut candidates = self.candidates.clone();
        candidates.retain(|register| new.candidates.contains(register));
        (!self.is_apart(value, conditions) && !candidates.is_empty()).then(|| Self {
            places: [&self.places[..], &new.places].concat(),
            candidates,
        })
    }
}

/// Looks for the least number of registers for the values.
struct Search<'a> {
    conditions: &'a [Apart],
    fewest: usize,
    /// What [`Self::share`] has tried already, see [`Self::is_new`].
    seen: HashSet<(usize, Vec<Future>)>,
}

/// All that a register means for the values that have none yet: which of them cannot be
/// there, and the numbers of the registers that can hold what it has.
type Future = (Vec<bool>, Vec<[u8; 3]>);

impl Search<'_> {
    /// Tries every way to put the values into the registers that are there already, or
    /// into new ones, and lowers `fewest` to the least number of registers.
    fn share(&mut self, values: &[&Value], shared: &mut Vec<Shared>) {
        if shared.len() >= self.fewest {
            return;
        }
        let [value, rest @ ..] = values else {
            self.fewest = shared.len();
            return;
        };
        if !self.is_new(values, shared) {
            return;
        }
        for index in 0..shared.len() {
            if let Some(larger) = shared[index].with(value, self.conditions) {
                let smaller = std::mem::replace(&mut shared[index], larger);
                self.share(rest, shared);
                shared[index] = smaller;
            }
        }
        shared.push(Shared::new(value));
        self.share(rest, shared);
        shared.pop();
    }

    /// Whether these registers differ from all before in what they mean for the rest.
    /// Values that nobody needs any more do not matter. Without this, the time doubles
    /// or triples with each of them.
    fn is_new(&mut self, rest: &[&Value], shared: &[Shared]) -> bool {
        let future = |shared: &Shared| {
            let is_apart = |value: &&Value| shared.is_apart(value, self.conditions);
            let candidates = shared.candidates.iter();
            (
                rest.iter().map(is_apart).collect(),
                candidates
                    .map(|r| [r.identifier, r.identifier_width, r.width])
                    .collect(),
            )
        };
        let mut futures: Vec<Future> = shared.iter().map(future).collect();
        futures.sort();
        self.seen.insert((rest.len(), futures))
    }
}

impl Rule {
    /// How many values from before the rule its instructions replace, as in `$a -> $dst`. If
    /// the program still needs such a value, LLVM has to copy it first, and that costs a
    /// cycle which [`Rule::cost`] does not have. Each value counts once, and one that the
    /// rule has made itself does not count.
    ///
    /// This also counts where the copy is always there: if the value is in a register that
    /// LLVM does not allocate, if the new one must be in another register, or if LLVM does not
    /// know that a pseudo-instruction replaces it (see [`Pseudo`]).
    pub fn overwritten(&self, model: &TargetModel) -> usize {
        let (mut replaced, mut written): (Vec<Place>, Vec<Place>) = (vec![], vec![]);
        for step in self.steps() {
            let mut outputs = vec![];
            for operand in &step.operands {
                let Operand::Register { input, output } = operand else {
                    continue;
                };
                // A fixed register that only gets a new value needs no copy.
                if let (Some(old), Some(new)) = (input, output)
                    && old != new
                    && !written.contains(old)
                    && !replaced.contains(old)
                {
                    replaced.push(old.clone());
                }
                outputs.extend(output.clone());
            }
            let implicit = model.instructions[step.form].implicit.iter();
            let implicit = implicit.filter(|(_, access)| access.write != Write::Never);
            outputs.extend(implicit.map(|(register, _)| Place::Fixed(*register)));
            written.extend(outputs);
        }
        replaced.len()
    }
}

/// This place, and those whose values the instructions replace with its value one
/// after the other. All of them can be in the same register.
pub fn replaced(rule: &Rule, place: Place) -> Vec<Place> {
    let mut places = vec![place];
    for operand in rule.steps().iter().rev().flat_map(|step| &step.operands) {
        if let Operand::Register {
            input: Some(old),
            output: Some(new),
        } = operand
            && places.contains(new)
            && !places.contains(old)
        {
            places.push(old.clone());
        }
    }
    places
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
    let read = |lives: &mut Vec<(Place, isize, isize)>, place: &Place, step| {
        if let Some((_, _, last)) = lives.iter_mut().find(|(known, ..)| known == place) {
            *last = step;
        }
    };
    rule.pattern.visit(&mut |node| match node {
        Node::Register(name) => live(&mut lives, &Place::Virtual(name.clone()), -1),
        Node::Fixed(register) => live(&mut lives, &Place::Fixed(*register), -1),
        _ => {}
    });
    // The place, the step, and what it replaces.
    let mut writes = vec![];
    // The place and the step, if the instruction reads it there.
    let mut reads = vec![];
    for (index, step) in (0..).zip(rule.steps()) {
        for operand in &step.operands {
            let Operand::Register { input, output } = operand else {
                continue;
            };
            if let Some(input) = input {
                // The pattern need not name a register that is always readable, such as
                // the stack pointer. It holds its value from before the rule too.
                if let Place::Fixed(_) = input {
                    live(&mut lives, input, -1);
                }
                read(&mut lives, input, index);
            }
            match (input, output) {
                (Some(input), None) => reads.push((input.clone(), index)),
                (input, Some(output)) => writes.push((output.clone(), index, input.as_ref())),
                (None, None) => {}
            }
        }
        // Registers that the instruction uses without an operand. Others, such
        // as flags, never hold a value of the rule.
        let implicit = model.instructions[step.form].implicit.iter();
        for (register, access) in implicit.filter(|(register, _)| can_be_given(model, *register)) {
            let place = Place::Fixed(*register);
            if access.needs_old_value() {
                live(&mut lives, &place, -1);
                read(&mut lives, &place, index);
                reads.push((place.clone(), index));
            }
            if access.write != Write::Never {
                writes.push((place, index, None));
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
    for (written, step, old) in &writes {
        let (step, old) = (*step, *old);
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
            let is_replaced = copied.is_some() && !reads.contains(&(other.clone(), step));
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

#[cfg(test)]
mod tests {
    use super::*;
    use rand::SeedableRng;

    fn register(identifier: u8) -> ArchitecturalRegister {
        ArchitecturalRegister {
            identifier,
            identifier_width: 4,
            width: 32,
        }
    }

    fn value(index: usize, candidates: Vec<ArchitecturalRegister>) -> Value {
        Value {
            name: format!("t{index}"),
            candidates,
            constants: vec![],
            is_input: false,
        }
    }

    fn fewest(values: &[Value], conditions: &[Apart]) -> usize {
        let mut search = Search {
            conditions,
            fewest: values.len(),
            seen: HashSet::new(),
        };
        search.share(&values.iter().collect::<Vec<_>>(), &mut vec![]);
        search.fewest
    }

    /// The third value fits the first register and the second one. Both ways leave a
    /// register with one candidate and one with two, but the last value only fits one.
    #[test]
    fn registers_with_other_candidates_are_new() {
        let candidates = [&[0, 1][..], &[2, 3], &[0, 2], &[1]].into_iter();
        let candidates = candidates.map(|some| some.iter().copied().map(register).collect());
        let values = candidates
            .enumerate()
            .map(|(index, some)| value(index, some));
        assert_eq!(fewest(&values.collect::<Vec<_>>(), &[]), 2);
    }

    /// The search skips what it has seen in another form. Here, every way to divide the
    /// values is tried instead.
    #[test]
    fn finds_the_least_number_of_registers() {
        let mut rng = StdRng::seed_from_u64(1);
        let mut counts = [0; 6];
        for _ in 0..500 {
            let candidates = |rng: &mut StdRng| {
                let one = rng.random_range(0..4);
                let some = (0..4).filter(|other| *other == one || rng.random());
                some.map(register).collect()
            };
            let values: Vec<_> = (0..5)
                .map(|index| value(index, candidates(&mut rng)))
                .collect();
            let mut conditions = vec![];
            for a in 0..5 {
                for b in 0..a {
                    if rng.random_range(0..5) < 2 {
                        conditions.push(Apart {
                            written: Place::Virtual(format!("t{a}")),
                            other: Place::Virtual(format!("t{b}")),
                            copied: None,
                        });
                    }
                }
            }

            let is_possible = |register: &Vec<usize>| {
                let is_together = |a: usize, b: usize| register[a] == register[b];
                let is_apart = conditions.iter().any(|apart| {
                    let index = |place: &Place| {
                        let place = Place::clone(place);
                        (0..5).position(|i| place == Place::Virtual(format!("t{i}")))
                    };
                    is_together(index(&apart.written).unwrap(), index(&apart.other).unwrap())
                });
                let has_one = |number: usize| {
                    let here = || (0..5).filter(|value| register[*value] == number);
                    let mut first = values[here().next().unwrap_or(0)].candidates.iter();
                    first.any(|r| here().all(|value| values[value].candidates.contains(r)))
                };
                !is_apart && (0..5).all(has_one)
            };
            let ways = (0..5usize.pow(5))
                .map(|way| (0..5).map(|value| way / 5usize.pow(value) % 5).collect());
            let expected = ways.filter(is_possible).map(|register: Vec<usize>| {
                let used: HashSet<_> = register.into_iter().collect();
                used.len()
            });
            let expected = expected.min().unwrap();

            assert_eq!(fewest(&values, &conditions), expected);
            counts[expected] += 1;
        }
        // Not only easy cases.
        assert!(counts[2..5].iter().all(|count| *count > 20), "{counts:?}");
    }
}
