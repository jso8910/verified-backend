//! Writes the instruction selection rules as tables for `Rules.cpp`, and a
//! pseudo-instruction for each rule whose instructions must stay together.
//!
//! Without rules the tables are empty, and selecting an instruction fails.
use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashSet},
};

use ::rules::{
    Action, Node, Operand, Place, PoolValue, RESULT, Rule, RuleSet, Slots,
    compiler::{FEW_REWRITES, MAX_DEPTH, MAX_REWRITES, MAX_STEPS},
    cost::{Cost, RuleCost},
    number::{Constants, Number, NumberOperator},
    operation::{Binary, OPERATIONS, Operation},
    pseudo::Pseudo,
    refuse_combines, register_name,
    registers::{Overlap, Registers},
};
use isa_spec::isa_specification::ArchitecturalRegister;
use model::TargetModel;
use serde::{Deserialize, Serialize};

use crate::{
    Files,
    arrays::Arrays,
    description::{Classes, constraint_list, early_clobber, let_in},
    forms, names,
    template::template,
};

/// Stands for a register that a rule does not have, as in `Rules.h`.
const NO_SLOT: u8 = 0xff;

/// Why the generator refuses a set of rules, with an explanation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// A rule needs a copy of a register, and no rule makes one that fits.
    MissingCopy(String),
    Other(String),
}

impl From<String> for Refusal {
    fn from(text: String) -> Self {
        Self::Other(text)
    }
}

impl From<Refusal> for String {
    fn from(refusal: Refusal) -> Self {
        match refusal {
            Refusal::MissingCopy(text) | Refusal::Other(text) => text,
        }
    }
}

/// The pseudo-instruction of a rule whose instructions must stay together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RulePseudo {
    /// Such as `P_RULE3`. Several rules can share it, so each instruction also has the
    /// rule's place in [`RuleSet::by_priority`], before the constants of the pattern.
    pub opcode: String,
    /// What LLVM counts for the rule. For a branch, with the copies that it may need.
    pub bytes: usize,
}

/// The pseudo-instruction of each rule that has one, by the rule's name.
pub type RulePseudos = BTreeMap<String, RulePseudo>;

/// Returns the pseudo-instructions, and adds what they need to `classes` and
/// `descriptions`. The place in `descriptions` is the number of a pseudo-instruction, so
/// those that are there already keep theirs.
///
/// Rules share a pseudo-instruction if everything that LLVM is told about it is the same,
/// so that LLVM knows as much about each rule as if it had its own. Only the size differs,
/// so LLVM asks `RuleSelector::bytes` for it.
pub(crate) fn describe(
    model: &TargetModel,
    rule_set: Option<&RuleSet>,
    classes: &mut Classes,
    descriptions: &mut Vec<Description>,
) -> Result<RulePseudos, Refusal> {
    let mut seen = HashSet::new();
    let mut pseudos = RulePseudos::new();
    let rules = rule_set.map_or(&[][..], |set| &set.rules);
    refuse_combines(rules)?;
    let copying = Copying::all(model, rules)?;
    for rule in rule_set.iter().flat_map(|set| &set.rules) {
        let in_rule = |error| format!("rule `{}`: {error}", rule.name);
        let layout = RuleLayout::analyze(model, rule).map_err(in_rule)?;
        let copied = check_copies(model, &copying, rule, &layout)
            .map_err(|error| Refusal::MissingCopy(in_rule(error)))?;
        let Some(pseudo) = &layout.pseudo else {
            continue;
        };
        let name = names::pseudo(&rule.name);
        if !seen.insert(name.clone()) {
            return Err(in_rule(format!("another rule is also named {name}")).into());
        }
        // Only branches are still there when LLVM measures distances.
        let is_branch = matches!(rule.pattern, Node::Operation(Operation::Branch, _));
        let bytes = rule.bytes(model) + if is_branch { copied } else { 0 };
        let description = describe_rule(model, rule, &layout, pseudo, classes).map_err(in_rule)?;
        let known = descriptions.iter().position(|known| *known == description);
        let number = known.unwrap_or(descriptions.len());
        if known.is_none() {
            descriptions.push(description);
        }
        let opcode = shared_opcode(number);
        pseudos.insert(rule.name.clone(), RulePseudo { opcode, bytes });
    }
    Ok(pseudos)
}

pub(crate) fn shared_opcode(number: usize) -> String {
    format!("P_RULE{number}")
}

/// The text of `Rules.td`.
pub(crate) fn definitions(descriptions: &[Description]) -> String {
    let mut text = String::from(
        "// For rules whose instructions pass a value in a fixed register or in flags.\n",
    );
    for (number, description) in descriptions.iter().enumerate() {
        let Description {
            properties,
            operands,
        } = description;
        let opcode = shared_opcode(number);
        text += &format!("\n{properties}def {opcode} : VBPseudo<0, {operands}>;\n");
    }
    text
}

/// The `combine` rules of a compiler.
#[derive(Clone, Copy)]
pub(crate) struct Combines<'r> {
    /// In the order of the rule file.
    pub usual: &'r [Rule],
    /// See [`crate::emit_with_named`].
    pub named: &'r [Rule],
}

/// Writes `Rules.h` and `Rules.cpp`, which gets its table from the file `table`, and
/// returns the table of these rules.
pub(crate) fn emit(
    model: &TargetModel,
    rule_set: Option<&RuleSet>,
    combines: Combines<'_>,
    pseudos: &RulePseudos,
    note: &str,
    (includes, table): (&str, &str),
    files: &mut Files,
) -> Result<String, String> {
    let id = ("ID", &*model.names.id);
    let operations = OPERATIONS.map(|(_, operation, _)| operation_name(operation));
    template!("Rules.h").fill(files, &[id, ("OPERATIONS", &operations.join(", "))]);
    template!("Rules.cpp").fill(
        files,
        &[
            id,
            ("NAME", &model.names.triple),
            ("INCLUDES", includes),
            ("TABLE", table),
            ("MAX_REWRITES", &MAX_REWRITES.to_string()),
            ("MAX_DEPTH", &MAX_DEPTH.to_string()),
            ("MAX_STEPS", &MAX_STEPS.to_string()),
            (
                "FEW_REWRITES",
                &FEW_REWRITES.map(|most| most.to_string()).join(", "),
            ),
        ],
    );
    emit_inc(model, rule_set, combines, pseudos, note)
}

/// How `Rules.td` and `Rules.inc` number the parts of a rule.
struct RuleLayout {
    constants: Vec<String>,
    symbols: Vec<String>,
    labels: Vec<String>,
    slots: Slots,
    /// The registers that each value can be in.
    registers: Registers,
    /// If its instructions must stay together.
    pseudo: Option<Pseudo>,
    /// What must not share a register: what the instructions need, and what LLVM
    /// is told about the pseudo-instruction.
    overlaps: Vec<Overlap>,
    /// [`Rule::moves_sp`], which every rule needs here.
    moves_sp: bool,
}

impl RuleLayout {
    fn analyze(model: &TargetModel, rule: &Rule) -> Result<Self, String> {
        let mut constants = vec![];
        let mut symbols = vec![];
        let mut labels = vec![];
        rule.pattern.visit(&mut |node| match node {
            Node::Constant(name) => constants.push(name.clone()),
            Node::Symbol(name) => symbols.push(name.clone()),
            Node::Label(name) => labels.push(name.clone()),
            Node::Operation(..) | Node::Register(_) | Node::Fixed(_) | Node::Number(_) => {}
        });

        let slots = rule.slots();
        if slots.names.len() >= usize::from(NO_SLOT) {
            return Err("rule uses too many virtual register slots".into());
        }
        let moves_sp = rule.may_move_sp()?;
        let registers = Registers::new(model, rule)?;
        let pseudo = Pseudo::new(model, rule, &slots, &registers)?;
        let told = pseudo.iter().flat_map(|pseudo| &pseudo.overlaps);
        let overlaps = registers.overlaps().iter().chain(told).cloned().collect();

        Ok(Self {
            constants,
            symbols,
            labels,
            slots,
            registers,
            pseudo,
            overlaps,
            moves_sp,
        })
    }

    fn slot(&self, name: &str) -> usize {
        self.slots.index(name)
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
    bytes: usize,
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
                // The selector also swaps the operands.
                let ([from, number @ (Node::Constant(_) | Node::Number(_))] | [number, from]) =
                    &operands[..]
                else {
                    return Ok(None);
                };
                let mut constants = match number {
                    Node::Constant(name) => Constants::from([(name.clone(), 0)]),
                    Node::Number(number) if number.evaluate(&Constants::new())? == 0 => {
                        Constants::new()
                    }
                    _ => return Ok(None),
                };
                // `RuleSelector::match` takes any register as one with 0 added, but only if
                // the constant is the second operand. So a rule for nested additions copies
                // too, if it applies when all of its constants are 0.
                let mut from = from;
                while let Node::Operation(Operation::Binary(Binary::Add), operands) = from
                    && let Node::Constant(name) = &operands[1]
                {
                    constants.insert(name.clone(), 0);
                    from = &operands[0];
                }
                // Other operands can have constants that have no value here.
                if !matches!(from, Node::Register(_) | Node::Fixed(_))
                    || !rule.applies(model, &constants)?
                {
                    return Ok(None);
                }
                from
            }
            _ => return Ok(None),
        };
        // An operand that is changed in another register needs a copy itself.
        let mut operands = rule.steps().iter().flat_map(|step| &step.operands);
        let needs_copy = operands.any(|operand| {
            matches!(operand, Operand::Register { input: Some(a), output: Some(b) } if a != b)
        });
        let has_instructions = match rule.action {
            Action::Select(_) => true,
            Action::Rewrite(_) | Action::Combine(_) => false,
        };
        if !has_instructions || rule.is_pseudo(model) || needs_copy {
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
                keeps_others: rule.changes(model).is_empty(),
                bytes: rule.bytes(model),
            }),
            _ => None,
        })
    }
}

/// The compiler copies the old value of an operand to its new register if these are not
/// the same one. Between the instructions of a pseudo-instruction, this must not destroy
/// a value in flags, so there must be a copy that changes nothing else. The compiler never
/// takes another one. Flags are never in use between the instructions of any other rule,
/// or it would have a pseudo-instruction. No proved copy changes anything else: the prover
/// refuses each instruction that writes a register of LLVM's without an operand for it.
///
/// Returns how many bytes all copies of the rule can have. LLVM measures the distances of
/// branches before the copies are there. A copy that needs a rewrite is not counted. If it
/// is longer than the others, the assembler can report a branch that is out of range.
fn check_copies(
    model: &TargetModel,
    copying: &[Copying],
    rule: &Rule,
    layout: &RuleLayout,
) -> Result<usize, String> {
    let RuleLayout {
        slots,
        registers,
        pseudo,
        ..
    } = layout;
    let pseudo = pseudo.as_ref();
    let outs = pseudo.map_or(0, |pseudo| pseudo.outs.len());
    let operand = |place: &Place| match place {
        Place::Virtual(name) => Some(pseudo?.operands[slots.index(name)]),
        Place::Fixed(_) => None,
    };
    let class = |place: &Place| match (place, pseudo, operand(place)) {
        (Place::Fixed(register), ..) => vec![*register],
        (_, Some(pseudo), Some(index)) if index < outs => pseudo.outs[index].candidates.clone(),
        (_, Some(pseudo), Some(index)) => pseudo.classes[index - outs].clone(),
        (Place::Virtual(name), ..) => {
            let mut classes = registers.classes();
            let class = classes.find(|(value, _)| value == name);
            class.expect("every value has a class").1.to_vec()
        }
    };
    let mut bytes = 0;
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
            let is_tied = pseudo.zip(operand(new)).is_some_and(|(pseudo, new)| {
                let tied = pseudo.outs[new].tied_to;
                operand(old) == Some(new) || tied.is_some_and(|k| operand(old) == Some(outs + k))
            });
            if is_tied {
                continue;
            }
            let can_change_flags = index == 0 || pseudo.is_none();
            let mut longest = 0;
            for from in class(old) {
                for to in class(new).into_iter().filter(|to| *to != from) {
                    let possible = copying.iter().filter(|copy| {
                        (can_change_flags || copy.keeps_others)
                            && copy.from.contains(&from)
                            && copy.to.contains(&to)
                    });
                    if let Some(copy) = possible.map(|copy| copy.bytes).max() {
                        longest = longest.max(copy);
                        continue;
                    }
                    let name = |register| register_name(model, register);
                    let without = match can_change_flags {
                        true => "without another register",
                        false => "without changing anything else, such as flags",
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
            bytes += longest;
        }
    }
    Ok(bytes)
}

/// Refuses rules that need others which are not there, for `vb check-rules`.
pub fn check(model: &TargetModel, set: &RuleSet) -> Result<(), Refusal> {
    pseudos(model, set).map(|_| ())
}

/// The pseudo-instructions that the target has for these rules.
pub fn pseudos(model: &TargetModel, set: &RuleSet) -> Result<RulePseudos, Refusal> {
    describe(model, Some(set), &mut Classes::new(model), &mut vec![])
}

/// What LLVM is told about a pseudo-instruction, as TableGen text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Description {
    /// `let ... in`, with the fixed registers, delay slots and flags.
    properties: String,
    /// The operands with their classes, and which must be equal or different.
    operands: String,
}

fn describe_rule(
    model: &TargetModel,
    rule: &Rule,
    layout: &RuleLayout,
    pseudo: &Pseudo,
    classes: &mut Classes,
) -> Result<Description, String> {
    let mut outs = vec![];
    let mut constraints = vec![];

    for out in &pseudo.outs {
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
    for (i, cands) in pseudo.classes.iter().enumerate() {
        let class = classes.name(cands.clone());
        ins.push(format!("{class}:$r{i}"));
    }
    // `ruleOf` finds it as the first number.
    ins.push("i32imm:$rule".into());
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
    let last = rule.steps().last().map(|s| &model.instructions[s.form]);
    let last_transfer = last.and_then(|facts| facts.transfer.as_ref());
    // LLVM measures the distances of branches with the pseudo-instruction.
    let delay_slots = last.map_or(0, |facts| facts.delay_slots);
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
        &rule.sequence(model),
        delay_slots,
        flags.map(|(name, _)| name),
    )?;

    let list = |marker: &str, items: &[String]| {
        format!("({marker} {})", items.join(", ")).replace(" )", ")")
    };
    let constraints = constraint_list(&constraints);
    let [outs, ins] = [list("outs", &outs), list("ins", &ins)];
    Ok(Description {
        properties,
        operands: format!("{outs}, {ins}{constraints}"),
    })
}

/// Whether no rule that can take part in an addition of a constant to a register changes
/// anything besides its result.
pub fn additions_change_nothing_else(model: &TargetModel, rules: &[Rule]) -> bool {
    // An addition of 0 is a copy. Rewrites can add more operations.
    let mut reached = vec![
        Operation::Binary(Binary::Add),
        Operation::Copy,
        Operation::Value,
    ];
    loop {
        let before = reached.len();
        for rule in rules {
            let mut can_match = true;
            rule.pattern.visit(&mut |node| {
                if let Node::Operation(operation, _) = node {
                    can_match &= reached.contains(operation);
                }
            });
            if !can_match {
                continue;
            }
            if !rule.changes(model).is_empty() {
                return false;
            }
            if let Action::Rewrite(replacement) = &rule.action {
                replacement.visit(&mut |node| {
                    if let Node::Operation(operation, _) = node
                        && !reached.contains(operation)
                    {
                        reached.push(*operation);
                    }
                });
            }
        }
        // The search has more ways for these than rules, see `fallBack` in Rules.cpp.
        if (reached.iter()).any(|o| matches!(o, Operation::Compare(_) | Operation::Select)) {
            return false;
        }
        if reached.len() == before {
            return true;
        }
    }
}

fn emit_inc(
    model: &TargetModel,
    rule_set: Option<&RuleSet>,
    combines: Combines<'_>,
    pseudos: &RulePseudos,
    note: &str,
) -> Result<String, String> {
    let mut arrays = Arrays::default();
    let rules = rule_set.map_or(Ok(vec![]), |set| set.with_costs(model))?;
    let mut rows = vec![];
    let set_position = |rule| rule_set.map_or(0, |set| set.position(rule));
    for (cost, rule) in &rules {
        let numbers = emit_cost(cost, set_position(rule));
        let row = emit_rule(model, rule, numbers, pseudos.get(&rule.name), &mut arrays);
        rows.push(row.map_err(|error| format!("rule `{}`: {error}", rule.name))?);
    }
    let rows = arrays.add("Rule", rows);
    let mut combining = vec![];
    let Combines { usual, named } = combines;
    let combines: Vec<_> = usual.iter().chain(named).collect();
    for (position, rule) in combines.iter().enumerate() {
        // They cost what LLVM makes of the result, which nobody knows here.
        let numbers = emit_cost(&UNKNOWN_COST, position);
        // The last member of `Rule`, which other rules leave out.
        let numbers = format!("{numbers}, {}", position >= usual.len());
        let row = emit_rule(model, rule, numbers, None, &mut arrays);
        combining.push(row.map_err(|error| format!("rule `{}`: {error}", rule.name))?);
    }
    let combining = arrays.add("Rule", combining);
    let lines = note.lines().map(|line| {
        format!(
            "// {line}
"
        )
    });
    let mut warning: String = lines.collect();
    if !note.is_empty() {
        warning.push('\n');
    }

    let (mut info, mut by_operation, mut combines_by_operation) = (vec![], vec![], vec![]);
    for (_, operation, _) in OPERATIONS {
        let opposite = match operation {
            Operation::Compare(comparison) => Operation::Compare(comparison.opposite()),
            _ => operation,
        };
        info.push(format!(
            "{{\"{}\", {}, {}, RuleOp::{}, RuleOp::{}}}",
            operation.name(),
            operation.commutes(),
            matches!(operation, Operation::Load { .. } | Operation::Store(_)),
            operation_name(operation.swapped()),
            operation_name(opposite),
        ));
        let indexes = (0..rules.len()).filter(|&index| rules[index].1.serves(operation));
        by_operation.push(arrays.add("uint16_t", indexes.map(|index| index.to_string())));
        let indexes = (0..combines.len()).filter(|&index| combines[index].serves(operation));
        combines_by_operation.push(arrays.add("uint16_t", indexes.map(|index| index.to_string())));
    }
    let set = rule_set.map_or(&[][..], |set| &set.rules);
    let additions = additions_change_nothing_else(model, set);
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
         constexpr ArrayRef<uint16_t> RulesByOperation[] = {{{}}};\n\n\
         // See `RuleSelector::additionsChangeNothingElse`.\n\
         constexpr bool AdditionsChangeNothingElse = {additions};\n\n\
         // The `combine` rules, in the order of the rule file.\n\
         constexpr ArrayRef<Rule> Combines = {combining};\n\
         constexpr ArrayRef<uint16_t> CombinesByOperation[] = {{{}}};\n",
        arrays.definitions,
        info.join(",\n    "),
        opcodes.collect::<Vec<_>>().join(",\n    "),
        by_operation.join(", "),
        combines_by_operation.join(", "),
    ))
}

const UNKNOWN_COST: RuleCost = RuleCost {
    covered: Reverse(0),
    fixed: Reverse(0),
    cost: Cost {
        cycles: 0,
        overwritten: 0,
        registers: 0,
        bytes: 0,
        flags: 0,
    },
};

/// The numbers in the order of `RuleCost` in `Rules.h`.
fn emit_cost(cost: &RuleCost, position: usize) -> String {
    let RuleCost {
        covered: Reverse(covered),
        fixed: Reverse(fixed),
        cost:
            Cost {
                cycles,
                overwritten,
                registers,
                bytes,
                flags,
            },
    } = cost;
    format!(
        "{{{covered}, {fixed}, {cycles}, {overwritten}, {registers}, {bytes}, {flags}, \
         {position}}}"
    )
}

fn emit_rule(
    model: &TargetModel,
    rule: &Rule,
    numbers: String,
    pseudo: Option<&RulePseudo>,
    arrays: &mut Arrays,
) -> Result<String, String> {
    let layout = RuleLayout::analyze(model, rule)?;
    let pattern = emit_tree(model, &rule.pattern, &layout, arrays)?;
    let condition = match &rule.condition {
        Some(condition) => emit_expr(condition, &layout, arrays),
        None => "{}".into(),
    };
    let operators = forms::operators(model);
    let registers = |registers: Vec<_>, arrays: &mut Arrays| {
        let registers = registers.into_iter();
        let names = registers.map(|register| names::register_of(model, register));
        Ok::<_, String>(arrays.add("MCPhysReg", names.collect::<Result<Vec<_>, _>>()?))
    };
    let mut steps = vec![];
    for (step, unread) in rule.steps().iter().zip(rule.unread_writes(model)) {
        let mut operands = vec![];
        for operand in &step.operands {
            operands.push(emit_step_operand(
                model, operand, &layout, &operators, arrays,
            )?);
        }
        let operands = arrays.add("StepOperand", operands);
        let unread = registers(unread, arrays)?;
        let never_read = registers(step.never_read(model), arrays)?;
        steps.push(format!(
            "{{{}, {operands}, {unread}, {never_read}}}",
            step.form
        ));
    }
    let steps = arrays.add("RuleStep", steps);
    let (is_rewrite, replacement) = match &rule.action {
        Action::Rewrite(node) | Action::Combine(node) => {
            (true, emit_tree(model, node, &layout, arrays)?)
        }
        Action::Select(_) => (false, "{}".into()),
    };
    let (opcode, bytes) = pseudo.map_or(("0", 0), |pseudo| (&pseudo.opcode, pseudo.bytes));
    let into = match rule.into {
        Some(register) => names::register_of(model, register)?,
        None => "0".into(),
    };
    let moves_sp = layout.moves_sp;
    let changed = registers(rule.changes(model), arrays)?;
    let operands = layout.pseudo.iter().flat_map(|pseudo| &pseudo.operands);
    let pseudo_operands = arrays.add("uint8_t", operands.map(ToString::to_string));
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
        "{{{}, {opcode}, {bytes}, {is_rewrite}, {moves_sp}, {into}, {changed}, {}, {}, {}, {}, {}, {}, \
         {pseudo_operands}, {overlaps}, {pattern}, {condition}, {steps}, {replacement}, \
         {numbers}}}",
        names::string(&rule.name),
        layout.slots.inputs,
        layout.constants.len(),
        layout.symbols.len(),
        layout.labels.len(),
        layout.slots.result.unwrap_or(usize::from(NO_SLOT)),
        layout.slots.names.len(),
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

    use ::rules::{
        compiler::{Compiler, Free, Register, Stage, Tree},
        stack_pointer::StackPointer,
    };

    use super::*;

    const COPY_ON_TOYSHORT: &str = "select copy\n  (copy $a)\n  MOV rd=$dst rs=$a\n";

    /// Rules that may all write the stack pointer.
    fn marked(model: &TargetModel, text: &str) -> RuleSet {
        let mut set = RuleSet::parse(model, text).unwrap();
        for rule in &mut set.rules {
            rule.moves_sp = Some(StackPointer::May);
        }
        set
    }

    /// What `Rules.td` says about each rule, as if none shared a pseudo-instruction and
    /// LLVM knew the size.
    fn definitions(model: &TargetModel, rules: &RuleSet) -> Result<String, Refusal> {
        let mut descriptions = vec![];
        let mut classes = Classes::new(model);
        let pseudos = describe(model, Some(rules), &mut classes, &mut descriptions)?;
        let text = super::definitions(&descriptions);
        let shared: Vec<_> = text.split("\n\n").collect();
        let mut all = String::new();
        for rule in &rules.rules {
            let Some(RulePseudo { opcode, bytes }) = pseudos.get(&rule.name) else {
                continue;
            };
            let old = format!("def {opcode} : VBPseudo<0, ");
            let new = format!("def {} : VBPseudo<{bytes}, ", names::pseudo(&rule.name));
            let definition = shared.iter().find(|text| text.contains(&old));
            all += &definition.expect("each has one").replace(&old, &new);
            all.push('\n');
        }
        Ok(all)
    }

    /// [`definitions`] for a toy ISA.
    fn pseudos(isa: &str, rules: &str) -> String {
        try_pseudos(isa, rules).unwrap()
    }

    fn try_pseudos(isa: &str, rules: &str) -> Result<String, String> {
        let mut toys = toy_isas::all().into_iter();
        let (machine, abi) = toys.find(|(machine, _)| machine.name == isa).unwrap();
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let rules = marked(&model, rules);
        crate::emit(&model, abi.elf.machine, Some(&rules), "")?;
        Ok(definitions(&model, &rules)?)
    }

    /// LLVM may calculate an address in the stack frame again only if this is true.
    #[test]
    fn additions_can_change_flags_through_a_rewrite() {
        let mut toys = toy_isas::all().into_iter();
        let (machine, abi) = toys.find(|(m, _)| m.name == "toyshort").unwrap();
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let check = |rules: &[&str]| {
            let set = RuleSet::parse(&model, &rules.concat()).unwrap();
            additions_change_nothing_else(&model, &set.rules)
        };
        let to_sub = "rewrite add_by_sub\n  (add $a #c)\n  (sub $a #(0 - c))\n";
        let to_xor = "rewrite sub_by_xor\n  (sub $a $b)\n  (add (xor $b -1) $a)\n";
        let xor = "select xor\n  (xor $a $b)\n  XOR rd=$a -> $dst rs=$b\n";
        let with_flags = [xor, "  CMP rs=$dst rb=$dst\n"].concat();
        let inside = "select add_inside\n  (add (xor $a $b) $c)\n  XOR rd=$a -> $t rs=$b\n  \
                      ADD rd=$t -> $dst rs=$c\n  CMP rs=$dst rb=$dst\n";
        let to_select = "rewrite add_by_select\n  (add $a #c)\n  (select (eq $a 0) $a $a)\n";
        assert!(check(&[COPY_ON_TOYSHORT, xor]));
        // An addition never needs these, without the rewrites before them.
        assert!(check(&[&with_flags]));
        assert!(check(&[inside]));
        assert!(check(&[to_xor, &with_flags]));
        // The order of the rules does not matter.
        assert!(!check(&[to_sub, to_xor, &with_flags]));
        assert!(!check(&[&with_flags, to_xor, to_sub]));
        assert!(!check(&[inside, to_xor, to_sub]));
        assert!(check(&[to_sub, to_xor, xor]));
        assert!(!check(&[to_select]));
        let copy_with_flags = [COPY_ON_TOYSHORT, "  CMP rs=$dst rb=$dst\n"].concat();
        assert!(!check(&[&copy_with_flags]));

        // OpenRISC's addition writes the carry. RISC-V has no flags.
        let or1k = include_str!("../../../tests/unproved-rules/or1k.rules");
        let riscv = include_str!("../../../tests/unproved-rules/rv32im.rules");
        for ((machine, abi), rules, expected) in [
            ((isa_or1k::machine(), isa_or1k::abi::abi()), or1k, false),
            ((isa_riscv::machine(), isa_riscv::abi::ilp32()), riscv, true),
        ] {
            let model = TargetModel::derive(&machine, &abi).unwrap();
            let rules = RuleSet::parse(&model, rules).unwrap().rules;
            assert_eq!(additions_change_nothing_else(&model, &rules), expected);
        }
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
            let mut files = crate::emit(&model, abi.elf.machine, Some(&rules), "")?;
            let pseudos = files.remove("Rules.td").unwrap();
            let class = pseudos.split("(outs ").nth(1).unwrap().split(':').next();
            let class = format!("def {} ", class.unwrap());
            let target = files.remove("Target.td").unwrap();
            let class = target.split(&class).nth(1).unwrap().split(';').next();
            // `Rules.cpp` reads the mark, and LLVM's other passes the class.
            let table = files.remove("Rules.inc").unwrap();
            let row = table.split("{\"is_equal\", ").nth(1).unwrap();
            let mark = row.split(", ").nth(3).unwrap() == "true";
            Ok::<_, String>((mark, class.unwrap().contains("R_SP")))
        };
        assert_eq!(result(Some(StackPointer::May)), Ok((true, true)));
        for no in [StackPointer::MustNot, StackPointer::Unknown] {
            assert_eq!(result(Some(no)), Ok((false, false)));
        }
        let missing = result(None).unwrap_err();
        assert!(missing.contains("is_equal"), "{missing}");
        assert!(missing.contains("the prover has not said"), "{missing}");
    }

    #[test]
    fn keeps_a_comparison_and_its_branch_together() {
        let rules = include_str!("../../../tests/unproved-rules/toyflags.rules");
        let expected = "let Defs = [R_FLAG_Z, R_FLAG_N, R_FLAG_C, R_FLAG_V], \
             DelaySlots = 1, isTerminator = true, isBranch = true in\n  \
             def P_BRANCH_EQ : VBPseudo<8, (outs), (ins C:$r0, C:$r1, i32imm:$rule, Label:$l0)>;";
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

    /// Rules share a pseudo-instruction only if LLVM would be told the same about both.
    #[test]
    fn rules_with_the_same_description_share_it() {
        let (machine, abi) = (isa_or1k::machine(), isa_or1k::abi::abi());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let branch = |name: &str, value: &str, first: &str, end: &str| {
            format!(
                "select {name}\n (branch (eq {value} $b) @l)\n {first}\n \
                 SFEQ ra=$t rb=$b\n {end}\n\n"
            )
        };
        let xor = "XORI rd=$t ra=$a imm=4";
        let opposite = "select opposite\n (branch (ne (xor $a 4) $b) @l)\n \
                        XORI rd=$t ra=$a imm=4\n SFNE ra=$t rb=$b\n BF target=@l\n\n";
        let rules = [
            branch("base", "(xor $a 4)", xor, "BF target=@l"),
            // Another condition, another constant, and one more instruction.
            opposite.to_owned(),
            branch(
                "other_number",
                "(xor $a 5)",
                "XORI rd=$t ra=$a imm=5",
                "BF target=@l",
            ),
            branch(
                "longer",
                "(xor $a 4)",
                xor,
                "SFEQ ra=$t rb=$b\n BF target=@l",
            ),
            // These differ from the first one in a single fact: a load, other flags, a
            // constant, and a fixed register that is read.
            branch(
                "load",
                "(load32 $a)",
                "LWZ rd=$t offset=0 ra=$a",
                "BF target=@l",
            ),
            branch(
                "flags",
                "(add $a 4)",
                "ADDI rd=$t ra=$a imm=4",
                "BF target=@l",
            ),
            branch(
                "constant",
                "(xor $a #c)",
                "XORI rd=$t ra=$a imm=c",
                "BF target=@l",
            ),
            branch(
                "stack_pointer",
                "(xor $a sp)",
                "XOR rd=$t ra=$a rb=sp",
                "BF target=@l",
            ),
        ];
        // Rules with a result, which only describe what can be told apart.
        let value = |name: &str, first: &str| {
            format!(
                "select {name}\n (maxu $a $b)\n {first} rd=$t ra=$a rb=$b\n \
                 ADD rd=$s ra=$t rb=$b\n SFEQ ra=$s rb=$b\n CMOV rd=$dst ra=$s rb=$b\n\n"
            )
        };
        let values = [
            value("value", "XOR"),
            value("same_value", "AND"),
            // The manual leaves a division by 0 open, so LLVM must not run it early.
            value("effect", "DIVU"),
            // Its result cannot be in the stack pointer.
            value("class", "XOR"),
        ];
        let mut rules = marked(&model, &[rules.concat(), values.concat()].concat());
        let class = rules.rules.iter_mut().find(|rule| rule.name == "class");
        class.unwrap().moves_sp = Some(StackPointer::MustNot);
        let pseudos = super::pseudos(&model, &rules).unwrap();
        let of = |name: &str| &pseudos[name];
        assert_eq!(of("value").opcode, of("same_value").opcode);
        for same in ["opposite", "other_number", "longer"] {
            assert_eq!(of("base").opcode, of(same).opcode, "{same}");
        }
        assert_eq!(of("base").bytes, 12);
        assert_eq!(of("longer").bytes, 16);
        let others = [
            "base",
            "load",
            "flags",
            "constant",
            "stack_pointer",
            "value",
            "effect",
            "class",
        ];
        let different: HashSet<_> = others.map(|name| &of(name).opcode).into_iter().collect();
        assert_eq!(different.len(), others.len(), "{pseudos:?}");
        // The table has the shared opcode, and the size of each rule.
        let mut files = crate::emit(&model, abi.elf.machine, Some(&rules), "").unwrap();
        let table = files.remove("Rules.inc").unwrap();
        for (name, RulePseudo { opcode, bytes }) in &pseudos {
            let row = format!("{{\"{name}\", {opcode}, {bytes}, ");
            assert!(table.contains(&row), "no {row} in {table}");
        }
        // LLVM must not take a size from its own table.
        let text = files.remove("Rules.td").unwrap();
        assert_eq!(text.matches("VBPseudo<0, ").count(), others.len(), "{text}");
        assert_eq!(text.matches("VBPseudo<").count(), others.len(), "{text}");
    }

    /// LLVM measures distances with the pseudo-instruction, so it must have the delay slots
    /// of its last instruction. Only a no-operation is in them after it is expanded.
    #[test]
    fn branches_have_their_delay_slots() {
        let or1k = include_str!("../../../tests/unproved-rules/or1k.rules");
        let lanai = include_str!("../../../tests/unproved-rules/lanai.rules");
        let toymin = include_str!("../../../tests/unproved-rules/toymin.rules");
        for ((machine, abi), rules, slots) in [
            ((isa_or1k::machine(), isa_or1k::abi::abi()), or1k, true),
            ((isa_lanai::machine(), isa_lanai::abi::abi()), lanai, true),
            (
                (toy_isas::toymin::machine(), toy_isas::toymin::abi()),
                toymin,
                false,
            ),
        ] {
            let model = TargetModel::derive(&machine, &abi).unwrap();
            let rules = marked(&model, rules);
            let text = definitions(&model, &rules).unwrap();
            let mut count = 0;
            for definition in text.split("let ").skip(1) {
                let is_branch = definition.contains("isBranch = true");
                let has_slot = definition.contains("DelaySlots = 1");
                assert_eq!(has_slot, slots && is_branch, "{definition}");
                count += usize::from(is_branch);
            }
            assert!(count > 5, "{text}");
        }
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
        let text = definitions(&model, &rules).unwrap();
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
                6,
                "(ins C:$r0, C:$r1, C:$r2, i32imm:$rule, Label:$l0), \"@earlyclobber $t0,$r0 = $t0\">;",
            ),
            (
                "$a",
                // With the copy of `$a`.
                8,
                "(ins C:$r0, C:$r1, i32imm:$rule, Label:$l0), \"@earlyclobber $t0\">;",
            ),
        ];
        for (c, bytes, expected) in cases {
            // C is the class of registers that these instructions can name.
            let text = pseudos("toyshort", &rules(c)).replace("Registers2", "C");
            let expected = format!("def P_BRANCH_SUM : VBPseudo<{bytes}, (outs C:$t0), {expected}");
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

    /// LLVM copies `$a` for this one, or the compiler does after register allocation.
    #[test]
    fn rules_without_a_pseudo_instruction_need_copies_too() {
        let sum = "select add\n  (add $a $b)\n  ADD rd=$a -> $dst rs=$b\n";
        let twice = "select add_twice\n  (add (add $a $b) $c)\n  ADD rd=$a -> $t rs=$b\n  \
             ADD rd=$t -> $dst rs=$c\n";
        let result = |rules: &[&str]| try_pseudos("toyshort", &rules.concat());
        for rule in [sum, twice] {
            assert!(!result(&[rule, COPY_ON_TOYSHORT]).unwrap().contains("def "));
            let error = result(&[rule]).expect_err("the copy is missing");
            assert!(error.contains("no rule copies"), "{error}");
            assert!(error.contains("without another register"), "{error}");
            // No value is in flags between its instructions.
            let with_flags = [COPY_ON_TOYSHORT, "  CMP rs=$dst rb=$dst\n"].concat();
            assert!(result(&[rule, &with_flags]).is_ok());
        }
        // Nothing is copied.
        let fixed = "select add_to_r5\n  (add r5 $b) -> r5\n  ADD rd=r5 -> r5 rs=$b\n";
        assert!(result(&[fixed]).is_ok());
        // Here, `$a` is, because the result has a fixed register.
        let into = "select add_to_r5\n  (add $a $b) -> r5\n  ADD rd=$a -> r5 rs=$b\n";
        assert!(result(&[into, COPY_ON_TOYSHORT]).is_ok());
        let error = result(&[into]).expect_err("the copy is missing");
        assert!(error.contains("copies `r0` to `r5`"), "{error}");
        // `$a` can be in any register, and each needs a copy to any other one.
        let first = "select copy_first\n  (copy r0)\n  MOV rd=$dst rs=r0\n";
        let error = result(&[sum, first]).expect_err("a copy is missing");
        assert!(error.contains("copies `r1` to `r0`"), "{error}");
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

    /// `ADD` and `SUB` both replace `$a`, but only one of them can do so in its register.
    #[test]
    fn a_branch_has_the_bytes_of_its_copies() {
        let copied = "select branch_copied\n  (branch (eq (add $a $b) (sub $a $b)) @l)\n  \
                      ADD rd=$a -> $t rs=$b\n  SUB rd=$a -> $u rs=$b\n  \
                      CMP rs=$t rb=$u\n  BEQ target=@l\n";
        let bytes = |copies: &str| {
            let text = pseudos("toyshort", &[copied, copies].concat());
            let size = text.split("VBPseudo<").nth(1).unwrap();
            size.split(',').next().unwrap().parse::<usize>().unwrap()
        };
        assert_eq!(bytes(COPY_ON_TOYSHORT), 8 + 2);
        // The copy comes before the first instruction, so it can also be one that changes
        // flags. The longest one counts.
        let longer = "select copy_with_flags\n  (copy $a)\n  MOV rd=$dst rs=$a\n  \
                      CMP rs=$dst rb=$dst\n";
        assert_eq!(bytes(&[COPY_ON_TOYSHORT, longer].concat()), 8 + 4);
    }

    /// The compiler can also copy with a rule for nested additions, as if 0 was added
    /// each time, or with one that has its constant first. It takes the cheapest one, but there
    /// is room for the longest one.
    #[test]
    fn a_branch_has_the_bytes_of_copies_by_additions() {
        let mut toys = toy_isas::all().into_iter();
        let (machine, abi) = toys.find(|(m, _)| m.name == "toyshort").unwrap();
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let branch = "select branch_sum\n  (branch (eq (add $a $b) $a) @l)\n  \
                      ADD rd=$a -> $t rs=$b\n  CMP rs=$t rb=$a\n  BEQ target=@l\n";
        let plain = "select plain\n  (add $a #c)\n  if c == 0\n  MOV rd=$dst rs=$a\n";
        // Two instructions, so its size differs from that of `plain`.
        let longer = |pattern: &str, condition: &str| {
            format!(
                "select longer\n  {pattern}\n  if {condition}\n  MOV rd=$dst rs=$a\n  \
                 CMP rs=$dst rb=$dst\n"
            )
        };
        let nested = longer("(add (add $a #c) #d)", "c + d == 0");
        let deeper = longer("(add (add (add $a #c) #d) #e)", "c + d + e == 0");
        let swapped = longer("(add #c $a)", "c == 0");
        let outer_swapped = longer("(add #d (add $a #c))", "c + d == 0");
        // These copy nothing.
        let inner_swapped = longer("(add (add #c $a) #d)", "c + d == 0");
        let not_for_0 = longer("(add (add $a #c) #d)", "c == 5 && d == -5");
        let cases: [(&[&str], _, _); 10] = [
            (&[plain], Some("plain"), Some(6 + 2)),
            (&[plain, &nested], Some("plain"), Some(6 + 4)),
            (&[&nested], Some("longer"), Some(6 + 4)),
            (&[plain, &deeper], Some("plain"), Some(6 + 4)),
            (&[&swapped], Some("longer"), Some(6 + 4)),
            (&[plain, &outer_swapped], Some("plain"), Some(6 + 4)),
            (&[plain, &inner_swapped], Some("plain"), Some(6 + 2)),
            (&[&inner_swapped], None, None),
            (&[plain, &not_for_0], Some("plain"), Some(6 + 2)),
            (&[&not_for_0], None, None),
        ];
        for (copies, uses, bytes) in cases {
            let rules = marked(&model, &[&[branch], copies].concat().concat());
            let found = super::pseudos(&model, &rules);
            let found = found.map(|pseudos| pseudos["branch_sum"].bytes);
            match bytes {
                Some(bytes) => assert_eq!(found, Ok(bytes), "{copies:?}"),
                None => assert!(matches!(found, Err(Refusal::MissingCopy(_))), "{copies:?}"),
            }
            // What the compiler takes for a copy when it expands the branch.
            let compiler = Compiler::new(&model, &rules).unwrap();
            let names: Vec<_> = compiler.rules().map(|rule| &*rule.name).collect();
            let registers = compiler.representatives();
            let copy = Tree::Value(Register::Physical(registers[0]));
            let free = Free::Only(vec![], Stage::DuringExpansion);
            let all = vec![true; names.len()];
            let to = Some(registers[1]);
            let answer = compiler.select(&all, copy, 0, None, to, &free).unwrap();
            let used: Vec<_> = answer
                .used
                .iter()
                .map(|index| names[index.unwrap()])
                .collect();
            assert_eq!(used, Vec::from_iter(uses), "{copies:?}");
            assert_eq!(answer.failed.is_empty(), uses.is_some(), "{copies:?}");
        }
    }

    /// The old value is copied to the fixed register before the addition reads `$a` and
    /// `$b`. LLVM only knows that the pseudo-instruction changes this register at its end,
    /// so without a class of their own, it could choose it for them.
    #[test]
    fn keeps_operands_out_of_a_fixed_result() {
        let (machine, abi) = (isa_arm::machine(), isa_arm::abi::aapcs32());
        let mut model = TargetModel::derive(&machine, &abi).unwrap();
        let rules = "select copy\n (copy $a)\n MOV_R rd=$dst rm=$a\n\
                     select add_fixed\n (add $a $b) -> r5\n MOV_I rd=$t imm=0\n \
                     CMP_R rn=$t rm=$t\n ADD_R_COND rd=$t -> r5 rn=$a rm=$b cond=eq\n";
        let rules = marked(&model, rules);
        let mut files = crate::emit(&model, abi.elf.machine, Some(&rules), "").unwrap();
        let pseudos = files.remove("Rules.td").unwrap();
        let operands = pseudos.split("(ins ").nth(1).unwrap();
        let (class, rest) = operands.split_once(":$r0, ").unwrap();
        assert!(
            rest.starts_with(&format!("{class}:$r1, i32imm:$rule)")),
            "{pseudos}"
        );
        let target = files.remove("Target.td").unwrap();
        let class = target.split(&format!("def {class} ")).nth(1).unwrap();
        let class = class.split(';').next().unwrap();
        assert!(!class.contains("R_R5,"), "{class}");
        assert!(class.contains("R_R4, R_R6,"), "{class}");

        // If an operand can be nowhere else, the rule can never work.
        let forms = &model.syntax.forms;
        let add = forms.iter().position(|form| form.form.name == "ADD_R_COND");
        let operands = &forms[add.unwrap()].operands;
        let rm = operands.iter().position(|o| o.operand.name == "rm");
        let registers = &mut model.instructions[add.unwrap()].operands[rm.unwrap()].registers;
        registers.retain(|(number, _)| *number == 5);
        let error = crate::emit(&model, abi.elf.machine, Some(&rules), "")
            .err()
            .unwrap();
        assert!(error.contains("no register can hold `$b`"), "{error}");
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
        let mut files = crate::emit(&model, abi.elf.machine, Some(&rules), "").unwrap();
        // C is the class of the registers that a rule can be given. Other
        // values are only in allocatable ones, unless the result replaces them.
        let pseudos = definitions(&model, &rules).unwrap();
        let pseudos = pseudos.replace("Registers2", "C");
        let target = files.remove("Target.td").unwrap();
        let class = target.split("def Registers2 ").nth(1).unwrap();
        assert!(class.split(';').next().unwrap().contains("R_SP"));
        let expected = [
            // Without the condition, the result could replace `$a`.
            (
                &pseudos,
                "def P_PRODUCT : VBPseudo<12, (outs C:$dst), (ins C:$r0, C:$r1, i32imm:$rule), \
                 \"@earlyclobber $dst\">;",
            ),
            // The result starts as a copy of `$t`, which must not overwrite `$b`.
            (
                &pseudos,
                "def P_SUM : VBPseudo<16, (outs C:$dst, C:$t0), \
                 (ins C:$r0, C:$r1, i32imm:$rule), \"@earlyclobber $dst,@earlyclobber $t0\">;",
            ),
            // The copy of `$c` must not overwrite `$d`, and the first factor needs
            // a register of its own.
            (
                &pseudos,
                "def P_CONDITIONAL_PRODUCT : VBPseudo<8, (outs C:$dst), \
                 (ins C:$r0, C:$r1, C:$r2, C:$r3, i32imm:$rule), \"@earlyclobber $dst\">;",
            ),
            // Two results that replace one value have a register each.
            (
                &pseudos,
                "def P_TWO_OF_ONE : VBPseudo<12, (outs C:$dst, GPR:$t0), \
                 (ins C:$r0, C:$r1, C:$r2, C:$r3, i32imm:$rule), \
                 \"@earlyclobber $dst,@earlyclobber $t0\">;",
            ),
            // `$dst` replaces `$t`, but must differ from it as a factor.
            (
                &pseudos,
                "def P_SQUARE : VBPseudo<12, (outs C:$dst, C:$t0), \
                 (ins C:$r0, C:$r1, i32imm:$rule), \"@earlyclobber $dst,@earlyclobber $t0\">;",
            ),
            // The copy of the stack pointer must not overwrite `$a` or `$b`.
            (
                &pseudos,
                "def P_SUM_OR_SP : VBPseudo<8, (outs C:$dst), \
                 (ins C:$r0, C:$r1, i32imm:$rule), \"@earlyclobber $dst\">;",
            ),
            // TableGen refuses a space after the comma.
            (
                &pseudos,
                "def P_IS_ZERO_HIGH : VBPseudo<16, (outs C:$dst, GPR:$t0, GPR:$t1), \
                 (ins C:$r0, C:$r1, i32imm:$rule), \"@earlyclobber $t0,@earlyclobber $t1\">;",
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
        let mut files = crate::emit(&model, abi.elf.machine, Some(&rules), "").unwrap();
        let text = files.remove("Rules.td").unwrap();
        assert!(text.contains(":$dst, GPR:$t0), (ins"), "{text}");
    }

    /// The work list predicts what the compiler chooses, so both need one order.
    #[test]
    fn the_table_has_the_order_of_the_work_list() {
        let mut toys = toy_isas::all().into_iter();
        let toy = toys.find(|(machine, _)| machine.name == "toyflags");
        let (machine, abi) = toy.unwrap();
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let rules = include_str!("../../../tests/unproved-rules/toyflags.rules");
        // The last one wins, because it needs fewer cycles.
        let twice = "select twice\n  (add (add $a $a) $b)\n  ADD rd=$t ra=$a rb=$a\n  \
                     ADD rd=$u ra=$t rb=$b\n  ADD rd=$dst ra=$u rb=$t\n";
        let once = "select once\n  (add (add $a $a) $b)\n  ADD rd=$t ra=$a rb=$a\n  \
                    ADD rd=$dst ra=$t rb=$b\n";
        let rules = format!("{rules}\n\n{twice}\n\n{once}");
        let rules = marked(&model, &rules);
        let mut files = crate::emit(&model, abi.elf.machine, Some(&rules), "").unwrap();
        let text = files.remove("Rules.inc").unwrap();
        let table = text
            .lines()
            .find(|line| line.starts_with("constexpr Rule "));
        let table = table.unwrap();

        let compiler = Compiler::new(&model, &rules).unwrap();
        let names: Vec<_> = compiler.rules().map(|rule| &*rule.name).collect();
        let place = |name: &str| names.iter().position(|other| *other == name);
        assert!(place("once") < place("twice"), "{names:?}");
        let places = names
            .iter()
            .map(|name| table.find(&format!("{{\"{name}\", ")));
        let places = places.collect::<Option<Vec<_>>>().expect("all are there");
        assert!(places.is_sorted(), "{names:?}\n{table}");
    }

    /// The numbers are calculated by hand.
    #[test]
    fn the_numbers_of_a_rule_are_in_the_table() {
        let (machine, abi) = (isa_arm::machine(), isa_arm::abi::aapcs32());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let rules = "
            select one
              (sub (sub $a 1) $a)
              MUL rd=$t rm=$a rs=$a
              SUBS_R rd=$dst rn=$t rm=$a

            select other
              (sub $a $b)
              UMULL rdlo=$t rdhi=$dst rm=$a rs=$b

            rewrite another
              (add $a $a)
              (shl $a 1)

            select pool
              (eq $a $b)
              LDR_I_PCREL rd=$t offset=pool(0x12345)
              CMP_R rn=$a rm=$t
              MOV_I_COND rd=$a -> $dst imm=1 cond=eq

            select copy
              (copy $a)
              MOV_R rd=$dst rm=$a
            ";
        let rules = marked(&model, rules);
        let mut files = crate::emit(&model, abi.elf.machine, Some(&rules), "").unwrap();
        let text = files.remove("Rules.inc").unwrap();
        // The compiler reads the numbers by these names.
        let header = &files["Rules.h"];
        let fields = header.split("struct RuleCost {").nth(1).unwrap();
        let fields = fields.split("};").next().unwrap().lines();
        let fields = fields.filter_map(|line| line.trim().strip_prefix("uint")?.split_once(' '));
        let fields: Vec<_> = fields.map(|(_, name)| name.trim_end_matches(';')).collect();
        let names = "Covered Fixed Cycles Overwritten Registers Bytes Flags Position";
        assert_eq!(fields.join(" "), names);
        for (name, numbers) in [
            ("one", "{3, 2, 4, 0, 0, 8, 4, 0}"),
            ("other", "{1, 0, 4, 0, 1, 4, 0, 1}"),
            ("another", "{1, 1, 0, 0, 0, 0, 0, 2}"),
            // It replaces `$a`. With the word near the code.
            ("pool", "{1, 0, 5, 1, 1, 16, 4, 3}"),
        ] {
            let row = text.split(&format!("{{\"{name}\", ")).nth(1).unwrap();
            // A row ends with its numbers.
            let end = row.split("}}").next().unwrap();
            assert!(format!("{end}}}").ends_with(numbers), "{name}: {row}");
        }
        // LLVM only gets the size of the instructions.
        assert!(text.contains("{\"pool\", P_RULE0, 12, "), "{text}");
    }

    /// The compiler marks these as dead. The branch reads only one of four flags.
    #[test]
    fn unread_registers_are_in_the_table() {
        let mut toys = toy_isas::all().into_iter();
        let toy = toys.find(|(machine, _)| machine.name == "toyflags");
        let (machine, abi) = toy.unwrap();
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let rule = "select equal\n  (branch (eq $a $b) @l)\n  CMP ra=$a rb=$b\n  BEQ target=@l\n";
        let rules = marked(&model, rule);
        let mut files = crate::emit(&model, abi.elf.machine, Some(&rules), "").unwrap();
        let text = files.remove("Rules.inc").unwrap();
        let flags = "{R_FLAG_N, R_FLAG_C, R_FLAG_V}";
        let array = text
            .lines()
            .find(|line| line.contains(&format!("] = {flags};")));
        let array = array.unwrap_or_else(|| panic!("no {flags} in {text}"));
        let name = array.split([' ', '[']).nth(2).unwrap();
        let steps = text.lines().find(|line| line.contains("RuleStep "));
        let steps = steps.unwrap();
        // Each ends with the flags that it writes and nobody reads, and those that it never
        // reads although LLVM's description says so.
        assert!(steps.contains(&format!(", {name}, {{}}}}, {{")), "{steps}");
        assert!(steps.ends_with(", {}, {}}};"), "{steps}");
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
                .pseudo
                .is_some()
        );
        let mut files = crate::emit(&model, abi.elf.machine, Some(&rules), "").unwrap();
        let text = files.remove("Rules.inc").unwrap();
        // $dst (slot 2) with $a and $b, and $t (slot 3) with $dst.
        for (written, other) in [(2, 0), (2, 1), (3, 2)] {
            let row = format!("{{{{false, {written}}}, {{false, {other}}}, {{false, 255}}}}");
            assert!(text.contains(&row), "no {row} in {text}");
        }
    }

    /// The stack pointer keeps its value for every instruction that reads it, also if the
    /// pattern does not name it.
    #[test]
    fn a_stack_pointer_that_an_operand_reads_is_in_the_table() {
        let (machine, abi) = (isa_arm::machine(), isa_arm::abi::aapcs32());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        // The result ($dst, slot 1) replaces `$a` (slot 0).
        let cases = [
            "CMP_R rn=$a rm=$a\n MOV_R_COND rd=$a -> $dst rm=sp cond=ne",
            // This one needs no pseudo-instruction.
            "UMLAL rdlo=$a -> $dst rdhi=$a -> $high rm=sp rs=$a",
            // LLVM copies `$a` before the first instruction of a pseudo-instruction.
            "CMP_R rn=sp rm=sp\n MOV_R_COND rd=$a -> $dst rm=$a cond=ne",
        ];
        for steps in cases {
            let copy = "select copy\n (copy $a)\n MOV_R rd=$dst rm=$a\n";
            let rules = marked(
                &model,
                &format!("select replaced\n (copy $a)\n {steps}\n{copy}"),
            );
            let mut files = crate::emit(&model, abi.elf.machine, Some(&rules), "").unwrap();
            let text = files.remove("Rules.inc").unwrap();
            let sp = names::register_of(&model, model.abi.registers.stack_pointer).unwrap();
            let row = format!("{{{{false, 1}}, {{true, {sp}}}, {{false, 0}}}}");
            assert!(text.contains(&row), "{steps}: no {row} in {text}");
        }
    }
}
