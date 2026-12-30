//! Makes rules with one instruction, and leaves out those that are wrong for a few
//! inputs.
//!
//! Nothing here decides that a rule is right. It must only never leave out a right
//! one that it can write. So whatever it cannot run, it keeps.
use std::collections::BTreeSet;

use isa_abi::elf::Formula;
use isa_spec::{isa_specification::ArchitecturalRegister, syntax::OperandKind};
use model::{Destination, InstructionModel, TargetModel, Write};
use rules::{
    Action, Node, Operand, Place, PoolValue, RESULT, Rule, Step, check, number::Number,
    pool_address, select::holds_numbers, unusable,
};

use crate::{
    numbers::{Template, literals, named_numbers, parts, templates},
    pattern::{CONSTANTS, Kind, LABEL, Pattern, REGISTERS, SYMBOL, Shape},
    trial::Trials,
};

/// One way to fill an operand.
pub struct Choice {
    pub operand: Operand,
    /// Which of the pattern's names it uses, and which values of an earlier
    /// instruction.
    pub uses: Names,
    /// Whether it receives the result.
    pub is_result: bool,
    /// Which constant the number comes from.
    pub template: Option<(usize, Template)>,
}

/// A set of names, one bit for each.
pub type Names = u16;

/// The bits in [`Names`].
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Name {
    Register(usize),
    Constant(usize),
    Symbol,
    /// Memory, for an instruction that loads.
    Memory,
    /// A value that the first instruction has left in a register for the second.
    Between(usize),
}

impl Name {
    pub const fn bit(self) -> Names {
        1 << match self {
            Self::Register(index) => index,
            Self::Constant(index) => 4 + index,
            Self::Symbol => 8,
            Self::Memory => 9,
            Self::Between(index) => 10 + index,
        }
    }
}

/// Names for the values between two instructions. If the first one writes more
/// registers, nothing uses the others.
pub const BETWEEN: [&str; 2] = ["t1", "t2"];

/// Which instruction of a rule it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Position {
    Only,
    FirstOfTwo,
    SecondOfTwo,
}

/// Everything that a pattern of this shape has, which the instructions must use.
pub fn needed(shape: Shape) -> Names {
    let registers = (0..shape.registers).map(Name::Register);
    let constants = (0..shape.constants).map(Name::Constant);
    let others = [
        (shape.has_symbol, Name::Symbol),
        (shape.kind == Kind::Load, Name::Memory),
    ];
    let others = others.into_iter().filter(|(has, _)| *has);
    let all = registers
        .chain(constants)
        .chain(others.map(|(_, name)| name));
    all.map(Name::bit).fold(0, |a, b| a | b)
}

/// Registers that an instruction reads without an operand for them, besides those
/// that never change.
pub fn implicit_reads(
    model: &TargetModel,
    form: usize,
) -> impl Iterator<Item = ArchitecturalRegister> {
    let implicit = model.instructions[form].implicit.iter();
    let read = implicit.filter(|(register, access)| {
        access.read && model.abi.registers.constant(*register).is_none()
    });
    read.map(|(register, _)| *register)
}

/// What an instruction can be compared with, or `None` if no pattern of one
/// operation can be the same.
pub fn kind(model: &TargetModel, form: usize, position: Position) -> Option<Kind> {
    let facts = &model.instructions[form];
    // Nobody knows what is in them, unless an earlier instruction wrote it.
    let is_unknown =
        position != Position::SecondOfTwo && implicit_reads(model, form).next().is_some();
    let mut kinds = model.syntax.forms[form].operands.iter();
    let is_skipped = kinds.any(|operand| {
        // Rules cannot name lists. An explicit rotation is another encoding of a
        // number, which the form without one has too.
        matches!(
            operand.operand.kind,
            OperandKind::RegisterList | OperandKind::ExplicitRotation { .. }
        )
    });
    if is_unknown || is_skipped || unusable(model, form).is_some() {
        return None;
    }
    match (&facts.transfer, &facts.memory[..]) {
        (Some(_), []) => label(facts).map(|_| Kind::Branch),
        (None, []) => Some(Kind::Value),
        (None, [memory]) if memory.write => Some(Kind::Store),
        (None, [_]) if pool(model, form).is_some() => Some(Kind::Value),
        (None, [_]) => Some(Kind::Load),
        _ => None,
    }
}

/// The operand with the target of a conditional jump.
pub fn label(facts: &InstructionModel) -> Option<usize> {
    let transfer = facts.transfer.as_ref()?;
    match transfer.target {
        Destination::Label(target) | Destination::Absolute(target) if transfer.conditional => {
            Some(target)
        }
        _ => None,
    }
}

/// The operand that points to a word near the code.
pub fn pool(model: &TargetModel, form: usize) -> Option<usize> {
    let mut operands = 0..model.instructions[form].operands.len();
    operands.find(|operand| pool_address(model, form, *operand).is_some())
}

/// Every way to fill one operand for patterns of a shape.
pub fn choices(
    model: &TargetModel,
    form: usize,
    index: usize,
    shape: Shape,
    position: Position,
) -> Vec<Choice> {
    let facts = &model.instructions[form].operands[index];
    let resolved = &model.syntax.forms[form].operands[index];
    let plain = |operand, uses: Option<Name>| Choice {
        operand,
        uses: uses.map_or(0, Name::bit),
        is_result: false,
        template: None,
    };
    if resolved.operand.kind == OperandKind::Register {
        let mut inputs = vec![None];
        if facts.access.needs_old_value() {
            let named = facts.registers.iter().map(|(_, register)| *register);
            let known = named.filter(|r| model.abi.registers.constant(*r).is_some());
            let known = known.map(|register| (Place::Fixed(register), None));
            let names = (0..shape.registers).map(|register| {
                let place = Place::Virtual(REGISTERS[register].into());
                (place, Some(Name::Register(register)))
            });
            let between = BETWEEN.iter().enumerate().map(|(index, name)| {
                let place = Place::Virtual((*name).into());
                (place, Some(Name::Between(index)))
            });
            let between = between.filter(|_| position == Position::SecondOfTwo);
            inputs = names.chain(between).chain(known).map(Some).collect();
        }
        let mut outputs = vec![None];
        if facts.access.write != Write::Never {
            outputs = match position {
                Position::FirstOfTwo => between(model, form, index),
                // What it writes besides the result is not used.
                _ => vec![Some(Place::Virtual(format!("unused{index}")))],
            };
            let has_value = matches!(shape.kind, Kind::Value | Kind::Load);
            if position != Position::FirstOfTwo && has_value {
                outputs.push(Some(Place::Virtual(RESULT.into())));
            }
        }
        let all = inputs.iter().flat_map(|input| {
            outputs.iter().map(move |output| Choice {
                is_result: *output == Some(Place::Virtual(RESULT.into())),
                ..plain(
                    Operand::Register {
                        input: input.as_ref().map(|(place, _)| place.clone()),
                        output: output.clone(),
                    },
                    input.as_ref().and_then(|(_, name)| *name),
                )
            })
        });
        return all.collect();
    }

    let symbol = |operator: &Option<String>, symbol: &str| Operand::Symbol {
        operator: operator.clone(),
        symbol: symbol.into(),
    };
    if label(&model.instructions[form]) == Some(index) {
        return vec![plain(symbol(&None, LABEL), None)];
    }
    if pool(model, form) == Some(index) {
        let name = CONSTANTS[0].to_owned();
        return match (shape.has_symbol, shape.constants) {
            (true, _) => vec![plain(
                Operand::Pool(PoolValue::Symbol(SYMBOL.into())),
                Some(Name::Symbol),
            )],
            (false, 1) => vec![plain(
                Operand::Pool(PoolValue::Number(Number::Constant(name))),
                Some(Name::Constant(0)),
            )],
            _ => vec![],
        };
    }
    let mut all = vec![];
    if shape.has_symbol {
        let relocations = facts
            .relocations
            .iter()
            .map(|r| &model.abi.elf.relocations[*r]);
        let absolute = relocations.filter(|r| r.formula != Formula::SameAsHighPart);
        let operators: BTreeSet<_> = absolute.map(|r| r.operator.clone()).collect();
        let operators = operators.iter();
        all.extend(operators.map(|o| plain(symbol(o, SYMBOL), Some(Name::Symbol))));
    }
    let numbers = literals(resolved).into_iter().map(Number::Literal);
    all.extend(numbers.map(|number| plain(Operand::Number(number), None)));
    let prefix = &model.syntax.syntax.immediate_prefix;
    let is_named = matches!(resolved.operand.kind, OperandKind::Names(_));
    if is_named && named_numbers(resolved, prefix).next().is_none() {
        // Its names are no numbers, so none comes from a constant.
        return all;
    }
    for (constant, name) in CONSTANTS.iter().enumerate().take(shape.constants) {
        for template in templates(name, resolved) {
            let number = template.number.clone();
            let operand = match is_named {
                true => Operand::Named(number),
                false => Operand::Number(number),
            };
            all.push(Choice {
                template: Some((constant, template)),
                ..plain(operand, Some(Name::Constant(constant)))
            });
        }
    }
    if position != Position::Only {
        for (used, number) in parts(&CONSTANTS[..shape.constants], resolved) {
            let used = used.into_iter().map(Name::Constant);
            let operand = match is_named {
                true => Operand::Named(number),
                false => Operand::Number(number),
            };
            all.push(Choice {
                uses: used.map(Name::bit).fold(0, |all, bit| all | bit),
                ..plain(operand, None)
            });
        }
    }
    all
}

/// Where the first of two instructions can leave what an operand gets. If it writes
/// flags, only these may matter, so the rest can go to a register that never changes.
fn between(model: &TargetModel, form: usize, index: usize) -> Vec<Option<Place>> {
    let facts = &model.instructions[form];
    let is_written = |index: &usize| facts.operands[*index].access.write != Write::Never;
    let name = BETWEEN.get((0..index).filter(is_written).count());
    let name = name.map_or(format!("unused{index}"), |name| (*name).into());
    let mut places = vec![Some(Place::Virtual(name))];
    if facts.implicit.iter().any(|(_, a)| a.write != Write::Never) {
        let named = facts.operands[index].registers.iter();
        let mut named = named.map(|(_, register)| *register);
        let constant = named.find(|r| model.abi.registers.constant(*r).is_some());
        places.extend(constant.map(|register| Some(Place::Fixed(register))));
    }
    places
}

/// Gives `keep` a rule for each pattern that one instruction of a form may do, with
/// the pattern's number. All patterns have this shape. Without `trials`, it keeps
/// every one. Returns how many choices of operands there were.
pub fn rules(
    model: &TargetModel,
    form: usize,
    shape: Shape,
    patterns: &[(usize, &Pattern)],
    mut trials: Option<&mut Trials>,
    keep: &mut impl FnMut(usize, Rule),
) -> usize {
    if kind(model, form, Position::Only) != Some(shape.kind) {
        return 0;
    }
    let operands = 0..model.syntax.forms[form].operands.len();
    let choices: Vec<_> = operands
        .map(|index| choices(model, form, index, shape, Position::Only))
        .collect();
    let mut count = 0;
    combine(&choices, &mut vec![], &mut |chosen| {
        let used = chosen.iter().fold(0, |used, choice| used | choice.uses);
        let wanted = needed(shape) & !Name::Memory.bit();
        if used != wanted || !has_result(shape, chosen) {
            return;
        }
        let step = Step {
            form,
            operands: chosen.iter().map(|c| c.operand.clone()).collect(),
        };
        // The ISA can refuse a number that the operand has bits for.
        if holds_numbers(model, &step, None) != Ok(true) {
            return;
        }
        count += 1;
        let mut conditions = chosen.iter().filter_map(|c| c.template.as_ref());
        let condition = conditions.find_map(|(_, template)| template.condition.clone());
        // The assembler and linker fill in addresses, which only the tester does.
        let has_address = chosen
            .iter()
            .any(|c| matches!(c.operand, Operand::Pool(_)) || c.uses == Name::Symbol.bit());
        let possible = match &mut trials {
            Some(trials) if !has_address => {
                trials.possible(shape, chosen, &step, condition.as_ref(), patterns)
            }
            _ => patterns.to_vec(),
        };
        for (index, pattern) in possible {
            let Node::Operation(operation, _) = pattern.node else {
                unreachable!("every pattern is an operation");
            };
            let form = &model.syntax.forms[form].form.name;
            let rule = Rule {
                name: format!("{}_{}", operation.name(), form.to_lowercase()),
                pattern: pattern.node.clone(),
                into: None,
                condition: condition.clone(),
                action: Action::Select(vec![step.clone()]),
            };
            if check(model, &rule).is_ok() {
                keep(index, rule);
            }
        }
    });
    count
}

/// Calls `visit` with every combination of one choice for each operand.
pub fn combine<'c>(
    choices: &'c [Vec<Choice>],
    chosen: &mut Vec<&'c Choice>,
    visit: &mut impl FnMut(&[&'c Choice]),
) {
    let Some(next) = choices.get(chosen.len()) else {
        return visit(chosen);
    };
    for choice in next {
        chosen.push(choice);
        combine(choices, chosen, visit);
        chosen.pop();
    }
}

/// Whether exactly one operand gets the result, if the pattern has one.
pub fn has_result(shape: Shape, chosen: &[&Choice]) -> bool {
    let results = chosen.iter().filter(|choice| choice.is_result).count();
    results == usize::from(matches!(shape.kind, Kind::Value | Kind::Load))
}

#[cfg(test)]
mod tests {
    use rules::{
        number::Constants,
        test::{Failure, test},
    };

    use super::*;
    use crate::pattern::patterns;

    /// The random tester must find an example against everything that the trials
    /// leave out. Otherwise the search would miss rules.
    fn check(isa: (isa_spec::machine::Machine, isa_abi::Abi)) {
        let model = TargetModel::derive(&isa.0, &isa.1).unwrap();
        let patterns = patterns();
        let mut trials = Trials::new(&model);
        let mut shapes: Vec<_> = patterns.iter().map(|pattern| pattern.shape).collect();
        shapes.dedup();
        let mut tested = 0;
        for form in 0..model.syntax.forms.len() {
            for (index, shape) in shapes.iter().enumerate() {
                if shapes[..index].contains(shape) {
                    continue;
                }
                let same = patterns.iter().enumerate();
                let same: Vec<_> = same.filter(|(_, p)| p.shape == *shape).collect();
                let mut kept = vec![];
                let mut keep = |index, rule: Rule| kept.push((index, rule));
                rules(&model, form, *shape, &same, Some(&mut trials), &mut keep);
                let mut check = |index: usize, rule: Rule| {
                    // Rules that shift only by 0 are left out on purpose.
                    let Node::Operation(_, operands) = &rule.pattern else {
                        unreachable!("every pattern is an operation");
                    };
                    let is_useless = patterns[index].has_distance
                        && match operands.last() {
                            Some(Node::Constant(name)) => (1..32).all(|distance| {
                                let constants = Constants::from([(name.clone(), distance)]);
                                !rule.applies(&model, &constants).unwrap()
                            }),
                            _ => false,
                        };
                    if kept.contains(&(index, rule.clone())) {
                        assert!(!is_useless, "{}", rule.text(&model));
                        return;
                    }
                    tested += 1;
                    let answer = test(&model, &rule, 1000);
                    let text = rule.text(&model);
                    assert!(
                        is_useless || matches!(answer, Err(Failure::Example(_))),
                        "{answer:?} {text}"
                    );
                };
                rules(&model, form, *shape, &same, None, &mut check);
            }
        }
        assert!(tested > 5000, "{tested}");
    }

    #[test]
    fn leaves_out_only_wrong_rules() {
        // They differ in byte order, flags, and registers that are read and written.
        check((toy_isas::toymin::machine(), toy_isas::toymin::abi()));
        check((toy_isas::toyshort::machine(), toy_isas::toyshort::abi()));
    }
}
