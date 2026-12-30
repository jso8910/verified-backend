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
    Action, Node, Operand, Place, PoolValue, RESULT, Rule, Step, check,
    number::{Number, NumberOperator},
    pool_address,
    select::holds_numbers,
    unusable,
};

use crate::{
    numbers::{Template, literals, named_numbers, templates},
    pattern::{CONSTANTS, Kind, LABEL, Pattern, REGISTERS, SYMBOL, Shape},
    trial::Trials,
};

/// One way to fill an operand.
pub struct Choice {
    pub operand: Operand,
    /// Which of the pattern's names it uses.
    uses: Option<Name>,
    /// Whether it receives the result.
    is_result: bool,
    /// Which constant the number comes from.
    pub template: Option<(usize, Template)>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Name {
    Register(usize),
    Constant(usize),
    Symbol,
}

/// What an instruction can be compared with, or `None` if no pattern of one
/// operation can be the same.
fn kind(model: &TargetModel, form: usize) -> Option<Kind> {
    let facts = &model.instructions[form];
    let is_variable = |r: ArchitecturalRegister| model.abi.registers.constant(r).is_none();
    let mut implicit = facts.implicit.iter();
    // A rule with one instruction does not know what is in them.
    let is_unknown = implicit.any(|(register, access)| access.read && is_variable(*register));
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
fn pool(model: &TargetModel, form: usize) -> Option<usize> {
    let mut operands = 0..model.instructions[form].operands.len();
    operands.find(|operand| pool_address(model, form, *operand).is_some())
}

/// Every way to fill one operand for patterns of a shape.
fn choices(model: &TargetModel, form: usize, index: usize, shape: Shape) -> Vec<Choice> {
    let facts = &model.instructions[form].operands[index];
    let resolved = &model.syntax.forms[form].operands[index];
    let plain = |operand, uses| Choice {
        operand,
        uses,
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
            inputs = names.chain(known).map(Some).collect();
        }
        let mut outputs = vec![None];
        if facts.access.write != Write::Never {
            // What it writes besides the result is not used.
            outputs = vec![Some(format!("unused{index}"))];
            if matches!(shape.kind, Kind::Value | Kind::Load) {
                outputs.push(Some(RESULT.into()));
            }
        }
        let all = inputs.iter().flat_map(|input| {
            outputs.iter().map(move |output| Choice {
                is_result: output.as_deref() == Some(RESULT),
                ..plain(
                    Operand::Register {
                        input: input.as_ref().map(|(place, _)| place.clone()),
                        output: output.clone().map(Place::Virtual),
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
    all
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
    if kind(model, form) != Some(shape.kind) {
        return 0;
    }
    let operands = 0..model.syntax.forms[form].operands.len();
    let choices: Vec<_> = operands
        .map(|index| choices(model, form, index, shape))
        .collect();
    let mut count = 0;
    combine(&choices, &mut vec![], &mut |chosen| {
        if !uses_all(shape, chosen) {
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
        let templates = chosen.iter().filter_map(|c| c.template.as_ref());
        let conditions = templates.filter_map(|(_, template)| template.condition.clone());
        let condition = conditions
            .reduce(|a, b| Number::Binary(NumberOperator::Both, Box::new(a), Box::new(b)));
        // The assembler and linker fill in addresses, which only the tester does.
        let has_address = chosen
            .iter()
            .any(|c| matches!(c.operand, Operand::Pool(_)) || c.uses == Some(Name::Symbol));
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
                moves_sp: None,
            };
            if check(model, &rule).is_ok() {
                keep(index, rule);
            }
        }
    });
    count
}

/// Calls `visit` with every combination of one choice for each operand.
fn combine<'c>(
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

/// Every operation depends on all of its operands, and has one result at most.
fn uses_all(shape: Shape, chosen: &[&Choice]) -> bool {
    let results = chosen.iter().filter(|choice| choice.is_result).count();
    let wanted = usize::from(matches!(shape.kind, Kind::Value | Kind::Load));
    let uses = |name| chosen.iter().any(|choice| choice.uses == Some(name));
    results == wanted
        && (0..shape.registers).all(|register| uses(Name::Register(register)))
        && (0..shape.constants).all(|constant| uses(Name::Constant(constant)))
        && (!shape.has_symbol || uses(Name::Symbol))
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
        // It can replace a register that never changes.
        check((toy_isas::toymixed::machine(), toy_isas::toymixed::abi()));
    }
}
