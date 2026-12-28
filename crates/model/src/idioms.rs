//! Searches for instructions with fixed roles. Each candidate is compared with
//! the effects that its role requires, for all states.
use std::cmp::Reverse;

use isa_abi::registers::{Preservation, ReturnAddress};
use isa_spec::{
    instruction_semantics::{Effect, Expr, add, read_memory},
    syntax::{AliasOperand, OperandKind, ResolvedSyntax},
};

use crate::{
    Address, Base, Destination, Idiom, IdiomOperand, Idioms, MemoryModel, Write,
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
            let operands = candidates(&f.form, None, 0);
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
fn candidates(form: &Form, argument: Option<usize>, cancel: i64) -> Vec<Vec<IdiomOperand>> {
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
                let value = |register| named.iter().find(|(_, r)| *r == register);
                let free = free.iter().find_map(|&register| value(register));
                let zero = registers.zero.and_then(value);
                let fixed = [link, Some(isa.sp.register), Some(isa.pc)];
                let fixed = fixed.into_iter().flatten().filter_map(value);
                let named = zero.into_iter().chain(free).chain(fixed);
                named.map(|(value, _)| *value).collect()
            }
            OperandKind::Names(names) => names.iter().map(|(value, _)| (*value).into()).collect(),
            OperandKind::RegisterList => {
                let mut bits = form.registers[index].iter();
                let pc = bits.find(|(_, register)| *register == isa.pc);
                pc.map(|(bit, _)| 1 << bit).into_iter().collect()
            }
            _ => vec![0, cancel, 1, -1],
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
        let call = self.find(Self::label, entry)?;
        let (call, entry) = call.ok_or_else(|| {
            missing("calls a label and stores the return address where the ABI expects it")
        })?;
        Ok(Idioms {
            jump: jump.ok_or_else(|| missing("jumps to a label"))?.0,
            jump_register: jump_register
                .ok_or_else(|| missing("jumps to the address in a register"))?
                .0,
            call,
            call_register: self.find(Self::base, entry)?.map(|(idiom, _)| idiom),
            ret: self
                .ret(entry)?
                .ok_or_else(|| missing("returns to the address that a call stores"))?,
            nop: self.nop,
        })
    }

    fn label(facts: &Facts) -> Option<Argument> {
        match facts.model.transfer.as_ref()?.target {
            Destination::Label(index) => Some(Argument {
                index,
                target: label,
                cancel: 0,
            }),
            _ => None,
        }
    }

    fn base(facts: &Facts) -> Option<Argument> {
        match facts.model.transfer.as_ref()?.target {
            Destination::Register(Address {
                base: Base::Operand(index),
                constant,
                ..
            }) => Some(Argument {
                index,
                target: register,
                cancel: -constant,
            }),
            _ => None,
        }
    }

    /// The first idiom that goes to its argument and stores the return address
    /// as `entry` asks. Forms with the widest argument are tried first, so
    /// that a jump has the longest range, and then the simplest.
    fn find(
        &self,
        argument: fn(&Facts) -> Option<Argument>,
        entry: Entry,
    ) -> Result<Option<(Idiom, Entry)>, String> {
        let forms = self.facts.iter().enumerate();
        let mut forms: Vec<_> = forms
            .filter(|(_, facts)| !facts.form.syntax.form.side_effects)
            .filter_map(|(i, facts)| Some((i, facts, argument(facts)?)))
            .collect();
        forms.sort_by_key(|(_, facts, argument)| {
            let operand = facts.form.operand(argument.index);
            let reach = operand.bits.len() + usize::from(operand.operand.low_zeros);
            (Reverse(reach), simplicity(facts))
        });
        for (form, facts, argument) in forms {
            for operands in candidates(&facts.form, Some(argument.index), argument.cancel) {
                let Some(chosen) = choose(&facts.form, &operands)? else {
                    continue;
                };
                let target = (argument.target)(&chosen, argument.index);
                let Some((mut goal, entry)) = self.store_link(facts, &chosen, entry)? else {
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
        facts: &Facts,
        form: &Form,
        entry: Entry,
    ) -> Result<Option<(Vec<Effect>, Entry)>, String> {
        let address = facts.return_address(self.facts[self.nop.form].model.size);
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
        let (target, goal, slot): (_, _, i64) =
            match (entry, self.context.abi.registers.return_address) {
                (
                    Entry::Stack {
                        offset: slot,
                        pushed,
                    },
                    _,
                ) => {
                    let address = offset(self.stack_pointer(), slot.into());
                    let pushed = pushed.expect("a call was found first");
                    (
                        read_memory(address, 32),
                        self.move_stack(pushed),
                        slot.into(),
                    )
                }
                (_, ReturnAddress::Register(link)) => {
                    (self.context.read(number(link), 32), vec![], 0)
                }
                (_, ReturnAddress::Stack { .. }) => return Ok(None),
            };
        let goal = [goal, vec![self.go_to(target.clone())]].concat();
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
                Some(Destination::Label(_) | Destination::Other) => continue,
                Some(Destination::Register(address)) => -address.constant,
                Some(Destination::Memory(index)) => to_slot(memory.get(*index)),
                None => to_slot(memory.first()),
            };
            for operands in candidates(&facts.form, None, cancel) {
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
