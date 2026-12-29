//! Writes the instruction selection rules as tables for `Rules.cpp`, and a
//! pseudo-instruction for each rule whose instructions must stay together.
//!
//! Without rules the tables are empty, and selecting an instruction fails.
use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashSet},
};

use ::rules::{
    Action, Node, Operand, Place, PoolValue, RESULT, Rule, RuleSet,
    number::{Constants, Number, NumberOperator},
    operation::{Binary, OPERATIONS, Operation},
    register_name,
    registers::{Overlap, Registers},
};
use isa_spec::isa_specification::ArchitecturalRegister;
use model::TargetModel;

use crate::{
    Files,
    arrays::Arrays,
    description::{Classes, constraint_list, early_clobber, let_in},
    forms, names,
    sequence::Sequence,
    template::template,
};

/// Stands for a register that a rule does not have, as in `Rules.h`.
const NO_SLOT: u8 = 0xff;

/// Writes `Rules.td`, and adds the register classes it needs to `classes`.
pub(crate) fn emit_td(
    model: &TargetModel,
    rule_set: Option<&RuleSet>,
    classes: &mut Classes,
    files: &mut Files,
) -> Result<(), String> {
    let mut text =
        String::from("// Rules whose instructions pass a value in a fixed register or in flags.\n");
    let mut seen = HashSet::new();
    let rules = rule_set.map_or(&[][..], |set| &set.rules);
    let copying = Copying::all(model, rules)?;
    for rule in rule_set.iter().flat_map(|set| &set.rules) {
        let in_rule = |error| format!("rule `{}`: {error}", rule.name);
        let layout = RuleLayout::analyze(model, rule).map_err(in_rule)?;
        if !layout.needs_pseudo {
            continue;
        }
        check_copies(model, &copying, rule, &layout).map_err(in_rule)?;
        let opcode = names::pseudo(&rule.name);
        if !seen.insert(opcode.clone()) {
            return Err(in_rule(format!("another rule is also named {opcode}")));
        }
        text.push('\n');
        text += &emit_rule_pseudo(model, rule, &layout, &opcode, classes).map_err(in_rule)?;
    }
    files.insert("Rules.td".into(), text);
    Ok(())
}

/// Writes `Rules.h`, `Rules.cpp` and `Rules.inc`.
pub fn emit(
    model: &TargetModel,
    rule_set: Option<&RuleSet>,
    files: &mut Files,
) -> Result<(), String> {
    let id = ("ID", &*model.names.id);
    let operations = OPERATIONS.map(|(_, operation, _)| operation_name(operation));
    template!("Rules.h").fill(files, &[id, ("OPERATIONS", &operations.join(", "))]);
    template!("Rules.cpp").fill(files, &[id, ("NAME", &model.names.triple)]);
    files.insert("Rules.inc".into(), emit_inc(model, rule_set)?);
    Ok(())
}

/// Slot assignments, lifetimes, and pseudo coalescing shared by `Rules.td` and
/// `Rules.inc`.
struct RuleLayout {
    pattern_regs: Vec<String>,
    constants: Vec<String>,
    symbols: Vec<String>,
    labels: Vec<String>,
    /// Virtual slot for `$dst`, or `None` when the rule writes a fixed register
    /// or has no value.
    result_slot: Option<usize>,
    /// Virtual slot names in order: pattern regs, optional `$dst`, temporaries.
    slots: Vec<String>,
    /// True if steps pass a value in a fixed register or flags between steps, or
    /// if the rule is a branch. Later passes reverse and move whole branches.
    needs_pseudo: bool,
    /// For pseudo rules: maps each slot in `slots` to its operand index on the
    /// pseudo-instruction (outs first, then ins).
    slot_to_pseudo_op: Vec<u8>,
    /// For pseudo rules: details of each output operand (`$dst` if present,
    /// followed by un-coalesced temporaries).
    pseudo_outs: Vec<PseudoOut>,
    /// Candidate registers for each pattern register, in ABI order.
    pattern_reg_classes: Vec<Vec<ArchitecturalRegister>>,
    /// What must not share a register: what the instructions need, and what LLVM
    /// is told about the pseudo-instruction.
    overlaps: Vec<Overlap>,
    /// [`Rule::moves_sp`], which every rule needs here.
    moves_sp: bool,
}

struct PseudoOut {
    name: String,
    candidates: Vec<ArchitecturalRegister>,
    /// The pattern register whose register the output takes over.
    tied_to: Option<usize>,
    /// Whether it needs another register than all other pattern registers.
    is_early_clobber: bool,
}

impl RuleLayout {
    fn analyze(model: &TargetModel, rule: &Rule) -> Result<Self, String> {
        let mut pattern_regs = vec![];
        let mut constants = vec![];
        let mut symbols = vec![];
        let mut labels = vec![];
        rule.pattern.visit(&mut |node| match node {
            Node::Register(name) => {
                if !pattern_regs.contains(name) {
                    pattern_regs.push(name.clone());
                }
            }
            Node::Constant(name) => constants.push(name.clone()),
            Node::Symbol(name) => symbols.push(name.clone()),
            Node::Label(name) => labels.push(name.clone()),
            Node::Operation(..) | Node::Fixed(_) | Node::Number(_) => {}
        });

        let Node::Operation(root_op, _) = rule.pattern else {
            return Err("a pattern must be an operation".into());
        };
        let mut slots = pattern_regs.clone();
        let result_slot = if root_op.has_value() && rule.into.is_none() {
            let idx = slots.len();
            slots.push(RESULT.into());
            Some(idx)
        } else {
            None
        };
        let first_temp_slot = slots.len();
        for step in rule.steps() {
            for operand in &step.operands {
                if let Operand::Register {
                    output: Some(Place::Virtual(name)),
                    ..
                } = operand
                    && !slots.contains(name)
                {
                    slots.push(name.clone());
                }
            }
        }
        if slots.len() >= usize::from(NO_SLOT) {
            return Err("rule uses too many virtual register slots".into());
        }

        let needs_pseudo = root_op == Operation::Branch || sequence(model, rule).passes_value;
        let mut slot_to_pseudo_op = vec![];
        let mut pseudo_outs = vec![];
        let mut pattern_reg_classes = vec![];
        let missing = "the prover has not said whether its result can be the stack pointer";
        let moves_sp = rule.moves_sp.ok_or(missing)?;
        let regs = Registers::new(model, rule)?;
        let mut overlaps = regs.overlaps().to_vec();

        if needs_pseudo {
            let class_map: BTreeMap<&str, Vec<ArchitecturalRegister>> = regs
                .classes()
                .map(|(name, cands)| (name, cands.to_vec()))
                .collect();
            for name in &pattern_regs {
                pattern_reg_classes.push(class_map[name.as_str()].clone());
            }

            let slot = |name: &String| slot_index(&slots, name);
            let distinct = regs.distinct().iter().map(|pair| pair.each_ref().map(slot));
            let distinct: Vec<[usize; 2]> = distinct.collect();

            let num_steps = rule.steps().len() as isize;
            let mut def_step = vec![-1isize; slots.len()];
            let mut last_use = vec![-1isize; slots.len()];
            let mut tied_from: Vec<Option<usize>> = vec![None; slots.len()];

            for (step_idx, step) in rule.steps().iter().enumerate() {
                let s = step_idx as isize;
                for operand in &step.operands {
                    let Operand::Register { input, output } = operand else {
                        continue;
                    };
                    if let Some(Place::Virtual(name)) = input {
                        let idx = slot_index(&slots, name);
                        last_use[idx] = s;
                    }
                    if let Some(Place::Virtual(name)) = output {
                        let idx = slot_index(&slots, name);
                        def_step[idx] = s;
                        if last_use[idx] < s {
                            last_use[idx] = s;
                        }
                        if let Some(Place::Virtual(old)) = input {
                            tied_from[idx] = Some(slot_index(&slots, old));
                        }
                    }
                }
            }
            if let Some(res) = result_slot {
                last_use[res] = num_steps;
            }

            // Group non-input slots (`$dst` and temporaries) so a temporary
            // tied to an output (`$t -> $out`) whose last use is that step
            // shares the output's physical register, avoiding an extra copy.
            let num_non_inputs = slots.len() - pattern_regs.len();
            let mut group_of: Vec<usize> = (0..slots.len()).collect();
            let mut group_cands: Vec<Vec<ArchitecturalRegister>> = slots
                .iter()
                .map(|name| class_map[name.as_str()].clone())
                .collect();
            let mut group_first_def = def_step.clone();
            let mut group_replaces_input: Vec<Option<usize>> = vec![None; slots.len()];
            for idx in pattern_regs.len()..slots.len() {
                if let Some(old) = tied_from[idx]
                    && old < pattern_regs.len()
                {
                    group_replaces_input[idx] = Some(old);
                }
            }

            // Process definitions in step order so multi-hop chains merge cleanly.
            let mut order: Vec<usize> = (pattern_regs.len()..slots.len()).collect();
            order.sort_by_key(|&idx| (def_step[idx], idx));
            for idx in order {
                let Some(old) = tied_from[idx] else {
                    continue;
                };
                if old < pattern_regs.len() || last_use[old] != def_step[idx] {
                    continue;
                }
                let old_rep = group_of[old];
                // Another result of this instruction may have replaced `old`, or
                // a value of the group must differ from this one.
                let mut others = (0..slots.len()).filter(|&other| group_of[other] == old_rep);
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
                let keep = if Some(idx) == result_slot {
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
            if let Some(res) = result_slot {
                out_reps.push(group_of[res]);
            }
            for &rep in &group_of[first_temp_slot..] {
                if !out_reps.contains(&rep) {
                    out_reps.push(rep);
                }
            }
            debug_assert!(out_reps.len() <= num_non_inputs);

            let slot_of = |place: &Place| match place {
                Place::Virtual(name) => Some(slot_index(&slots, name)),
                Place::Fixed(_) => None,
            };
            let mut temp_num = 0usize;
            let mut tied_inputs = vec![false; pattern_regs.len()];
            for &rep in &out_reps {
                let is_result = Some(rep) == result_slot;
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
                let is_overwritten = |overlap: &Overlap| {
                    let is_read = match &overlap.other {
                        Place::Virtual(_) => slot_of(&overlap.other) < Some(pattern_regs.len()),
                        Place::Fixed(register) => model.is_allocatable(*register),
                    };
                    slot_of(&overlap.written).is_some_and(is_ours)
                        && is_read
                        && (overlap.copied.is_none() || tied_to.is_none())
                };
                let is_early_clobber = !is_result
                    || (0..pattern_regs.len()).any(must_differ)
                    || regs.overlaps().iter().any(is_overwritten);

                // Code that inserts the pseudo-instruction after register
                // allocation must keep what LLVM's allocator would. Outputs have
                // a register each, and a tied operand is copied to its output
                // before the first instruction.
                let place = |slot: usize| Place::Virtual(slots[slot].clone());
                let copied = tied_to.filter(|_| !is_early_clobber).map(place);
                let mut keep_apart = |other: Place, copied: &Option<Place>| {
                    overlaps.push(Overlap {
                        written: place(rep),
                        other,
                        copied: copied.clone(),
                        is_replaced: false,
                    });
                };
                for slot in (0..slots.len()).filter(|&slot| !is_ours(slot)) {
                    if slot >= pattern_regs.len() {
                        keep_apart(place(slot), &None);
                    } else if Some(slot) != tied_to && (is_early_clobber || tied_to.is_some()) {
                        keep_apart(place(slot), &copied);
                    }
                }
                let tied_place = tied_to.map(place);
                rule.pattern.visit(&mut |node| {
                    if let Node::Fixed(register) = node
                        && tied_place.is_some()
                    {
                        keep_apart(Place::Fixed(*register), &tied_place);
                    }
                });
                pseudo_outs.push(PseudoOut {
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

            let num_outs = pseudo_outs.len();
            slot_to_pseudo_op = vec![NO_SLOT; slots.len()];
            for (i, operand) in slot_to_pseudo_op[..pattern_regs.len()]
                .iter_mut()
                .enumerate()
            {
                *operand = u8::try_from(num_outs + i).expect("checked slot count");
            }
            for idx in pattern_regs.len()..slots.len() {
                let rep = group_of[idx];
                let out_idx = out_reps
                    .iter()
                    .position(|&r| r == rep)
                    .expect("every non-input belongs to an output group");
                slot_to_pseudo_op[idx] = u8::try_from(out_idx).expect("checked slot count");
            }
        }

        Ok(Self {
            pattern_regs,
            constants,
            symbols,
            labels,
            result_slot,
            slots,
            needs_pseudo,
            slot_to_pseudo_op,
            pseudo_outs,
            pattern_reg_classes,
            overlaps,
            moves_sp,
        })
    }

    fn slot(&self, name: &str) -> usize {
        slot_index(&self.slots, name)
    }

    fn const_slot(&self, name: &str) -> usize {
        self.constants
            .iter()
            .position(|c| c == name)
            .expect("rule constants are checked")
    }

    fn symbol_slot(&self, name: &str) -> usize {
        self.symbols
            .iter()
            .position(|s| s == name)
            .expect("rule symbols are checked")
    }

    fn label_slot(&self, name: &str) -> usize {
        self.labels
            .iter()
            .position(|l| l == name)
            .expect("rule labels are checked")
    }
}

/// A rule that can copy one register to another without a third one.
struct Copying {
    from: Vec<ArchitecturalRegister>,
    to: Vec<ArchitecturalRegister>,
    /// Whether it changes nothing else.
    keeps_others: bool,
}

impl Copying {
    fn all(model: &TargetModel, rules: &[Rule]) -> Result<Vec<Self>, String> {
        let copying = rules.iter().map(|rule| Self::new(model, rule));
        Ok(copying
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .flatten()
            .collect())
    }

    /// As in `RuleSelector::select`, which also tries to add 0.
    fn new(model: &TargetModel, rule: &Rule) -> Result<Option<Self>, String> {
        let from = match &rule.pattern {
            Node::Operation(Operation::Copy, operands) => &operands[0],
            Node::Operation(Operation::Binary(Binary::Add), operands) => {
                let constants = match &operands[1] {
                    Node::Constant(name) => Constants::from([(name.clone(), 0)]),
                    Node::Number(number) if number.evaluate(&Constants::new())? == 0 => {
                        Constants::new()
                    }
                    _ => return Ok(None),
                };
                if !rule.applies(model, &constants)? {
                    return Ok(None);
                }
                &operands[0]
            }
            _ => return Ok(None),
        };
        let sequence = sequence(model, rule);
        // An operand that is changed in another register needs a copy itself.
        let mut operands = rule.steps().iter().flat_map(|step| &step.operands);
        let needs_copy = operands.any(|operand| {
            matches!(operand, Operand::Register { input: Some(a), output: Some(b) } if a != b)
        });
        if matches!(rule.action, Action::Rewrite(_)) || sequence.passes_value || needs_copy {
            return Ok(None);
        }
        let registers = Registers::new(model, rule)?;
        let class = |name: &str| {
            let mut classes = registers.classes();
            classes
                .find(|(value, _)| *value == name)
                .map(|(_, class)| class.to_vec())
        };
        let from = match from {
            Node::Register(name) => (class(name), name.as_str()),
            Node::Fixed(register) => (Some(vec![*register]), RESULT),
            _ => return Ok(None),
        };
        let to = rule
            .into
            .map_or_else(|| class(RESULT), |register| Some(vec![register]));
        let mut names = registers.classes().map(|(name, _)| name);
        let is_alone = names.all(|name| [from.1, RESULT].contains(&name));
        Ok(match (from.0, to) {
            (Some(from), Some(to)) if is_alone => Some(Self {
                from,
                to,
                keeps_others: changes(&sequence, rule).next().is_none(),
            }),
            _ => None,
        })
    }
}

/// The fixed registers that a rule changes besides its result, such as flags.
fn changes<'r>(
    sequence: &'r Sequence,
    rule: &'r Rule,
) -> impl Iterator<Item = ArchitecturalRegister> + 'r {
    let defs = sequence.defs.iter().copied();
    defs.filter(|register| rule.into != Some(*register))
}

/// `RuleSelector::expand` copies the old value of an operand to its new register
/// if these are not the same one. Between the instructions of a rule, this must
/// not destroy a value in flags, so there must be a copy that changes nothing
/// else. The compiler never takes another one.
fn check_copies(
    model: &TargetModel,
    copying: &[Copying],
    rule: &Rule,
    layout: &RuleLayout,
) -> Result<(), String> {
    let operand = |place: &Place| match place {
        Place::Virtual(name) => Some(usize::from(layout.slot_to_pseudo_op[layout.slot(name)])),
        Place::Fixed(_) => None,
    };
    let outs = layout.pseudo_outs.len();
    let class = |place: &Place| match (operand(place), place) {
        (Some(index), _) if index < outs => layout.pseudo_outs[index].candidates.clone(),
        (Some(index), _) => layout.pattern_reg_classes[index - outs].clone(),
        (None, Place::Fixed(register)) => vec![*register],
        (None, Place::Virtual(_)) => unreachable!("every value is an operand"),
    };
    for (index, step) in rule.steps().iter().enumerate() {
        for changed in &step.operands {
            let Operand::Register {
                input: Some(old),
                output: Some(new),
            } = changed
            else {
                continue;
            };
            // LLVM puts operands in one register if they are the same or tied.
            let is_tied = operand(new).is_some_and(|new| {
                let tied = layout.pseudo_outs[new].tied_to;
                operand(old) == Some(new) || tied.is_some_and(|k| operand(old) == Some(outs + k))
            });
            if is_tied {
                continue;
            }
            for from in class(old) {
                let missing = class(new).into_iter().find(|to| {
                    from != *to
                        && !copying.iter().any(|copy| {
                            (index == 0 || copy.keeps_others)
                                && copy.from.contains(&from)
                                && copy.to.contains(to)
                        })
                });
                if let Some(to) = missing {
                    let name = |register| register_name(model, register);
                    let without = match index {
                        0 => "without another register",
                        _ => "without changing anything else, such as flags",
                    };
                    return Err(format!(
                        "`{}` changes a register that may have to be copied first, but no rule \
                         copies {} to {} {without}",
                        model.syntax.forms[step.form].form.name,
                        name(from),
                        name(to),
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Refuses rules that need others which are not there, for `vb check-rules`.
pub fn check(model: &TargetModel, set: &RuleSet) -> Result<(), String> {
    emit_td(
        model,
        Some(set),
        &mut Classes::new(model),
        &mut Files::new(),
    )
}

fn slot_index(slots: &[String], name: &str) -> usize {
    slots
        .iter()
        .position(|s| s == name)
        .expect("rule registers are checked")
}

/// What the rule's instructions do with the registers that it fixes.
fn sequence(model: &TargetModel, rule: &Rule) -> Sequence {
    let mut sequence = Sequence::default();
    for step in rule.steps() {
        let (mut reads, mut writes) = (vec![], vec![]);
        for operand in &step.operands {
            if let Operand::Register { input, output } = operand {
                for (place, registers) in [(input, &mut reads), (output, &mut writes)] {
                    if let Some(Place::Fixed(register)) = place {
                        registers.push(*register);
                    }
                }
            }
        }
        sequence.add(model, step.form, reads, writes);
    }
    sequence
}

fn emit_rule_pseudo(
    model: &TargetModel,
    rule: &Rule,
    layout: &RuleLayout,
    opcode: &str,
    classes: &mut Classes,
) -> Result<String, String> {
    let mut outs = vec![];
    let mut constraints = vec![];

    for out in &layout.pseudo_outs {
        let class = classes.name(out.candidates.clone());
        outs.push(format!("{class}:${}", out.name));

        if out.is_early_clobber {
            constraints.push(early_clobber(&out.name));
        }
        if let Some(k) = out.tied_to {
            constraints.push(format!("$r{k} = ${}", out.name));
        }
    }

    let mut ins = vec![];
    for (i, cands) in layout.pattern_reg_classes.iter().enumerate() {
        let class = classes.name(cands.clone());
        ins.push(format!("{class}:$r{i}"));
    }
    for i in 0..layout.constants.len() {
        ins.push(format!("i32imm:$c{i}"));
    }
    for i in 0..layout.symbols.len() {
        ins.push(format!("i32imm:$s{i}"));
    }
    for i in 0..layout.labels.len() {
        ins.push(format!("Label:$l{i}"));
    }

    let may_load = rule
        .steps()
        .iter()
        .any(|s| model.instructions[s.form].memory.iter().any(|m| !m.write));
    let may_store = rule
        .steps()
        .iter()
        .any(|s| model.instructions[s.form].memory.iter().any(|m| m.write));
    let last_transfer = rule
        .steps()
        .last()
        .and_then(|s| model.instructions[s.form].transfer.as_ref());
    let is_terminator = last_transfer.is_some();
    let is_branch = is_terminator;
    let is_barrier = last_transfer.is_some_and(|t| !t.conditional);

    // As for a single instruction.
    let has_other_effects = rule.steps().iter().any(|s| {
        !model::does_only_its_effects(model.syntax.forms[s.form].form, &model.instructions[s.form])
    });

    let flags = [
        ("hasSideEffects", has_other_effects),
        ("mayLoad", may_load),
        ("mayStore", may_store),
        ("isTerminator", is_terminator),
        ("isBranch", is_branch),
        ("isBarrier", is_barrier),
    ];
    let flags = flags.into_iter().filter(|(_, value)| *value);
    let properties = let_in(
        model,
        &sequence(model, rule),
        0,
        flags.map(|(name, _)| name),
    )?;

    let list = |marker: &str, items: &[String]| {
        format!("({marker} {})", items.join(", ")).replace(" )", ")")
    };
    let constraints = constraint_list(&constraints);
    Ok(format!(
        "{properties}def {opcode} : VBPseudo<{}, {}, {}{constraints}>;\n",
        rule.bytes(model),
        list("outs", &outs),
        list("ins", &ins),
    ))
}

/// Priority key: smaller sorts first (higher priority).
///
/// Orders by consumed IR nodes (operations plus matched constant, literal, and
/// symbol leaves outside `value`), then specificity (literals, fixed registers,
/// fixed result register, repeated registers), then `select` before `rewrite`,
/// then fewest bytes, then file order.
fn priority_key(model: &TargetModel, rule: &Rule) -> (Reverse<usize>, Reverse<usize>, bool, usize) {
    let mut pattern_size = 0usize;
    let mut specificity = usize::from(rule.into.is_some());
    let mut total_regs = 0usize;
    let mut unique_regs = HashSet::new();

    fn walk(
        node: &Node,
        under_value: bool,
        pattern_size: &mut usize,
        specificity: &mut usize,
        total_regs: &mut usize,
        unique_regs: &mut HashSet<String>,
    ) {
        match node {
            Node::Operation(op, children) => {
                *pattern_size += 1;
                let child_under_value = *op == Operation::Value;
                for child in children {
                    walk(
                        child,
                        child_under_value,
                        pattern_size,
                        specificity,
                        total_regs,
                        unique_regs,
                    );
                }
            }
            Node::Register(name) => {
                *total_regs += 1;
                unique_regs.insert(name.clone());
            }
            Node::Fixed(_) => {
                *specificity += 1;
            }
            Node::Constant(_) | Node::Symbol(_) => {
                if !under_value {
                    *pattern_size += 1;
                }
            }
            Node::Number(_) => {
                if !under_value {
                    *pattern_size += 1;
                }
                *specificity += 1;
            }
            Node::Label(_) => {}
        }
    }

    walk(
        &rule.pattern,
        false,
        &mut pattern_size,
        &mut specificity,
        &mut total_regs,
        &mut unique_regs,
    );
    specificity += total_regs - unique_regs.len();

    let is_rewrite = matches!(rule.action, Action::Rewrite(_));
    (
        Reverse(pattern_size),
        Reverse(specificity),
        is_rewrite,
        rule.bytes(model),
    )
}

fn emit_inc(model: &TargetModel, rule_set: Option<&RuleSet>) -> Result<String, String> {
    let mut arrays = Arrays::default();
    let mut rules: Vec<&Rule> = rule_set.iter().flat_map(|set| &set.rules).collect();
    rules.sort_by_cached_key(|rule| priority_key(model, rule));
    let mut rows = vec![];
    for rule in &rules {
        let row = emit_rule(model, rule, &mut arrays);
        rows.push(row.map_err(|error| format!("rule `{}`: {error}", rule.name))?);
    }
    let rows = arrays.add("Rule", rows);
    let warning = match rule_set {
        Some(_) => "// UNPROVED: nothing has proved these rules. Use them only in tests.\n\n",
        None => "",
    };

    // A rule for a comparison also serves the one with swapped operands.
    let swapped = |operation| match operation {
        Operation::Compare(comparison) => Operation::Compare(comparison.swapped()),
        _ => operation,
    };
    let (mut info, mut by_operation) = (vec![], vec![]);
    for (_, operation, _) in OPERATIONS {
        let opposite = match operation {
            Operation::Compare(comparison) => Operation::Compare(comparison.opposite()),
            _ => operation,
        };
        info.push(format!(
            "{{{}, {}, RuleOp::{}, RuleOp::{}}}",
            operation.commutes(),
            matches!(operation, Operation::Load { .. } | Operation::Store(_)),
            operation_name(swapped(operation)),
            operation_name(opposite),
        ));
        let serves = |rule: &Rule| match rule.pattern {
            Node::Operation(root, _) => root == operation || root == swapped(operation),
            _ => false,
        };
        let indexes = (0..rules.len()).filter(|&index| serves(rules[index]));
        by_operation.push(arrays.add("uint16_t", indexes.map(|index| index.to_string())));
    }
    let opcodes = OPERATIONS.iter().filter_map(|(_, operation, opcode)| {
        let name = operation_name(*operation);
        opcode.map(|opcode| format!("{{TargetOpcode::{opcode}, RuleOp::{name}}}"))
    });
    Ok(format!(
        "{warning}{}\n\
         constexpr RuleOpInfo OperationInfo[] = {{\n    {}}};\n\n\
         // LLVM's operations that are the same as one of the rules.\n\
         constexpr std::pair<unsigned, RuleOp> Opcodes[] = {{\n    {}}};\n\n\
         // The best rule is first.\n\
         constexpr ArrayRef<Rule> Rules = {rows};\n\
         constexpr ArrayRef<uint16_t> RulesByOperation[] = {{{}}};\n",
        arrays.definitions,
        info.join(",\n    "),
        opcodes.collect::<Vec<_>>().join(",\n    "),
        by_operation.join(", "),
    ))
}

fn emit_rule(model: &TargetModel, rule: &Rule, arrays: &mut Arrays) -> Result<String, String> {
    let layout = RuleLayout::analyze(model, rule)?;
    let pattern = emit_tree(model, &rule.pattern, &layout, arrays)?;
    let condition = match &rule.condition {
        Some(condition) => emit_expr(condition, &layout, arrays),
        None => "{}".into(),
    };
    let operators = forms::operators(model);
    let mut steps = vec![];
    for step in rule.steps() {
        let mut operands = vec![];
        for operand in &step.operands {
            operands.push(emit_step_operand(
                model, operand, &layout, &operators, arrays,
            )?);
        }
        let operands = arrays.add("StepOperand", operands);
        steps.push(format!("{{{}, {operands}}}", step.form));
    }
    let steps = arrays.add("RuleStep", steps);
    let replacement = match &rule.action {
        Action::Rewrite(node) => emit_tree(model, node, &layout, arrays)?,
        Action::Select(_) => "{}".into(),
    };
    let pseudo = match layout.needs_pseudo {
        true => names::pseudo(&rule.name),
        false => "0".into(),
    };
    let into = match rule.into {
        Some(register) => names::register_of(model, register)?,
        None => "0".into(),
    };
    let moves_sp = layout.moves_sp;
    let sequence = sequence(model, rule);
    let changed = changes(&sequence, rule).map(|register| names::register_of(model, register));
    let changed = arrays.add("MCPhysReg", changed.collect::<Result<Vec<_>, _>>()?);
    let pseudo_operands = layout.slot_to_pseudo_op.iter().map(ToString::to_string);
    let pseudo_operands = arrays.add("uint8_t", pseudo_operands);
    let mut overlaps = vec![];
    for overlap in &layout.overlaps {
        let places = [
            Some(&overlap.written),
            Some(&overlap.other),
            overlap.copied.as_ref(),
        ];
        let places = places.map(|place| emit_place(model, place, &layout));
        let places = places.into_iter().collect::<Result<Vec<_>, _>>()?;
        overlaps.push(format!("{{{}}}", places.join(", ")));
    }
    let overlaps = arrays.add("RuleOverlap", overlaps);
    Ok(format!(
        "{{{}, {pseudo}, {}, {moves_sp}, {into}, {changed}, {}, {}, {}, {}, {}, {}, \
         {pseudo_operands}, {overlaps}, {pattern}, {condition}, {steps}, {replacement}}}",
        names::string(&rule.name),
        matches!(rule.action, Action::Rewrite(_)),
        layout.pattern_regs.len(),
        layout.constants.len(),
        layout.symbols.len(),
        layout.labels.len(),
        layout.result_slot.unwrap_or(usize::from(NO_SLOT)),
        layout.slots.len(),
    ))
}

/// A `RulePlace`.
fn emit_place(
    model: &TargetModel,
    place: Option<&Place>,
    layout: &RuleLayout,
) -> Result<String, String> {
    Ok(match place {
        None => format!("{{false, {NO_SLOT}}}"),
        Some(Place::Virtual(name)) => format!("{{false, {}}}", layout.slot(name)),
        Some(Place::Fixed(register)) => {
            format!("{{true, {}}}", names::register_of(model, *register)?)
        }
    })
}

fn emit_step_operand(
    model: &TargetModel,
    operand: &Operand,
    layout: &RuleLayout,
    operators: &[&str],
    arrays: &mut Arrays,
) -> Result<String, String> {
    Ok(match operand {
        Operand::Register { input, output } => {
            let [input, output] =
                [input, output].map(|place| emit_place(model, place.as_ref(), layout));
            format!(
                "{{StepOperand::Register, 0, {}, {}, {{}}}}",
                input?, output?
            )
        }
        Operand::Number(expr) => {
            let ops = emit_expr(expr, layout, arrays);
            format!("{{StepOperand::Number, 0, {{false, 0}}, {{false, 0}}, {ops}}}")
        }
        Operand::Named(expr) => {
            let ops = emit_expr(expr, layout, arrays);
            format!("{{StepOperand::Named, 0, {{false, 0}}, {{false, 0}}, {ops}}}")
        }
        Operand::Symbol { operator, symbol } => {
            if layout.labels.contains(symbol) {
                let slot = layout.label_slot(symbol);
                format!("{{StepOperand::Label, 0, {{false, {slot}}}, {{false, 0}}, {{}}}}")
            } else {
                let slot = layout.symbol_slot(symbol);
                let specifier = match operator.as_deref() {
                    None => 0usize,
                    Some(op) => {
                        1 + operators
                            .iter()
                            .position(|&known| known == op)
                            .ok_or_else(|| format!("unknown relocation operator `{op}`"))?
                    }
                };
                format!(
                    "{{StepOperand::Symbol, {specifier}, {{false, {slot}}}, {{false, 0}}, {{}}}}"
                )
            }
        }
        Operand::Pool(PoolValue::Number(expr)) => {
            let ops = emit_expr(expr, layout, arrays);
            format!("{{StepOperand::PoolNumber, 0, {{false, 0}}, {{false, 0}}, {ops}}}")
        }
        Operand::Pool(PoolValue::Symbol(symbol)) => {
            let slot = layout.symbol_slot(symbol);
            format!("{{StepOperand::PoolSymbol, 0, {{false, {slot}}}, {{false, 0}}, {{}}}}")
        }
    })
}

fn emit_tree(
    model: &TargetModel,
    root: &Node,
    layout: &RuleLayout,
    arrays: &mut Arrays,
) -> Result<String, String> {
    let mut queue: Vec<&Node> = vec![root];
    let mut rows: Vec<String> = vec![];
    let mut head = 0usize;
    while head < queue.len() {
        let node = queue[head];
        head += 1;
        let row = match node {
            Node::Operation(op, children) => {
                let first_child = queue.len();
                for child in children {
                    queue.push(child);
                }
                format!(
                    "{{PatternNode::Operation, RuleOp::{}, {first_child}, {}, 0, 0, {{}}}}",
                    operation_name(*op),
                    children.len()
                )
            }
            Node::Register(name) => format!(
                "{{PatternNode::Register, RuleOp::Value, 0, 0, {}, 0, {{}}}}",
                layout.slot(name)
            ),
            Node::Fixed(reg) => format!(
                "{{PatternNode::Fixed, RuleOp::Value, 0, 0, {}, 0, {{}}}}",
                names::register_of(model, *reg)?
            ),
            Node::Constant(name) => format!(
                "{{PatternNode::Constant, RuleOp::Value, 0, 0, {}, 0, {{}}}}",
                layout.const_slot(name)
            ),
            Node::Number(Number::Literal(val)) => format!(
                "{{PatternNode::Literal, RuleOp::Value, 0, 0, 0, {}, {{}}}}",
                i64_literal(*val)
            ),
            Node::Number(expr) => {
                let ops = emit_expr(expr, layout, arrays);
                format!("{{PatternNode::Computed, RuleOp::Value, 0, 0, 0, 0, {ops}}}")
            }
            Node::Symbol(name) => format!(
                "{{PatternNode::Symbol, RuleOp::Value, 0, 0, {}, 0, {{}}}}",
                layout.symbol_slot(name)
            ),
            Node::Label(name) => format!(
                "{{PatternNode::Label, RuleOp::Value, 0, 0, {}, 0, {{}}}}",
                layout.label_slot(name)
            ),
        };
        rows.push(row);
    }
    Ok(arrays.add("PatternNode", rows))
}

fn emit_expr(number: &Number, layout: &RuleLayout, arrays: &mut Arrays) -> String {
    fn compile(number: &Number, layout: &RuleLayout, out: &mut Vec<String>) {
        match number {
            Number::Literal(val) => {
                out.push(format!("{{ExprOp::Literal, {}}}", i64_literal(*val)));
            }
            Number::Constant(name) => {
                out.push(format!("{{ExprOp::Constant, {}}}", layout.const_slot(name)));
            }
            Number::Negate(inner) => {
                compile(inner, layout, out);
                out.push("{ExprOp::Negate, 0}".into());
            }
            Number::Not(inner) => {
                compile(inner, layout, out);
                out.push("{ExprOp::Not, 0}".into());
            }
            Number::Extend {
                signed,
                bits,
                number,
            } => {
                compile(number, layout, out);
                let kind = if *signed { "SignExtend" } else { "ZeroExtend" };
                out.push(format!("{{ExprOp::{kind}, {bits}}}"));
            }
            Number::Binary(op, a, b) => {
                compile(a, layout, out);
                compile(b, layout, out);
                let kind = match op {
                    NumberOperator::Add => "Add",
                    NumberOperator::Subtract => "Sub",
                    NumberOperator::Multiply => "Mul",
                    NumberOperator::And => "And",
                    NumberOperator::Or => "Or",
                    NumberOperator::Xor => "Xor",
                    NumberOperator::ShiftLeft => "Shl",
                    NumberOperator::ShiftRight => "Shr",
                    NumberOperator::Equal => "Eq",
                    NumberOperator::NotEqual => "Ne",
                    NumberOperator::Less => "Lt",
                    NumberOperator::LessEqual => "Le",
                    NumberOperator::Greater => "Gt",
                    NumberOperator::GreaterEqual => "Ge",
                    NumberOperator::Both => "Both",
                    NumberOperator::Either => "Either",
                };
                out.push(format!("{{ExprOp::{kind}, 0}}"));
            }
        }
    }
    let mut ops = vec![];
    compile(number, layout, &mut ops);
    arrays.add("ExprOp", ops)
}

fn i64_literal(value: i64) -> String {
    if value == i64::MIN {
        "INT64_MIN".into()
    } else {
        format!("{value}LL")
    }
}

/// The enumerator for an operation, such as `Load8u` for `load8u`.
fn operation_name(operation: Operation) -> String {
    let name = operation.name();
    name[..1].to_ascii_uppercase() + &name[1..]
}

#[cfg(test)]
mod tests {
    use isa_spec::isa_specification::Predicate;

    use super::*;

    const COPY_ON_TOYSHORT: &str = "select copy\n  (copy $a)\n  MOV rd=$dst rs=$a\n";

    /// Rules that may all write the stack pointer.
    fn marked(model: &TargetModel, text: &str) -> RuleSet {
        let mut set = RuleSet::parse(model, text).unwrap();
        for rule in &mut set.rules {
            rule.moves_sp = Some(true);
        }
        set
    }

    /// The definitions in `Rules.td` for a toy ISA and rules.
    fn pseudos(isa: &str, rules: &str) -> String {
        try_pseudos(isa, rules).unwrap()
    }

    fn try_pseudos(isa: &str, rules: &str) -> Result<String, String> {
        let mut toys = toy_isas::all().into_iter();
        let (machine, abi) = toys.find(|(machine, _)| machine.name == isa).unwrap();
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let rules = marked(&model, rules);
        let mut files = crate::emit(&model, abi.elf.machine, Some(&rules))?;
        Ok(files.remove("Rules.td").unwrap())
    }

    /// Every rule needs an answer of the prover about the stack pointer.
    #[test]
    fn rules_need_a_mark_for_the_stack_pointer() {
        let (machine, abi) = (isa_arm::machine(), isa_arm::abi::aapcs32());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let copy = "select copy\n (copy $a)\n MOV_R rd=$dst rm=$a\n";
        let eq = "select is_equal\n (eq $a $b)\n CMP_R rn=$a rm=$b\n MOV_I rd=$zero imm=0\n \
                  MOV_I_COND rd=$zero -> $dst imm=1 cond=eq\n";
        let mut rules = marked(&model, &format!("{copy}{eq}"));
        let mut result = |mark| {
            rules.rules[1].moves_sp = mark;
            let mut files = crate::emit(&model, abi.elf.machine, Some(&rules))?;
            let pseudos = files.remove("Rules.td").unwrap();
            let class = pseudos.split("(outs ").nth(1).unwrap().split(':').next();
            let class = format!("def {} ", class.unwrap());
            let target = files.remove("Target.td").unwrap();
            let class = target.split(&class).nth(1).unwrap().split(';').next();
            // `Rules.cpp` reads the mark, and LLVM's other passes the class.
            let table = files.remove("Rules.inc").unwrap();
            let row = table.split("{\"is_equal\", ").nth(1).unwrap();
            let mark = row.split(", ").nth(2).unwrap() == "true";
            Ok::<_, String>((mark, class.unwrap().contains("R_SP")))
        };
        assert_eq!(result(Some(true)), Ok((true, true)));
        assert_eq!(result(Some(false)), Ok((false, false)));
        let missing = result(None).unwrap_err();
        assert!(missing.contains("is_equal"), "{missing}");
        assert!(missing.contains("the prover has not said"), "{missing}");
    }

    #[test]
    fn keeps_a_comparison_and_its_branch_together() {
        let rules = include_str!("../../../tests/unproved-rules/toyflags.rules");
        let expected = "let Defs = [R_FLAG_Z, R_FLAG_N, R_FLAG_C, R_FLAG_V], \
             isTerminator = true, isBranch = true in\n  \
             def P_BRANCH_EQ : VBPseudo<8, (outs), (ins C:$r0, C:$r1, Label:$l0)>;";
        // C is the class of the registers that a rule can be given.
        let text = pseudos("toyflags", rules).replace("Registers1", "C");
        assert!(text.contains(expected), "{text}");
        // These instructions pass values only in registers that LLVM chooses.
        assert!(!text.contains("P_CONSTANT"), "{text}");
        let rules = include_str!("../../../tests/unproved-rules/toymin.rules");
        let text = pseudos("toymin", rules);
        let mut others = text.lines().filter(|line| line.contains("def "));
        // Branches are always whole, even with a single instruction.
        assert!(text.contains("def P_BRANCH_EQ "), "{text}");
        assert!(others.all(|line| line.contains("def P_BRANCH_")), "{text}");
    }

    /// Such an instruction must not run before a check of its operands, neither
    /// alone nor with others.
    #[test]
    fn keeps_undefined_cases_behind_their_checks() {
        let (machine, abi) = (isa_or1k::machine(), isa_or1k::abi::abi());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let rules = "
            select branch_quotient
              (branch (eq (divu (add $a $b) $b) 0) @l)
              ADD rd=$sum ra=$a rb=$b
              DIVU rd=$t ra=$sum rb=$b
              SFEQI ra=$t imm=0
              BF target=@l

            select branch_sum
              (branch (eq (add $a $b) 0) @l)
              ADD rd=$t ra=$a rb=$b
              SFEQI ra=$t imm=0
              BF target=@l
            ";
        let rules = marked(&model, rules);
        let mut files = crate::emit(&model, abi.elf.machine, Some(&rules)).unwrap();
        let text = files.remove("Rules.td").unwrap();
        let (quotient, sum) = text.split_once("P_BRANCH_QUOTIENT").unwrap();
        assert!(quotient.contains("hasSideEffects = true"), "{text}");
        assert!(sum.contains("P_BRANCH_SUM"), "{text}");
        assert!(!sum.contains("hasSideEffects"), "{text}");
    }

    #[test]
    fn gives_values_in_between_their_own_registers() {
        // $t replaces $a in its register, unless $a is needed later. It must
        // not share a register with $c, which is read after $t is written.
        let rules = |c| {
            format!(
                "select branch_sum\n  (branch (eq (add $a $b) {c}) @l)\n  \
                 ADD rd=$a -> $t rs=$b\n  CMP rs=$t rb={c}\n  BEQ target=@l\n\
                 {COPY_ON_TOYSHORT}"
            )
        };
        let cases = [
            (
                "$c",
                "(ins C:$r0, C:$r1, C:$r2, Label:$l0), \"@earlyclobber $t0,$r0 = $t0\">;",
            ),
            (
                "$a",
                "(ins C:$r0, C:$r1, Label:$l0), \"@earlyclobber $t0\">;",
            ),
        ];
        for (c, expected) in cases {
            // C is the class of registers that these instructions can name.
            let text = pseudos("toyshort", &rules(c)).replace("Registers2", "C");
            let expected = format!("def P_BRANCH_SUM : VBPseudo<6, (outs C:$t0), {expected}");
            assert!(text.contains(&expected), "{text}");
        }
    }

    const BRANCH_TWICE: &str = "select branch_twice\n  (branch (eq (add $a $b) $c) @l)\n  \
         ADD rd=$a -> $t rs=$b\n  ADD rd=$t -> $u rs=$c\n  CMP rs=$u rb=$t\n  \
         BEQ target=@l\n";

    /// Flags are in use only after the first instruction of a rule.
    #[test]
    fn copies_can_change_flags_only_before_a_rule() {
        let with_flags = [COPY_ON_TOYSHORT, "  CMP rs=$dst rb=$dst\n"].concat();
        let once = "select branch_sum\n  (branch (eq (add $a $b) $a) @l)\n  \
             ADD rd=$a -> $t rs=$b\n  CMP rs=$t rb=$a\n  BEQ target=@l\n";
        // This one needs a copy itself.
        let add = "select add_constant\n  (add $a #c)\n  ADDI rd=$a -> $dst imm=c\n";
        let error = |rule: &str, other: &str| {
            let result = try_pseudos("toyshort", &[rule, other].concat());
            result.expect_err("the copy is missing")
        };
        assert!(try_pseudos("toyshort", &[once, &with_flags].concat()).is_ok());
        assert!(error(BRANCH_TWICE, &with_flags).contains("such as flags"));
        assert!(error(once, add).contains("without another register"));
        assert!(error(once, "").contains("without another register"));
    }

    #[test]
    fn keeps_a_value_that_is_needed_again() {
        // $u cannot replace $t, which the comparison reads.
        let text = pseudos("toyshort", &[BRANCH_TWICE, COPY_ON_TOYSHORT].concat());
        assert!(
            text.contains("(outs Registers2:$t0, Registers2:$t1)"),
            "{text}"
        );
        let constraints = "\"@earlyclobber $t0,$r0 = $t0,@earlyclobber $t1\"";
        assert!(text.contains(constraints), "{text}");
    }

    /// LLVM must keep results out of the registers of the operands that they must
    /// differ from.
    #[test]
    fn keeps_registers_different() {
        let (machine, abi) = (isa_arm::machine(), isa_arm::abi::aapcs32());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        // The flags keep the instructions together.
        let rules = "
            select copy
              (copy $a)
              MOV_R rd=$dst rm=$a

            select product
              (mul $a $b)
              MUL rd=$product rm=$a rs=$b
              CMP_I rn=$product imm=0
              MOV_I_COND rd=$product -> $dst imm=0 cond=eq

            select sum
              (add $a $b)
              CMP_R rn=$a rm=$a
              MOV_R rd=$t rm=$a
              ADD_R_COND rd=$t -> $dst rn=$t rm=$b cond=eq
              CMP_R rn=$t rm=$t

            select conditional_product
              (select (eq $a $b) (mul $c $d) $c)
              CMP_R rn=$a rm=$b
              MUL_COND rd=$c -> $dst rm=$c rs=$d cond=eq

            select two_of_one
              (select (eq $a $b) (mulhu $c $d) $c)
              CMP_R rn=$a rm=$b
              MOV_R rd=$t rm=$c
              UMLAL_COND rdlo=$t -> $low rdhi=$t -> $dst rm=$c rs=$d cond=eq

            select square
              (mul $a $b)
              CMP_R rn=$a rm=$b
              MOV_R rd=$t rm=$a
              MUL_COND rd=$t -> $dst rm=$t rs=$b cond=eq

            select sum_or_sp
              (select (eq $a $b) (add $a $b) sp)
              CMP_R rn=$a rm=$b
              ADD_R_COND rd=sp -> $dst rn=$a rm=$b cond=eq

            select is_zero_high
              (eq (mulhu $a $b) 0)
              UMULL rdlo=$low rdhi=$high rm=$a rs=$b
              CMP_I rn=$high imm=0
              MOV_I rd=$zero imm=0
              MOV_I_COND rd=$zero -> $dst imm=1 cond=eq
            ";
        let rules = marked(&model, rules);
        let mut files = crate::emit(&model, abi.elf.machine, Some(&rules)).unwrap();
        // C is the class of the registers that a rule can be given. Other
        // values are only in allocatable ones, unless the result replaces them.
        let pseudos = files.remove("Rules.td").unwrap();
        let pseudos = pseudos.replace("Registers2", "C");
        let target = files.remove("Target.td").unwrap();
        let class = target.split("def Registers2 ").nth(1).unwrap();
        assert!(class.split(';').next().unwrap().contains("R_SP"));
        let expected = [
            // Without the condition, the result could replace `$a`.
            (
                &pseudos,
                "def P_PRODUCT : VBPseudo<12, (outs C:$dst), (ins C:$r0, C:$r1), \
                 \"@earlyclobber $dst\">;",
            ),
            // The result starts as a copy of `$t`, which must not overwrite `$b`.
            (
                &pseudos,
                "def P_SUM : VBPseudo<16, (outs C:$dst, C:$t0), \
                 (ins C:$r0, C:$r1), \"@earlyclobber $dst,@earlyclobber $t0\">;",
            ),
            // The copy of `$c` must not overwrite `$d`, and the first factor needs
            // a register of its own.
            (
                &pseudos,
                "def P_CONDITIONAL_PRODUCT : VBPseudo<8, (outs C:$dst), \
                 (ins C:$r0, C:$r1, C:$r2, C:$r3), \"@earlyclobber $dst\">;",
            ),
            // Two results that replace one value have a register each.
            (
                &pseudos,
                "def P_TWO_OF_ONE : VBPseudo<12, (outs C:$dst, GPR:$t0), \
                 (ins C:$r0, C:$r1, C:$r2, C:$r3), \
                 \"@earlyclobber $dst,@earlyclobber $t0\">;",
            ),
            // `$dst` replaces `$t`, but must differ from it as a factor.
            (
                &pseudos,
                "def P_SQUARE : VBPseudo<12, (outs C:$dst, C:$t0), \
                 (ins C:$r0, C:$r1), \"@earlyclobber $dst,@earlyclobber $t0\">;",
            ),
            // The copy of the stack pointer must not overwrite `$a` or `$b`.
            (
                &pseudos,
                "def P_SUM_OR_SP : VBPseudo<8, (outs C:$dst), \
                 (ins C:$r0, C:$r1), \"@earlyclobber $dst\">;",
            ),
            // TableGen refuses a space after the comma.
            (
                &pseudos,
                "def P_IS_ZERO_HIGH : VBPseudo<16, (outs C:$dst, GPR:$t0, GPR:$t1), \
                 (ins C:$r0, C:$r1), \"@earlyclobber $t0,@earlyclobber $t1\">;",
            ),
            // No operand of a multiplication can be the PC.
            (
                &target,
                "(ins Registers2:$rm, Registers2:$rs), \
                 \"@earlyclobber $rdlo,@earlyclobber $rdhi\">;",
            ),
            (
                &target,
                "Registers2:$rm, Registers2:$rs), \"@earlyclobber $rdlo,\
                 @earlyclobber $rdhi,$old_rdlo = $rdlo,$old_rdhi = $rdhi\">;",
            ),
        ];
        for (text, expected) in expected {
            assert!(text.contains(expected), "no {expected} in {pseudos}");
        }
        // The second factor can be in the register of the result.
        assert!(!target.contains("@earlyclobber $rs"));
    }

    /// Two results that replace one value have a register each, also if the
    /// instruction could name one register for both.
    #[test]
    fn two_results_are_not_one() {
        let (mut machine, abi) = (isa_arm::machine(), isa_arm::abi::aapcs32());
        for instruction in &mut machine.isa.instructions {
            for form in &mut instruction.forms {
                if let Predicate::And(conditions) = &mut form.when {
                    conditions.retain(|c| !matches!(c, Predicate::FieldsDiffer { .. }));
                }
            }
        }
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let rule = "
            select two_of_one
              (select (eq $a $b) (mulhu $c $d) $c)
              CMP_R rn=$a rm=$b
              MOV_R rd=$t rm=$c
              UMLAL_COND rdlo=$t -> $low rdhi=$t -> $dst rm=$c rs=$d cond=eq

            select copy
              (copy $a)
              MOV_R rd=$dst rm=$a
            ";
        let rules = marked(&model, rule);
        assert!(
            Registers::new(&model, &rules.rules[0])
                .unwrap()
                .distinct()
                .is_empty()
        );
        let mut files = crate::emit(&model, abi.elf.machine, Some(&rules)).unwrap();
        let text = files.remove("Rules.td").unwrap();
        assert!(text.contains(":$dst, GPR:$t0), (ins"), "{text}");
    }

    /// `Rules.cpp` gets these facts also for rules without a pseudo-instruction.
    #[test]
    fn overwritten_values_are_in_the_table() {
        let mut toys = toy_isas::all().into_iter();
        let (machine, abi) = toys.find(|(machine, _)| machine.name == "toymin").unwrap();
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let rule = "
            select early
              (add $a $b)
              ADD rd=$dst ra=$a rb=$b
              SUB rd=$t ra=$a rb=$b
            ";
        let rules = marked(&model, rule);
        assert!(
            !RuleLayout::analyze(&model, &rules.rules[0])
                .unwrap()
                .needs_pseudo
        );
        let mut files = crate::emit(&model, abi.elf.machine, Some(&rules)).unwrap();
        let text = files.remove("Rules.inc").unwrap();
        // $dst (slot 2) with $a and $b, and $t (slot 3) with $dst.
        for (written, other) in [(2, 0), (2, 1), (3, 2)] {
            let row = format!("{{{{false, {written}}}, {{false, {other}}}, {{false, 255}}}}");
            assert!(text.contains(&row), "no {row} in {text}");
        }
    }
}
