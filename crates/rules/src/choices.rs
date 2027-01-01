//! Every choice of registers that the compiler may make for a rule, as
//! `docs/register-choices.md` describes it.
//!
//! The exhaustive test of the prover and the random tester follow this file. They look
//! for mistakes of the prover. So this file must not use [`crate::registers`],
//! which the prover relies on, and nobody may copy anything from there to here.
//! Where the two disagree, one of them is wrong about LLVM.
use std::collections::BTreeMap;

use isa_abi::registers::ReturnAddress;
use isa_spec::isa_specification::ArchitecturalRegister;
use model::{TargetModel, Write};

use crate::{Node, Operand, Place, RESULT, Rule, stack_pointer::StackPointer};

/// Decides whenever there is more than one possibility: at random, or one after the
/// other to go through all.
pub trait Pick {
    /// One of `0..all`, which is never empty. Those below `preferred` are more likely
    /// to show a mistake.
    fn pick(&mut self, preferred: usize, all: usize) -> usize;

    /// Whether two operands of the pattern may now be in one register. That is only
    /// possible for equal values, so a random choice should not do it often.
    fn may_share(&mut self) -> bool;
}

/// The register of each value that a rule names.
pub type Assignment = BTreeMap<String, ArchitecturalRegister>;

/// The register of each operand of an instruction. `None` for a number.
pub type Chosen = Vec<Option<ArchitecturalRegister>>;

/// Where the value of a name is, if an instruction reads it with two operands that it
/// does not write (Q180).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SameName {
    OneRegister,
    /// Also in two registers, if the operands have different classes. Only this is
    /// known from LLVM.
    TwoForTwoClasses,
    /// Also in two registers of one class. A rule should be right for these too.
    TwoRegisters,
}

/// What the compiler does with a rule.
pub struct Compiler<'r> {
    rule: &'r Rule,
    steps: Vec<Instruction<'r>>,
    /// Those that LLVM can use for any value.
    allocated: Vec<ArchitecturalRegister>,
    /// Those that hold an operand of the pattern only if the program itself has it
    /// there.
    special: Vec<ArchitecturalRegister>,
    /// The same for the result.
    special_for_result: Vec<ArchitecturalRegister>,
    /// Those that never change, such as RISC-V's `x0`. An operand of the pattern can be
    /// there if its value is the same: `replacement` in `Rules.cpp` passes on a register
    /// that a rewrite names, and `match` takes it as the operand of the next rule.
    constant: Vec<ArchitecturalRegister>,
    /// The pattern's registers.
    inputs: Vec<String>,
    stack_pointer: ArchitecturalRegister,
    /// Those that the rule names or that an instruction uses without an operand.
    fixed: Vec<ArchitecturalRegister>,
    /// For [`Self::separate`].
    pub same_name: SameName,
    /// Whether the generated compiler refuses to put the result into the stack pointer
    /// if the old value of an operand is copied there while the instruction still reads
    /// the stack pointer. It has to: `selectCopy` writes `$dst` as the stack pointer
    /// from the start, and LLVM does not follow the values of a reserved register.
    pub keeps_sp: bool,
}

struct Instruction<'r> {
    /// `None` for a number.
    operands: Vec<Option<RegisterOperand<'r>>>,
    /// Operands that the ISA wants to be different.
    distinct: &'r [[usize; 2]],
    /// Registers that it uses without an operand, also flags.
    reads: Vec<ArchitecturalRegister>,
    writes: Vec<ArchitecturalRegister>,
    /// Whether it uses memory, and whether it stores.
    memory: Option<bool>,
    jumps: bool,
}

struct RegisterOperand<'r> {
    input: Option<&'r Place>,
    output: Option<&'r Place>,
    /// The registers that it can name.
    class: Vec<ArchitecturalRegister>,
}

impl<'r> Instruction<'r> {
    fn registers(&self) -> impl Iterator<Item = (usize, &RegisterOperand<'r>)> {
        let operands = self.operands.iter().enumerate();
        operands.filter_map(|(index, operand)| Some((index, operand.as_ref()?)))
    }

    fn reads(&self, place: &Place) -> bool {
        self.registers().any(|(_, o)| o.input == Some(place)) || uses(&self.reads, place)
    }

    fn writes(&self, place: &Place) -> bool {
        self.registers().any(|(_, o)| o.output == Some(place)) || uses(&self.writes, place)
    }

    /// Whether it needs the value of this register there, and not only for a copy to
    /// another one.
    fn needs_in_place(&self, register: ArchitecturalRegister) -> bool {
        let place = Place::Fixed(register);
        let is_there = |o: &RegisterOperand| {
            o.input == Some(&place) && o.output.is_none_or(|output| *output == place)
        };
        self.registers().any(|(_, o)| is_there(o)) || self.reads.contains(&register)
    }

    /// Whether it only copies the value of this register to the register of a result.
    /// LLVM can move the copy up to where the value comes from, and does so with
    /// `biasPhysReg` in `MachineScheduler.cpp`. Then the register is free earlier.
    fn only_copies(&self, register: ArchitecturalRegister) -> bool {
        let place = Place::Fixed(register);
        let mut read = self.registers().filter(|(_, o)| o.input == Some(&place));
        !self.reads.contains(&register)
            && read.all(|(_, o)| matches!(o.output, Some(Place::Virtual(_))))
    }

    /// Nothing is chosen for these operands, but others can have to differ from them.
    fn fixed_operands(&self) -> Chosen {
        let register = |o: &Option<RegisterOperand>| {
            let o = o.as_ref()?;
            match o.output.or(o.input) {
                Some(Place::Fixed(register)) => Some(*register),
                _ => None,
            }
        };
        self.operands.iter().map(register).collect()
    }

    /// The registers of results that nothing is chosen for.
    fn fixed_results(&self) -> Vec<ArchitecturalRegister> {
        let operands = self.registers().filter_map(|(_, o)| match o.output {
            Some(Place::Fixed(register)) => Some(*register),
            _ => None,
        });
        operands.chain(self.writes.iter().copied()).collect()
    }

    /// Every place that it reads or writes.
    fn places(&self) -> impl Iterator<Item = Place> {
        let operands = self.registers().flat_map(|(_, o)| [o.input, o.output]);
        let implicit = self.reads.iter().chain(&self.writes);
        let implicit = implicit.map(|register| Place::Fixed(*register));
        operands.flatten().cloned().chain(implicit)
    }

    /// Whether the ISA allows this register for an operand beside those chosen.
    fn allows(&self, chosen: &Chosen, operand: usize, register: ArchitecturalRegister) -> bool {
        self.distinct.iter().all(|&[a, b]| {
            let other = match operand {
                _ if operand == a => b,
                _ if operand == b => a,
                _ => return true,
            };
            chosen[other] != Some(register)
        })
    }
}

/// Whether two operands that read the same value can be in these registers. Copy
/// propagation replaces the register of both, unless only one of them can name the new
/// one. Which operand comes first does not matter.
fn can_be_together([a, b]: [(&RegisterOperand, ArchitecturalRegister); 2]) -> bool {
    a.1 == b.1 || !a.0.class.contains(&b.1) || !b.0.class.contains(&a.1)
}

/// Whether the instruction needs the value of the register, there or for a copy.
fn reads(step: &Instruction, register: ArchitecturalRegister) -> bool {
    step.reads(&Place::Fixed(register))
}

fn uses(registers: &[ArchitecturalRegister], place: &Place) -> bool {
    matches!(place, Place::Fixed(register) if registers.contains(register))
}

/// What a register holds while an instruction reads its operands.
type Held = Vec<(ArchitecturalRegister, u32)>;

fn holds(held: &Held, register: ArchitecturalRegister) -> Option<u32> {
    let mut held = held.iter();
    held.find(|(r, _)| *r == register).map(|(_, value)| *value)
}

fn hold(held: &mut Held, register: ArchitecturalRegister, value: u32) {
    held.retain(|(r, _)| *r != register);
    held.push((register, value));
}

impl<'r> Compiler<'r> {
    pub fn new(model: &'r TargetModel, rule: &'r Rule) -> Self {
        let steps = rule.steps().iter().map(|step| {
            let facts = &model.instructions[step.form];
            let operands = step.operands.iter().zip(&facts.operands);
            let operands = operands.map(|(operand, facts)| match operand {
                Operand::Register { input, output } => Some(RegisterOperand {
                    input: input.as_ref(),
                    output: output.as_ref(),
                    class: facts
                        .registers
                        .iter()
                        .map(|(_, register)| *register)
                        .collect(),
                }),
                _ => None,
            });
            // One with a value that never changes is like a number.
            let implicit = step.implicit(model);
            let implicit = implicit.iter();
            let implicit = implicit.filter(|(r, _)| model.abi.registers.constant(*r).is_none());
            let read = implicit
                .clone()
                .filter(|(_, access)| access.needs_old_value());
            let written = implicit.filter(|(_, access)| access.write != Write::Never);
            let has_memory = !facts.memory.is_empty();
            Instruction {
                operands: operands.collect(),
                distinct: &model.syntax.forms[step.form].distinct,
                reads: read.map(|(register, _)| *register).collect(),
                writes: written.map(|(register, _)| *register).collect(),
                memory: has_memory.then(|| facts.memory.iter().any(|m| m.write)),
                jumps: facts.transfer.is_some(),
            }
        });
        let steps: Vec<_> = steps.collect();

        let abi = &model.abi.registers;
        let mut special = vec![abi.stack_pointer, abi.frame_pointer];
        if let ReturnAddress::Register(register) = abi.return_address {
            special.push(register);
        }
        // The generated compiler leaves the stack pointer out if the answer is no.
        let mut special_for_result = special.clone();
        let may_be_sp = matches!(rule.moves_sp, None | Some(StackPointer::May));
        special_for_result.retain(|r| may_be_sp || *r != abi.stack_pointer);
        let all = abi.roles.iter().map(|role| role.register);
        let allocated = all.filter(|register| model.is_allocatable(*register));

        let constant = abi.constants.iter().map(|(register, _)| *register);
        let constant = constant.filter(|register| register.width == 32);

        let mut fixed = vec![];
        let mut add = |place: &Place| {
            if let Place::Fixed(register) = place
                && register.width == 32
                && abi.constant(*register).is_none()
                && !fixed.contains(register)
            {
                fixed.push(*register);
            }
        };
        let mut inputs = vec![];
        rule.pattern.visit(&mut |node| match node {
            Node::Fixed(register) => add(&Place::Fixed(*register)),
            Node::Register(name) if !inputs.contains(name) => inputs.push(name.clone()),
            _ => {}
        });
        add(&Place::Fixed(abi.stack_pointer));
        steps
            .iter()
            .flat_map(Instruction::places)
            .for_each(|place| add(&place));
        Self {
            rule,
            steps,
            allocated: allocated.collect(),
            special,
            special_for_result,
            constant: constant.collect(),
            inputs,
            stack_pointer: abi.stack_pointer,
            fixed,
            same_name: SameName::TwoForTwoClasses,
            keeps_sp: true,
        }
    }

    /// The registers that the rule names or that an instruction uses without an operand,
    /// and the stack pointer. Without those that always hold the same value.
    pub fn fixed(&self) -> &[ArchitecturalRegister] {
        &self.fixed
    }

    /// Whether an instruction reads a register that the rule fixes, or flags, after
    /// an earlier one wrote it. The generator then makes one pseudo-instruction, as
    /// for a branch, and the registers are those of [`Self::whole`].
    pub fn stays_together(&self) -> bool {
        let is_passed = |(index, step): (usize, &Instruction)| {
            step.places().any(|place| {
                let mut earlier = self.steps[..index].iter();
                matches!(place, Place::Fixed(_))
                    && step.reads(&place)
                    && earlier.any(|earlier| earlier.writes(&place))
            })
        };
        self.steps.iter().any(|step| step.jumps) || self.steps.iter().enumerate().any(is_passed)
    }

    /// Whether an instruction must stay behind an earlier one.
    fn depends_on(&self, index: usize, earlier: usize) -> bool {
        let [ours, theirs] = [index, earlier].map(|index| &self.steps[index]);
        let shares_a_place = ours.places().any(|place| {
            let writes_both = ours.writes(&place) && theirs.writes(&place);
            ours.reads(&place) && theirs.writes(&place)
                || ours.writes(&place) && theirs.reads(&place)
                || writes_both && [index, earlier].iter().any(|i| self.is_used(&place, *i))
        });
        let shares_memory = match (ours.memory, theirs.memory) {
            (Some(ours), Some(theirs)) => ours || theirs,
            _ => false,
        };
        shares_a_place || shares_memory || ours.jumps
    }

    /// Whether anything needs what an instruction writes to this place. LLVM marks the
    /// other results as dead, and keeps no order between two dead ones in the same
    /// register (`ScheduleDAGInstrs::addPhysRegDeps`).
    fn is_used(&self, place: &Place, writer: usize) -> bool {
        match place {
            Place::Fixed(register) => {
                let later = writer + 1..self.steps.len();
                self.is_first_needed(*register, later, reads)
            }
            Place::Virtual(_) => true,
        }
    }

    /// An order in which the instructions can run.
    pub fn order(&self, pick: &mut impl Pick) -> Vec<usize> {
        let mut order = vec![];
        let mut left: Vec<_> = (0..self.steps.len()).collect();
        while !left.is_empty() {
            let is_ready = |index: usize| {
                let mut earlier = left.iter().take_while(|other| **other < index);
                !earlier.any(|other| self.depends_on(index, *other))
            };
            let ready: Vec<_> = left.iter().copied().filter(|i| is_ready(*i)).collect();
            let next = match ready[..] {
                [only] => only,
                _ => ready[pick.pick(0, ready.len())],
            };
            left.retain(|index| *index != next);
            order.push(next);
        }
        order
    }

    /// Whether the rule still needs what is in the register now, after the instruction
    /// at this position. Not if the instruction itself writes something else there.
    /// `needs` says which instructions need it.
    fn is_needed_after(
        &self,
        register: ArchitecturalRegister,
        order: &[usize],
        position: usize,
        needs: impl Fn(&Instruction, ArchitecturalRegister) -> bool,
    ) -> bool {
        let later = order[position + 1..].iter().copied();
        !self.steps[order[position]].writes(&Place::Fixed(register))
            && self.is_first_needed(register, later, needs)
    }

    /// Whether these instructions, or the end of the rule, need what is in the register
    /// before them.
    fn is_first_needed(
        &self,
        register: ArchitecturalRegister,
        steps: impl IntoIterator<Item = usize>,
        needs: impl Fn(&Instruction, ArchitecturalRegister) -> bool,
    ) -> bool {
        for index in steps {
            if needs(&self.steps[index], register) {
                return true;
            }
            if self.steps[index].writes(&Place::Fixed(register)) {
                return false;
            }
        }
        self.rule.into == Some(register)
    }

    /// Where LLVM can put a value that an instruction writes.
    fn can_be_written(&self, place: &Place, register: ArchitecturalRegister) -> bool {
        let is_result = matches!(place, Place::Virtual(name) if name == RESULT);
        self.allocated.contains(&register)
            || is_result && self.special_for_result.contains(&register)
    }

    /// Where LLVM can have a value that an instruction reads, if the rule needs
    /// nothing else there. Registers that never change are not among them, because the
    /// value matters there.
    fn can_be_read(&self, place: &Place, register: ArchitecturalRegister) -> bool {
        let is_special = self.is_input(place) && self.special.contains(&register);
        self.allocated.contains(&register) || is_special
    }

    fn is_input(&self, place: &Place) -> bool {
        matches!(place, Place::Virtual(name) if self.inputs.contains(name))
    }

    /// Registers for the operands of one instruction, if LLVM chooses new ones for
    /// each. `value` is what a place holds just before the instruction. `None` if
    /// too few registers are left after these picks.
    pub fn separate(
        &self,
        order: &[usize],
        position: usize,
        value: impl Fn(&Place) -> u32,
        pick: &mut impl Pick,
    ) -> Option<Chosen> {
        let step = &self.steps[order[position]];
        // The copies for later instructions can run before this one.
        let needs = |step: &Instruction, r| reads(step, r) && !step.only_copies(r);
        let is_needed = |register| self.is_needed_after(register, order, position, needs);
        let mut chosen = step.fixed_operands();
        // Results have a register each.
        let mut written = step.fixed_results();
        let mut held = Held::new();
        for &register in &self.fixed {
            let is_in_use = is_needed(register) || step.needs_in_place(register);
            if is_in_use || register == self.stack_pointer {
                hold(&mut held, register, value(&Place::Fixed(register)));
            }
        }

        // The copies before the instruction. Two copies to one register are no choice.
        for (index, operand) in step.registers() {
            let (Some(input), Some(output)) = (operand.input, operand.output) else {
                continue;
            };
            let register = match output {
                Place::Fixed(register) => *register,
                Place::Virtual(_) => {
                    // If the operand is in the stack pointer already, the copy changes
                    // nothing there, and the generated compiler allows it.
                    let is_there = |r| match input {
                        Place::Fixed(register) => *register == r,
                        Place::Virtual(_) => {
                            self.can_be_read(input, r) && holds(&held, r) == Some(value(input))
                        }
                    };
                    let mut class = operand.class.clone();
                    class.retain(|r| {
                        self.can_be_written(output, *r)
                            && !is_needed(*r)
                            && (!step.needs_in_place(*r)
                                || *r == self.stack_pointer && (!self.keeps_sp || is_there(*r)))
                            && !written.contains(r)
                            && step.allows(&chosen, index, *r)
                    });
                    self.pick(class, &held, pick)?
                }
            };
            chosen[index] = Some(register);
            written.push(register);
            // A copy to a register with a value that never changes is lost.
            if matches!(output, Place::Virtual(_)) || self.fixed.contains(&register) {
                hold(&mut held, register, value(input));
            }
        }

        // What the instruction only reads.
        for (index, operand) in step.registers() {
            let (Some(input), None) = (operand.input, operand.output) else {
                continue;
            };
            let register = match input {
                Place::Fixed(register) => *register,
                Place::Virtual(_) => {
                    let mut class = operand.class.clone();
                    class.retain(|r| {
                        let is_right = match holds(&held, *r) {
                            // Also if another operand is there already: a value that an
                            // instruction wrote never is.
                            _ if self.constant.contains(r) => {
                                self.is_input(input) && value(&Place::Fixed(*r)) == value(input)
                            }
                            Some(other) => other == value(input),
                            None => self.can_be_read(input, *r),
                        };
                        let mut others = step
                            .registers()
                            .filter(|(_, o)| o.output.is_none() && o.input == Some(input));
                        is_right
                            && step.allows(&chosen, index, *r)
                            && others.all(|(other, o)| match self.same_name {
                                SameName::OneRegister => {
                                    o.class.contains(r) && chosen[other].is_none_or(|c| c == *r)
                                }
                                SameName::TwoForTwoClasses => chosen[other]
                                    .is_none_or(|c| can_be_together([(operand, *r), (o, c)])),
                                SameName::TwoRegisters => true,
                            })
                    });
                    self.pick(class, &held, pick)?
                }
            };
            chosen[index] = Some(register);
            if let Place::Virtual(_) = input {
                hold(&mut held, register, value(input));
            }
        }

        // What it only writes, after it has read everything.
        for (index, operand) in step.registers() {
            let (None, Some(output)) = (operand.input, operand.output) else {
                continue;
            };
            let register = match output {
                Place::Fixed(register) => *register,
                Place::Virtual(_) => {
                    let mut class = operand.class.clone();
                    class.retain(|r| {
                        self.can_be_written(output, *r)
                            && !is_needed(*r)
                            && !written.contains(r)
                            && step.allows(&chosen, index, *r)
                    });
                    self.pick(class, &held, pick)?
                }
            };
            chosen[index] = Some(register);
            written.push(register);
        }
        Some(chosen)
    }

    /// One register for each value, for the whole rule. `are_equal` says whether two
    /// places hold the same value at the start. If `result` is there, `$dst` is in it.
    /// `None` if there is no choice after these picks.
    pub fn whole(
        &self,
        are_equal: impl Fn(&Place, &Place) -> bool,
        result: Option<ArchitecturalRegister>,
        pick: &mut impl Pick,
    ) -> Option<Assignment> {
        let mut homes = Homes {
            of: Assignment::new(),
            places: self
                .fixed
                .iter()
                .chain(&self.constant)
                .map(|r| (*r, vec![Place::Fixed(*r)]))
                .collect(),
        };
        for name in &self.inputs {
            let place = Place::Virtual(name.clone());
            let may_share = pick.may_share();
            let mut class = self.class(&place);
            class.extend(self.special.iter().filter(|r| !self.allocated.contains(r)));
            class.extend(&self.constant);
            class.retain(|r| self.can_name(&place, *r));
            class.retain(|r| {
                homes.at(*r).iter().all(|other| match other {
                    Place::Virtual(_) => may_share && are_equal(&place, other),
                    Place::Fixed(_) => {
                        let can_be_free = *r != self.stack_pointer && !self.constant.contains(r);
                        can_be_free || are_equal(&place, other)
                    }
                })
            });
            let preferred = |r: &_| self.fixed.contains(r) || self.constant.contains(r);
            let register = choose(class, preferred, pick)?;
            // A fixed register can also be free, and hold something else.
            homes
                .places_at(register)
                .retain(|other| are_equal(&place, other));
            homes.places_at(register).push(place);
            homes.of.insert(name.clone(), register);
        }

        let becomes_result = self.becomes_result();
        for (index, step) in self.steps.iter().enumerate() {
            let is_needed = |place: &Place| match place {
                Place::Fixed(register) => {
                    let order: Vec<_> = (0..self.steps.len()).collect();
                    self.is_needed_after(*register, &order, index, reads)
                }
                Place::Virtual(name) => {
                    let mut later = self.steps[index + 1..].iter();
                    name == RESULT || later.any(|step| step.reads(place))
                }
            };
            let mut chosen = step.fixed_operands();
            for (operand, o) in step.registers().filter(|(_, o)| o.output.is_none()) {
                chosen[operand] = homes.register(o.input?);
            }
            let is_read = |place: &Place| {
                let mut read = step.registers().filter(|(_, o)| o.output.is_none());
                read.any(|(_, o)| o.input == Some(place)) || uses(&step.reads, place)
            };

            let mut written = step.fixed_results();
            let is_lost = |r: &_| !self.constant.contains(r) && homes.at(*r).iter().any(is_needed);
            if written.iter().any(is_lost) {
                return None;
            }
            for (operand, o) in step.registers() {
                let Some(output) = o.output else { continue };
                let old = o.input.and_then(|input| homes.register(input));
                let is_free = |r: &ArchitecturalRegister| {
                    let is_lost = |place| is_needed(place) || o.input.is_some() && is_read(place);
                    let is_lost = match old == Some(*r) {
                        true => homes.at(*r).iter().any(is_needed),
                        false => homes.at(*r).iter().any(is_lost),
                    };
                    !is_lost && !written.contains(r) && step.allows(&chosen, operand, *r)
                };
                let name = match output {
                    Place::Virtual(name) => name,
                    // Something that the instruction reads there would be lost. A copy to
                    // a register that never changes does nothing.
                    Place::Fixed(r)
                        if o.input.is_some() && old != Some(*r) && !self.constant.contains(r) =>
                    {
                        match homes.at(*r).iter().any(is_read) {
                            true => return None,
                            false => continue,
                        }
                    }
                    Place::Fixed(_) => continue,
                };
                let mut class = self.class(output);
                if becomes_result.contains(&output) {
                    let more = self
                        .special_for_result
                        .iter()
                        .filter(|r| !self.allocated.contains(r));
                    class.extend(more);
                }
                if let Some(result) = result
                    && name == RESULT
                {
                    class.retain(|r| *r == result);
                }
                class.retain(|r| self.can_name(output, *r) && is_free(r));
                let is_used = |r: &_| homes.places.iter().any(|(used, _)| used == r);
                let register = choose(class, is_used, pick)?;
                chosen[operand] = Some(register);
                written.push(register);
            }

            // Everything that it reads must still be there.
            for (_, o) in step.registers() {
                // One with a value that never changes is always right.
                let is_constant =
                    |place: &Place| matches!(place, Place::Fixed(r) if !self.fixed.contains(r));
                if let Some(input) = o.input
                    && !is_constant(input)
                    && !homes.at(homes.register(input)?).contains(input)
                {
                    return None;
                }
            }
            if step
                .reads
                .iter()
                .any(|r| r.width == 32 && !homes.at(*r).contains(&Place::Fixed(*r)))
            {
                return None;
            }
            let distinct = step.distinct.iter();
            if distinct
                .map(|pair| pair.map(|o| chosen[o]))
                .any(|[a, b]| a == b)
            {
                return None;
            }

            // A write to a register that never changes does nothing.
            for register in written.into_iter().filter(|r| !self.constant.contains(r)) {
                *homes.places_at(register) = vec![];
            }
            for register in &step.writes {
                homes.places_at(*register).push(Place::Fixed(*register));
            }
            for (operand, o) in step.registers() {
                let (Some(output), Some(register)) = (o.output, chosen[operand]) else {
                    continue;
                };
                homes.places_at(register).push(output.clone());
                if let Place::Virtual(name) = output {
                    homes.of.insert(name.clone(), register);
                }
            }
        }
        Some(homes.of)
    }

    /// The registers that LLVM can use for a value and that an operand can name.
    fn class(&self, place: &Place) -> Vec<ArchitecturalRegister> {
        let class = self.allocated.iter().copied();
        class
            .filter(|register| self.can_name(place, *register))
            .collect()
    }

    /// Whether every operand with this value can name the register.
    fn can_name(&self, place: &Place, register: ArchitecturalRegister) -> bool {
        let mut operands = self.steps.iter().flat_map(Instruction::registers);
        operands.all(|(_, o)| {
            let is_there = match o.output {
                Some(output) => output == place,
                None => o.input == Some(place),
            };
            !is_there || o.class.contains(&register)
        })
    }

    /// The result, and the values that instructions replace with it one after the
    /// other.
    fn becomes_result(&self) -> Vec<&Place> {
        let mut places = vec![];
        for (_, o) in self.steps.iter().rev().flat_map(Instruction::registers) {
            if let Some(output) = o.output
                && (matches!(output, Place::Virtual(name) if name == RESULT)
                    || places.contains(&output))
            {
                places.extend([Some(output), o.input].into_iter().flatten());
            }
        }
        places
    }

    /// Prefers registers that hold something, and those that the rule names.
    fn pick(
        &self,
        class: Vec<ArchitecturalRegister>,
        held: &Held,
        pick: &mut impl Pick,
    ) -> Option<ArchitecturalRegister> {
        let is_preferred = |r: &_| holds(held, *r).is_some() || self.fixed.contains(r);
        choose(class, is_preferred, pick)
    }
}

/// One of these registers, or `None` if there are none.
fn choose(
    mut class: Vec<ArchitecturalRegister>,
    is_preferred: impl Fn(&ArchitecturalRegister) -> bool,
    pick: &mut impl Pick,
) -> Option<ArchitecturalRegister> {
    class.sort_by_key(|r| !is_preferred(r));
    let preferred = class.iter().filter(|r| is_preferred(r)).count();
    match class[..] {
        [] => None,
        [only] => Some(only),
        _ => Some(class[pick.pick(preferred, class.len())]),
    }
}

/// Where each value is, if it has one register for the whole rule.
struct Homes {
    of: Assignment,
    /// The places whose value is in a register now. Those with equal values can be in
    /// the same one.
    places: Vec<(ArchitecturalRegister, Vec<Place>)>,
}

impl Homes {
    fn register(&self, place: &Place) -> Option<ArchitecturalRegister> {
        match place {
            Place::Fixed(register) => Some(*register),
            Place::Virtual(name) => self.of.get(name).copied(),
        }
    }

    fn at(&self, register: ArchitecturalRegister) -> &[Place] {
        let mut places = self.places.iter();
        places
            .find(|(r, _)| *r == register)
            .map_or(&[], |(_, places)| places)
    }

    fn places_at(&mut self, register: ArchitecturalRegister) -> &mut Vec<Place> {
        let index = self.places.iter().position(|(r, _)| *r == register);
        let index = index.unwrap_or_else(|| {
            self.places.push((register, vec![]));
            self.places.len() - 1
        });
        &mut self.places[index].1
    }
}
