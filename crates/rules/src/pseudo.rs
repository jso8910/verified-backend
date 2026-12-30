//! The pseudo-instruction of a rule whose instructions must stay together until
//! LLVM has chosen all registers. The generator describes it to LLVM, and the work
//! list follows what the compiler does with it.
use std::collections::BTreeMap;

use isa_spec::isa_specification::ArchitecturalRegister;
use model::TargetModel;

use crate::{
    Node, Operand, Place, RESULT, Rule, Slots,
    registers::{Overlap, Registers, no_register},
};

pub struct Pseudo {
    /// The operand of each slot. The outputs come first, then the registers of the
    /// pattern. Slots can share an output.
    pub operands: Vec<usize>,
    /// `$dst` if there is one, then the values in between.
    pub outs: Vec<PseudoOut>,
    /// The registers that each register of the pattern can be, in the ABI's order.
    pub classes: Vec<Vec<ArchitecturalRegister>>,
    /// What must not share a register, besides what [`Registers`] says, because LLVM
    /// is told so.
    pub overlaps: Vec<Overlap>,
}

pub struct PseudoOut {
    pub name: String,
    pub candidates: Vec<ArchitecturalRegister>,
    /// The pattern register whose register the output takes over.
    pub tied_to: Option<usize>,
    /// Whether it needs another register than all other pattern registers.
    pub is_early_clobber: bool,
}

impl Pseudo {
    /// None if the instructions of the rule need not stay together. Fails if no
    /// register can hold some value.
    pub fn new(
        model: &TargetModel,
        rule: &Rule,
        slots: &Slots,
        regs: &Registers,
    ) -> Result<Option<Self>, String> {
        rule.is_pseudo(model)
            .then(|| Self::analyze(model, rule, slots, regs))
            .transpose()
    }

    /// How many registers LLVM reserves for it besides those of the pattern and of the
    /// result, without fixed ones.
    pub fn additional(&self) -> usize {
        self.outs.iter().filter(|out| out.name != RESULT).count()
    }

    fn analyze(
        model: &TargetModel,
        rule: &Rule,
        slots: &Slots,
        regs: &Registers,
    ) -> Result<Self, String> {
        let mut class_map: BTreeMap<&str, Vec<ArchitecturalRegister>> = regs
            .classes()
            .map(|(name, cands)| (name, cands.to_vec()))
            .collect();
        // LLVM only knows that the whole pseudo-instruction changes a fixed register, and
        // that this may happen after all operands are read. But if an instruction replaces
        // a value there, that value is copied to it before the instruction reads the others.
        for overlap in regs.overlaps() {
            if let (Place::Fixed(register), Place::Virtual(name)) =
                (&overlap.written, &overlap.other)
            {
                let class = class_map.get_mut(name.as_str());
                let class = class.expect("every value has a class");
                class.retain(|other| other != register);
                if class.is_empty() {
                    return Err(no_register(name));
                }
            }
        }

        let mut overlaps = vec![];
        let mut outs = vec![];
        let first_temp_slot = slots.inputs + usize::from(slots.result.is_some());
        let slot = |name: &String| slots.index(name);
        let distinct = regs.distinct().iter().map(|pair| pair.each_ref().map(slot));
        let distinct: Vec<[usize; 2]> = distinct.collect();

        let num_steps = rule.steps().len() as isize;
        let mut def_step = vec![-1isize; slots.names.len()];
        let mut last_use = vec![-1isize; slots.names.len()];
        let mut tied_from: Vec<Option<usize>> = vec![None; slots.names.len()];

        for (step_idx, step) in rule.steps().iter().enumerate() {
            let s = step_idx as isize;
            for operand in &step.operands {
                let Operand::Register { input, output } = operand else {
                    continue;
                };
                if let Some(Place::Virtual(name)) = input {
                    let idx = slots.index(name);
                    last_use[idx] = s;
                }
                if let Some(Place::Virtual(name)) = output {
                    let idx = slots.index(name);
                    def_step[idx] = s;
                    if last_use[idx] < s {
                        last_use[idx] = s;
                    }
                    if let Some(Place::Virtual(old)) = input {
                        tied_from[idx] = Some(slots.index(old));
                    }
                }
            }
        }
        if let Some(res) = slots.result {
            last_use[res] = num_steps;
        }

        // Group non-input slots (`$dst` and temporaries) so a temporary
        // tied to an output (`$t -> $out`) whose last use is that step
        // shares the output's physical register, avoiding an extra copy.
        let num_non_inputs = slots.names.len() - slots.inputs;
        let mut group_of: Vec<usize> = (0..slots.names.len()).collect();
        let mut group_cands: Vec<Vec<ArchitecturalRegister>> = slots
            .names
            .iter()
            .map(|name| class_map[name.as_str()].clone())
            .collect();
        let mut group_first_def = def_step.clone();
        let mut group_replaces_input: Vec<Option<usize>> = vec![None; slots.names.len()];
        for idx in slots.inputs..slots.names.len() {
            if let Some(old) = tied_from[idx]
                && old < slots.inputs
            {
                group_replaces_input[idx] = Some(old);
            }
        }

        // Process definitions in step order so multi-hop chains merge cleanly.
        let mut order: Vec<usize> = (slots.inputs..slots.names.len()).collect();
        order.sort_by_key(|&idx| (def_step[idx], idx));
        for idx in order {
            let Some(old) = tied_from[idx] else {
                continue;
            };
            if old < slots.inputs || last_use[old] != def_step[idx] {
                continue;
            }
            let old_rep = group_of[old];
            // Another result of this instruction may have replaced `old`, or
            // a value of the group must differ from this one.
            let mut others = (0..slots.names.len()).filter(|&other| group_of[other] == old_rep);
            let conflicts = others.any(|other| {
                def_step[other] == def_step[idx]
                    || distinct.contains(&[idx, other])
                    || distinct.contains(&[other, idx])
            });
            if conflicts {
                continue;
            }
            let merged: Vec<ArchitecturalRegister> = group_cands[old_rep]
                .iter()
                .copied()
                .filter(|r| group_cands[idx].contains(r))
                .collect();
            if merged.is_empty() {
                continue;
            }
            // Keep `$dst` as representative if either side is `$dst`.
            let keep = if Some(idx) == slots.result {
                idx
            } else {
                old_rep
            };
            let drop = if keep == idx { old_rep } else { idx };
            for rep in &mut group_of {
                if *rep == drop {
                    *rep = keep;
                }
            }
            group_cands[keep] = merged;
            group_first_def[keep] = group_first_def[keep].min(group_first_def[drop]);
            if group_replaces_input[keep].is_none() {
                group_replaces_input[keep] = group_replaces_input[drop];
            }
        }

        // Assign pseudo output operand indices: `$dst` first (if any), then
        // remaining distinct temporary groups in slot order.
        let mut out_reps = vec![];
        if let Some(res) = slots.result {
            out_reps.push(group_of[res]);
        }
        for &rep in &group_of[first_temp_slot..] {
            if !out_reps.contains(&rep) {
                out_reps.push(rep);
            }
        }
        debug_assert!(out_reps.len() <= num_non_inputs);

        let slot_of = |place: &Place| match place {
            Place::Virtual(name) => Some(slots.index(name)),
            Place::Fixed(_) => None,
        };
        let mut fixed = rule.sequence(model).uses;
        rule.pattern.visit(&mut |node| {
            if let Node::Fixed(register) = node
                && !fixed.contains(register)
            {
                fixed.push(*register);
            }
        });
        let mut temp_num = 0usize;
        let mut tied_inputs = vec![false; slots.inputs];
        for &rep in &out_reps {
            let is_result = Some(rep) == slots.result;
            let name = if is_result {
                "dst".into()
            } else {
                let n = format!("t{temp_num}");
                temp_num += 1;
                n
            };
            let is_ours = |slot: usize| group_of[slot] == rep;
            let must_differ = |input: usize| {
                distinct
                    .iter()
                    .any(|pair| pair.contains(&input) && pair.iter().any(|s| is_ours(*s)))
            };
            let tied_to = group_replaces_input[rep].filter(|&k| {
                last_use[k] <= group_first_def[rep] && !tied_inputs[k] && !must_differ(k)
            });
            if let Some(k) = tied_to {
                tied_inputs[k] = true;
            }
            // LLVM gives tied operands one register, and other operands of
            // the instruction another one. So a copy does no harm then.
            // A register that LLVM does not allocate, such as the stack pointer, is only
            // chosen by `Rules.cpp`, which checks `overlaps`.
            let is_overwritten = |overlap: &Overlap| {
                let is_read = match &overlap.other {
                    Place::Virtual(_) => slot_of(&overlap.other) < Some(slots.inputs),
                    Place::Fixed(register) => model.is_allocatable(*register),
                };
                slot_of(&overlap.written).is_some_and(is_ours)
                    && is_read
                    && (overlap.copied.is_none() || tied_to.is_none())
            };
            let is_early_clobber = !is_result
                || (0..slots.inputs).any(must_differ)
                || regs.overlaps().iter().any(is_overwritten);

            // Code that inserts the pseudo-instruction after register
            // allocation must keep what LLVM's allocator would. Outputs have
            // a register each, and a tied operand is copied to its output
            // before the first instruction.
            let place = |slot: usize| Place::Virtual(slots.names[slot].clone());
            let copied = tied_to.filter(|_| !is_early_clobber).map(place);
            let mut keep_apart = |other: Place, copied: &Option<Place>| {
                overlaps.push(Overlap {
                    written: place(rep),
                    other,
                    copied: copied.clone(),
                    is_replaced: false,
                });
            };
            for slot in (0..slots.names.len()).filter(|&slot| !is_ours(slot)) {
                if slot >= slots.inputs {
                    keep_apart(place(slot), &None);
                } else if Some(slot) != tied_to && (is_early_clobber || tied_to.is_some()) {
                    keep_apart(place(slot), &copied);
                }
            }
            // The copy destroys a fixed register for all instructions that read its value
            // from before the rule, also if the pattern does not name it.
            if let Some(tied_place) = tied_to.map(place) {
                for register in &fixed {
                    keep_apart(Place::Fixed(*register), &Some(tied_place.clone()));
                }
            }
            outs.push(PseudoOut {
                name,
                candidates: group_cands[rep].clone(),
                tied_to,
                is_early_clobber,
            });
        }
        // A shared operand keeps every value that it has.
        debug_assert!(overlaps.iter().all(|overlap| {
            let [written, other] = [&overlap.written, &overlap.other].map(slot_of);
            written.is_none() || other.is_none() || {
                let [written, other] = [written, other].map(|slot| group_of[slot.unwrap()]);
                written != other
            }
        }));

        let operand_of = |slot: usize| {
            let out = out_reps.iter().position(|rep| *rep == group_of[slot]);
            out.unwrap_or(outs.len() + slot)
        };
        let inputs = slots.names[..slots.inputs].iter();
        Ok(Self {
            operands: (0..slots.names.len()).map(operand_of).collect(),
            classes: inputs
                .map(|name| class_map[name.as_str()].clone())
                .collect(),
            outs,
            overlaps,
        })
    }
}
