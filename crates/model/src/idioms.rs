//! Searches for instructions with fixed roles. Each candidate is compared with
//! the effects that its role requires, for all states.
use std::cmp::Reverse;

use isa_abi::registers::{Preservation, ReturnAddress};
use isa_spec::{
    instruction_semantics::{Effect, Expr, add, read_memory},
    isa_specification::ArchitecturalRegister,
    syntax::{AliasOperand, OperandKind, ResolvedSyntax},
};

use crate::{
    Address, Base, Destination, Idiom, IdiomOperand, Idioms, InstructionModel, MemoryModel, Write,
    context::{Context, number},
    form::{Form, offset},
    instruction::{Facts, aligned},
};

/// Where the return address is on entry to a function, and how a call gets it
/// there.
#[derive(Clone, Copy)]
enum Entry {
    /// The call is a plain jump.
    None,
    Register,
    /// Bytes that a call pushes, or `None` before one has been found.
    Stack {
        offset: i32,
        pushed: Option<i64>,
    },
}

pub(crate) struct Search<'s, 'a> {
    context: &'a Context<'a>,
    facts: &'s [Facts<'a>],
    nop: Idiom,
}

/// The operand that an idiom leaves open.
struct Argument {
    index: usize,
    /// The address that it stands for.
    target: fn(&Form, usize) -> Expr,
    /// Another operand value that makes the target exact.
    cancel: i64,
    /// Whether the search prefers other forms.
    last_resort: bool,
}

impl Argument {
    fn new(index: usize, target: fn(&Form, usize) -> Expr) -> Self {
        Self {
            index,
            target,
            cancel: 0,
            last_resort: false,
        }
    }
}

/// Operand values that a search tries beside 0, 1 and -1.
#[derive(Clone, Copy, Default)]
struct Values<'v> {
    /// The only registers to try, or `None` for one of every kind.
    registers: Option<&'v [ArchitecturalRegister]>,
    numbers: &'v [i64],
}

fn address(form: &Form, index: usize) -> Expr {
    form.value(index).expect("an address is a number")
}

fn label(form: &Form, index: usize) -> Expr {
    let distance = form.value(index).expect("a distance is a number");
    add(form.own_address(), distance)
}

fn register(form: &Form, index: usize) -> Expr {
    let selector = form.selectors[index].clone();
    form.context
        .read(selector.expect("a base is a register operand"), 32)
}

/// Orders forms that do the same: first the shortest, then the one with the
/// fewest operands.
fn simplicity(facts: &Facts) -> (u8, usize) {
    (facts.model.size, facts.model.operands.len())
}

/// The shortest form without effects, first among the aliases that take no
/// operands, since those include the one meant as a no-operation.
pub(crate) fn nop(facts: &[Facts], syntax: &ResolvedSyntax) -> Result<Idiom, String> {
    let is_idle = |facts: &Facts| {
        let model = &facts.model;
        model.memory.is_empty()
            && model.transfer.is_none()
            && model.delay_slots == 0
            && !facts.form.syntax.form.side_effects
    };
    let mut sizes: Vec<u8> = facts.iter().map(|f| f.model.size).collect();
    sizes.sort_unstable();
    sizes.dedup();
    for size in sizes {
        let suitable = |f: &Facts| f.model.size == size && is_idle(f);
        let from_aliases = syntax.aliases.iter().filter_map(|alias| {
            let values = alias.alias.operands.iter().map(|operand| match operand {
                AliasOperand::Value(value) => Some(IdiomOperand::Value(*value)),
                AliasOperand::Named(_) | AliasOperand::Several(_) => None,
            });
            Some((alias.target, values.collect::<Option<Vec<_>>>()?))
        });
        let from_aliases = from_aliases.filter(|(form, _)| suitable(&facts[*form]));
        let mut searched: Vec<_> = facts.iter().enumerate().collect();
        searched.retain(|(_, f)| suitable(f));
        // An instruction meant for this has no effects with any operands.
        searched.sort_by_key(|(_, f)| !f.form.effects.is_empty());
        let searched = searched.into_iter().flat_map(|(i, f)| {
            let operands = candidates(&f.form, None, Values::default());
            operands.into_iter().map(move |values| (i, values))
        });
        for (form, operands) in from_aliases.chain(searched) {
            if let Some(chosen) = choose(&facts[form].form, &operands)?
                && chosen.equivalent(&chosen.effects, &[], &[])?
            {
                return Ok(Idiom { form, operands });
            }
        }
    }
    Err("no instruction does nothing, so delay slots and padding cannot be filled".into())
}

/// The form with an idiom's operands. `None` if it cannot be encoded.
fn choose<'a>(form: &Form<'a>, operands: &[IdiomOperand]) -> Result<Option<Form<'a>>, String> {
    let raw = operands.iter().enumerate().map(|(i, operand)| {
        Ok(match operand {
            IdiomOperand::Value(value) => Some(form.operand(i).encode(*value)?),
            IdiomOperand::Argument => None,
        })
    });
    form.with_operands(&raw.collect::<Result<Vec<_>, String>>()?)
}

/// Operand values worth trying, in a fixed order.
fn candidates(form: &Form, argument: Option<usize>, tried: Values) -> Vec<Vec<IdiomOperand>> {
    let registers = &form.context.abi.registers;
    let isa = &form.context.machine.isa;
    let link = match registers.return_address {
        ReturnAddress::Register(register) => Some(register),
        ReturnAddress::Stack { .. } => None,
    };
    let free: Vec<_> = registers
        .with(Preservation::Caller)
        .map(|role| role.register)
        .filter(|register| Some(*register) != link)
        .collect();
    let mut lists = vec![vec![]];
    for index in 0..form.syntax.operands.len() {
        let operand = form.operand(index);
        let mut values: Vec<i64> = match &operand.operand.kind {
            _ if argument == Some(index) => vec![],
            OperandKind::Register => {
                let named = &form.registers[index];
                let value = |register| {
                    let mut named = named.iter();
                    named.find(|(_, r)| *r == register).map(|(value, _)| *value)
                };
                if let Some(only) = tried.registers {
                    only.iter()
                        .filter_map(|&register| value(register))
                        .collect()
                } else {
                    let free = free.iter().find_map(|&register| value(register));
                    let zero = registers.zero().and_then(value);
                    let fixed = [link, Some(isa.sp.register), Some(isa.pc)];
                    let fixed = fixed.into_iter().flatten().filter_map(value);
                    zero.into_iter().chain(free).chain(fixed).collect()
                }
            }
            OperandKind::Names(names) => names.iter().map(|(value, _)| (*value).into()).collect(),
            OperandKind::RegisterList => {
                let mut bits = form.registers[index].iter();
                let pc = bits.find(|(_, register)| *register == isa.pc);
                pc.map(|(bit, _)| 1 << bit).into_iter().collect()
            }
            _ => [&[0], tried.numbers, &[1, -1]].concat(),
        };
        let mut seen = vec![];
        values.retain(|value| {
            let new = !seen.contains(value) && operand.encode(*value).is_ok();
            seen.push(*value);
            new
        });
        let choices: Vec<_> = if argument == Some(index) {
            vec![IdiomOperand::Argument]
        } else {
            values.into_iter().map(IdiomOperand::Value).collect()
        };
        let extend = |list: &Vec<IdiomOperand>| {
            let list = list.clone();
            let choices = choices.clone().into_iter();
            choices.map(move |choice| [&list[..], &[choice]].concat())
        };
        lists = lists.iter().flat_map(extend).collect();
    }
    lists
}

impl<'s, 'a> Search<'s, 'a> {
    pub fn new(context: &'a Context<'a>, facts: &'s [Facts<'a>], nop: Idiom) -> Self {
        Self {
            context,
            facts,
            nop,
        }
    }

    pub fn run(self) -> Result<Idioms, String> {
        let missing = |what: &str| format!("no instruction {what} without other effects");
        let entry = match self.context.abi.registers.return_address {
            ReturnAddress::Register(_) => Entry::Register,
            ReturnAddress::Stack { offset } => Entry::Stack {
                offset,
                pushed: None,
            },
        };
        let jump = self.find(Self::label, Entry::None)?;
        let jump_register = self.find(Self::base, Entry::None)?;
        let (jump, _) = jump.ok_or_else(|| missing("jumps to a label"))?;
        let (jump_register, _) =
            jump_register.ok_or_else(|| missing("jumps to the address in a register"))?;
        let call = self.call(Self::label, &jump, entry)?;
        let (call, entry) = call.ok_or_else(|| {
            missing("calls a label and stores the return address where the ABI expects it")
        })?;
        let call_register = self.call(Self::base, &jump_register, entry)?;
        Ok(Idioms {
            jump,
            jump_register,
            call,
            call_register: call_register.map(|(steps, _)| steps),
            ret: self
                .ret(entry)?
                .ok_or_else(|| missing("returns to the address that a call stores"))?,
            nop: self.nop,
        })
    }

    fn label(facts: &Facts) -> Vec<Argument> {
        match facts.model.transfer.as_ref().map(|t| &t.target) {
            Some(Destination::Label(index)) => vec![Argument::new(*index, label)],
            // Its reach depends on where the program is loaded.
            Some(Destination::Absolute(index)) => vec![Argument {
                last_resort: true,
                ..Argument::new(*index, address)
            }],
            _ => vec![],
        }
    }

    fn base(facts: &Facts) -> Vec<Argument> {
        match facts.model.transfer.as_ref().map(|t| &t.target) {
            Some(Destination::Register(Address {
                base: Base::Operand(index),
                constant,
                ..
            })) => vec![Argument {
                cancel: -constant,
                ..Argument::new(*index, register)
            }],
            // Another operand may make it a jump, as in `or` with a zero.
            Some(Destination::Other) => {
                let operands = facts.model.operands.iter().enumerate();
                let read = operands.filter(|(i, operand)| {
                    operand.access.read && facts.form.selectors[*i].is_some()
                });
                let arguments = read.map(|(index, _)| Argument {
                    last_resort: true,
                    ..Argument::new(index, register)
                });
                arguments.collect()
            }
            _ => vec![],
        }
    }

    /// The first idiom that goes to its argument and stores the return address
    /// as `entry` asks. Forms with the widest argument are tried first, so
    /// that a jump has the longest range, and then the simplest.
    fn find(
        &self,
        arguments: fn(&Facts) -> Vec<Argument>,
        entry: Entry,
    ) -> Result<Option<(Idiom, Entry)>, String> {
        // Saves trying every operand of forms that cannot store it.
        let can_store = |model: &InstructionModel| match entry {
            Entry::None => true,
            Entry::Register => {
                let operands = model.operands.iter().map(|operand| operand.access);
                let mut accesses = operands.chain(model.implicit.iter().map(|(_, a)| *a));
                accesses.any(|access| access.write != Write::Never)
            }
            Entry::Stack { .. } => model.memory.iter().any(|access| access.write),
        };
        let forms = self.facts.iter().enumerate();
        let mut forms: Vec<_> = forms
            .filter(|(_, facts)| !facts.form.syntax.form.side_effects)
            .filter(|(_, facts)| can_store(&facts.model))
            .flat_map(|(i, facts)| arguments(facts).into_iter().map(move |a| (i, facts, a)))
            .collect();
        forms.sort_by_key(|(_, facts, argument)| {
            let operand = facts.form.operand(argument.index);
            let reach = operand.bits.len() + usize::from(operand.operand.low_zeros);
            (argument.last_resort, Reverse(reach), simplicity(facts))
        });
        for (form, facts, argument) in forms {
            let tried = Values {
                numbers: &[argument.cancel],
                ..Values::default()
            };
            for operands in candidates(&facts.form, Some(argument.index), tried) {
                let Some(chosen) = choose(&facts.form, &operands)? else {
                    continue;
                };
                let target = (argument.target)(&chosen, argument.index);
                let address = facts.return_address(self.slot_size());
                let Some((mut goal, entry)) = self.store_link(&chosen, entry, address)? else {
                    continue;
                };
                goal.push(self.go_to(target.clone()));
                if self.reaches(&chosen, target, &goal)? {
                    return Ok(Some((Idiom { form, operands }, entry)));
                }
            }
        }
        Ok(None)
    }

    fn slot_size(&self) -> u8 {
        self.facts[self.nop.form].model.size
    }

    /// A call as one instruction, or else as steps before a jump.
    fn call(
        &self,
        arguments: fn(&Facts) -> Vec<Argument>,
        jump: &Idiom,
        entry: Entry,
    ) -> Result<Option<(Vec<Idiom>, Entry)>, String> {
        if let Some((idiom, entry)) = self.find(arguments, entry)? {
            return Ok(Some((vec![idiom], entry)));
        }
        let mut steps = vec![jump.clone()];
        let (register, entry) = match self.context.abi.registers.return_address {
            ReturnAddress::Register(link) => (link, entry),
            ReturnAddress::Stack { .. } => {
                let Some(scratch) = self.scratch() else {
                    return Ok(None);
                };
                let Some((push, entry)) = self.push(scratch, entry)? else {
                    return Ok(None);
                };
                steps.insert(0, push);
                (scratch, entry)
            }
        };
        let Some(save) = self.save_address(register, &steps)? else {
            return Ok(None);
        };
        steps.insert(0, save);
        Ok(Some((steps, entry)))
    }

    /// A register that a call may change and that passes no argument.
    fn scratch(&self) -> Option<ArchitecturalRegister> {
        let abi = self.context.abi;
        let mut registers = abi.registers.with(Preservation::Caller);
        let found = registers
            .find(|role| role.register.width == 32 && !abi.call.arguments.contains(&role.register));
        found.map(|role| role.register)
    }

    /// Stores a register where a function expects its return address.
    fn push(
        &self,
        register: ArchitecturalRegister,
        entry: Entry,
    ) -> Result<Option<(Idiom, Entry)>, String> {
        let registers = [register, self.context.machine.isa.sp.register];
        let tried = Values {
            registers: Some(&registers),
            numbers: &[-4, 4],
        };
        let stores = |model: &InstructionModel| !model.memory.is_empty();
        self.step(tried, stores, |form| {
            self.store_link(form, entry, self.context.read(number(register), 32))
        })
    }

    /// Writes the address after `rest`, which follow it, to a register.
    fn save_address(
        &self,
        register: ArchitecturalRegister,
        rest: &[Idiom],
    ) -> Result<Option<Idiom>, String> {
        let machine = self.context.machine;
        let sizes = rest.iter().map(|idiom| &self.facts[idiom.form]);
        let rest: i64 = sizes.map(|f| f.size_with_slots(self.slot_size())).sum();
        let mut sizes: Vec<_> = self.facts.iter().map(|f| i64::from(f.model.size)).collect();
        sizes.sort_unstable();
        sizes.dedup();
        for size in sizes {
            let distance = size + rest;
            let tried = Values {
                registers: Some(&[register, machine.isa.pc]),
                numbers: &[distance - i64::from(machine.pc_read_offset)],
            };
            let suitable =
                |model: &InstructionModel| i64::from(model.size) == size && model.memory.is_empty();
            let found = self.step(tried, suitable, |form| {
                let address = offset(form.own_address(), distance);
                let write = Effect::write_register(number(register), address);
                Ok(Some((vec![write], ())))
            })?;
            if let Some((idiom, ())) = found {
                return Ok(Some(idiom));
            }
        }
        Ok(None)
    }

    /// The simplest suitable form that continues with the next instruction and
    /// has exactly the effects in `goal`.
    fn step<T>(
        &self,
        tried: Values,
        suitable: impl Fn(&InstructionModel) -> bool,
        goal: impl Fn(&Form) -> Result<Option<(Vec<Effect>, T)>, String>,
    ) -> Result<Option<(Idiom, T)>, String> {
        let forms = self.facts.iter().enumerate();
        let mut forms: Vec<_> = forms
            .filter(|(_, f)| f.model.transfer.is_none() && !f.form.syntax.form.side_effects)
            .filter(|(_, f)| suitable(&f.model))
            .collect();
        forms.sort_by_key(|(_, facts)| simplicity(facts));
        for (form, facts) in forms {
            for operands in candidates(&facts.form, None, tried) {
                if let Some(chosen) = choose(&facts.form, &operands)?
                    && let Some((goal, result)) = goal(&chosen)?
                    && chosen.equivalent(&chosen.effects, &[], &goal)?
                {
                    return Ok(Some((Idiom { form, operands }, result)));
                }
            }
        }
        Ok(None)
    }

    fn go_to(&self, target: Expr) -> Effect {
        Effect::write_register(number(self.context.machine.isa.pc), target)
    }

    /// Whether the form has exactly the effects in `goal` if its own address
    /// and `target` are aligned.
    fn reaches(&self, form: &Form, target: Expr, goal: &[Effect]) -> Result<bool, String> {
        let premises = [form.own_address(), target].map(|a| aligned(self.context, a));
        form.equivalent(&form.effects, &premises, goal)
    }

    /// The effects that store the return address. `None` if this form moves the
    /// stack pointer in a way that no call may.
    fn store_link(
        &self,
        form: &Form,
        entry: Entry,
        address: Expr,
    ) -> Result<Option<(Vec<Effect>, Entry)>, String> {
        match entry {
            Entry::None => Ok(Some((vec![], entry))),
            Entry::Register => {
                let ReturnAddress::Register(link) = self.context.abi.registers.return_address
                else {
                    return Ok(None);
                };
                let write = Effect::write_register(number(link), address);
                Ok(Some((vec![write], entry)))
            }
            Entry::Stack {
                offset: slot,
                pushed,
            } => {
                let moved = self.stack_change(form)?;
                // The return address must not overwrite the caller's frame.
                let slot_end = moved + i64::from(slot) + 4;
                if moved > 0 || slot_end > 0 || pushed.is_some_and(|p| p != -moved) {
                    return Ok(None);
                }
                let mut goal = self.move_stack(moved);
                let slot_address = offset(self.stack_pointer(), moved + i64::from(slot));
                goal.push(Effect::write_memory(slot_address, address, 32));
                let entry = Entry::Stack {
                    offset: slot,
                    pushed: Some(-moved),
                };
                Ok(Some((goal, entry)))
            }
        }
    }

    fn stack_pointer(&self) -> Expr {
        self.context
            .read(number(self.context.machine.isa.sp.register), 32)
    }

    fn move_stack(&self, distance: i64) -> Vec<Effect> {
        if distance == 0 {
            return vec![];
        }
        let sp = number(self.context.machine.isa.sp.register);
        vec![Effect::write_register(
            sp,
            offset(self.stack_pointer(), distance),
        )]
    }

    /// How far the form moves the stack pointer in one state. Comparing it with
    /// the goal then proves the distance for all states.
    fn stack_change(&self, form: &Form) -> Result<i64, String> {
        let sp = number(self.context.machine.isa.sp.register);
        let sample = &form.samples[0];
        for (guard, register, value) in form.register_writes() {
            if *register == sp && self.context.evaluate(guard, sample)?.value == 1 {
                let before = self.context.evaluate(&self.stack_pointer(), sample)?.value as u32;
                let after = self.context.evaluate(value, sample)?.value as u32;
                return Ok((after.wrapping_sub(before) as i32).into());
            }
        }
        Ok(0)
    }

    fn ret(&self, entry: Entry) -> Result<Option<Idiom>, String> {
        let (target, slot, popped) = match (entry, self.context.abi.registers.return_address) {
            (
                Entry::Stack {
                    offset: slot,
                    pushed,
                },
                _,
            ) => {
                let address = offset(self.stack_pointer(), slot.into());
                let popped = pushed.expect("a call was found first");
                (read_memory(address, 32), i64::from(slot), popped)
            }
            (_, ReturnAddress::Register(link)) => (self.context.read(number(link), 32), 0, 0),
            (_, ReturnAddress::Stack { .. }) => return Ok(None),
        };
        let goal = [self.move_stack(popped), vec![self.go_to(target.clone())]].concat();
        let machine = self.context.machine;
        // A load can name the PC as its destination. The model has no delay
        // slots for that.
        let can_load_pc = |facts: &Facts| {
            let mut operands = facts.model.operands.iter();
            machine.delay_slots == 0
                && operands.any(|operand| {
                    let mut registers = operand.registers.iter();
                    operand.access.write != Write::Never
                        && registers.any(|(_, r)| *r == machine.isa.pc)
                })
        };
        let forms = self.facts.iter().enumerate();
        let mut forms: Vec<_> = forms
            .filter(|(_, f)| !f.form.syntax.form.side_effects)
            .filter(|(_, f)| f.model.transfer.is_some() || can_load_pc(f))
            .collect();
        forms.sort_by_key(|(_, facts)| (facts.model.transfer.is_none(), simplicity(facts)));
        for (form, facts) in forms {
            let memory = &facts.model.memory;
            let to_slot = |access: Option<&MemoryModel>| {
                let address = access.and_then(|access| access.address.as_ref());
                slot - address.map_or(0, |a| a.constant)
            };
            let cancel = match facts.model.transfer.as_ref().map(|t| &t.target) {
                Some(Destination::Label(_) | Destination::Absolute(_) | Destination::Other) => {
                    continue;
                }
                Some(Destination::Register(address)) => -address.constant,
                Some(Destination::Memory(index)) => to_slot(memory.get(*index)),
                None => to_slot(memory.first()),
            };
            let tried = Values {
                numbers: &[cancel, popped, -popped],
                ..Values::default()
            };
            for operands in candidates(&facts.form, None, tried) {
                if let Some(chosen) = choose(&facts.form, &operands)?
                    && self.reaches(&chosen, target.clone(), &goal)?
                {
                    return Ok(Some(Idiom { form, operands }));
                }
            }
        }
        Ok(None)
    }
}
