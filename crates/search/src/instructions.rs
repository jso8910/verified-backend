//! Makes rules with one instruction, and leaves out those that are wrong for a few
//! inputs.
//!
//! Nothing here decides that a rule is right. It must only never leave out a right
//! one that it can write. So whatever it cannot run, it keeps.
use std::collections::BTreeSet;

use isa_abi::elf::Formula;
use isa_spec::{isa_specification::ArchitecturalRegister, syntax::OperandKind};
use model::{InstructionModel, TargetModel, Write};
use rules::{
    Action, Node, Operand, Place, PoolValue, RESULT, Rule, Step, label_of, number::Number,
    pool_address, refusal, select::holds_numbers, unusable,
};

use crate::{
    numbers::{Template, all_of, literals, named_numbers, parts, templates},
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
pub fn kind(model: &TargetModel, form: usize, position: Position) -> Result<Option<Kind>, String> {
    let facts = &model.instructions[form];
    // Nobody knows what is in them, unless an earlier instruction wrote it.
    let is_unknown =
        position != Position::SecondOfTwo && implicit_reads(model, form).next().is_some();
    if is_unknown || is_repeated(model, form) || unusable(model, form)?.is_some() {
        return Ok(None);
    }
    Ok(match (&facts.transfer, &facts.memory[..]) {
        (Some(_), []) => label(facts).map(|_| Kind::Branch),
        (None, []) => Some(Kind::Value),
        (None, [memory]) if memory.write => Some(Kind::Store),
        (None, [_]) if pool(model, form).is_some() => Some(Kind::Value),
        (None, [_]) => Some(Kind::Load),
        _ => None,
    })
}

/// Whether an operand is another encoding of a number, which the form without it has too.
pub fn is_repeated(model: &TargetModel, form: usize) -> bool {
    let mut operands = model.syntax.forms[form].operands.iter();
    operands.any(|o| matches!(o.operand.kind, OperandKind::ExplicitRotation { .. }))
}

/// The operand with the target of a conditional jump.
pub fn label(facts: &InstructionModel) -> Option<usize> {
    let transfer = facts.transfer.as_ref()?;
    label_of(transfer).ok().filter(|_| transfer.conditional)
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
/// every one. Returns how many choices of operands there were. An error means that a
/// question about the target has no answer.
pub fn rules(
    model: &TargetModel,
    form: usize,
    shape: Shape,
    patterns: &[(usize, &Pattern)],
    mut trials: Option<&mut Trials>,
    keep: &mut impl FnMut(usize, Rule),
) -> Result<usize, String> {
    let name = &model.syntax.forms[form].form.name;
    let explain = |error| format!("{name}: {error}");
    if kind(model, form, Position::Only).map_err(explain)? != Some(shape.kind) {
        return Ok(0);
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
            return Ok(());
        }
        let step = Step {
            form,
            operands: chosen.iter().map(|c| c.operand.clone()).collect(),
        };
        // The ISA can refuse a number that the operand has bits for.
        if !holds_numbers(model, &step, None).map_err(explain)? {
            return Ok(());
        }
        count += 1;
        let templates = chosen.iter().filter_map(|c| c.template.as_ref());
        let conditions = templates.filter_map(|(_, template)| template.condition.clone());
        let condition = all_of(conditions);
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
            let rule = Rule {
                name: format!("{}_{}", operation.name(), name.to_lowercase()),
                pattern: pattern.node.clone(),
                into: None,
                condition: condition.clone(),
                action: Action::Select(vec![step.clone()]),
                moves_sp: None,
            };
            if refusal(model, &rule).map_err(explain)?.is_none() {
                keep(index, rule);
            }
        }
        Ok(())
    })?;
    Ok(count)
}

/// Calls `visit` with every combination of one choice for each operand, until it fails.
pub fn combine<'c>(
    choices: &'c [Vec<Choice>],
    chosen: &mut Vec<&'c Choice>,
    visit: &mut impl FnMut(&[&'c Choice]) -> Result<(), String>,
) -> Result<(), String> {
    let Some(next) = choices.get(chosen.len()) else {
        return visit(chosen);
    };
    for choice in next {
        chosen.push(choice);
        combine(choices, chosen, visit)?;
        chosen.pop();
    }
    Ok(())
}

/// Whether exactly one operand gets the result, if the pattern has one.
pub fn has_result(shape: Shape, chosen: &[&Choice]) -> bool {
    let results = chosen.iter().filter(|choice| choice.is_result).count();
    results == usize::from(matches!(shape.kind, Kind::Value | Kind::Load))
}

#[cfg(test)]
pub mod tests {
    use isa_spec::instruction_semantics::{Effect, derived_value, read_register};
    use rules::{
        RuleSet,
        number::Constants,
        test::{Failure, test},
        work_list::{NoList, WorkList},
    };
    use toy_isas::rejected::with_unknown_guards;

    use super::*;
    use crate::pattern::{by_shape, patterns};

    /// Such rules are left out on purpose.
    pub fn shifts_only_by_0(model: &TargetModel, pattern: &Pattern, rule: &Rule) -> bool {
        pattern.has_distance
            && (1..32).all(|distance| {
                let constants = Constants::from([(CONSTANTS[0].into(), distance)]);
                !rule.applies(model, &constants).unwrap()
            })
    }

    /// The random tester must find an example against everything that the trials
    /// leave out. Otherwise the search would miss rules.
    fn check(isa: (isa_spec::machine::Machine, isa_abi::Abi)) {
        let model = TargetModel::derive(&isa.0, &isa.1).unwrap();
        let patterns = patterns();
        let mut trials = Trials::new(&model);
        let mut tested = 0;
        for form in 0..model.syntax.forms.len() {
            for (shape, same) in by_shape(&patterns) {
                let mut kept = vec![];
                let mut keep = |index, rule: Rule| kept.push((index, rule));
                rules(&model, form, shape, &same, Some(&mut trials), &mut keep).unwrap();
                let mut check = |index: usize, rule: Rule| {
                    let is_useless = shifts_only_by_0(&model, &patterns[index], &rule);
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
                rules(&model, form, shape, &same, None, &mut check).unwrap();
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

    /// Every candidate for one instruction with two registers and a result.
    fn all(model: &TargetModel, name: &str, trials: Option<&mut Trials>) -> Vec<(usize, Rule)> {
        let mut forms = model.syntax.forms.iter();
        let form = forms.position(|form| form.form.name == name).unwrap();
        let patterns = patterns();
        let shapes = by_shape(&patterns);
        let wanted = |shape: &Shape| {
            (shape.kind, shape.registers) == (Kind::Value, 2)
                && (shape.constants, shape.has_symbol) == (0, false)
        };
        let (shape, same) = shapes.iter().find(|(shape, _)| wanted(shape)).unwrap();
        let mut kept = vec![];
        let mut keep = |index, rule| kept.push((index, rule));
        rules(model, form, *shape, same, trials, &mut keep).unwrap();
        kept
    }

    #[test]
    fn keeps_what_it_cannot_run() {
        let (machine, abi) = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
        let mut model = TargetModel::derive(&machine, &abi).unwrap();
        let every = all(&model, "ADD", None);
        let mut forms = model.syntax.forms.iter();
        let add = forms.find(|form| form.form.name == "ADD").unwrap();
        let name = add.instruction.name.clone();
        assert!(all(&model, "ADD", Some(&mut Trials::new(&model))).len() < every.len());

        // The evaluator refuses the first before it runs. The second reads the register
        // with the number that it has calculated, and no register has such a number.
        let broken = [false, true].map(|is_run| {
            let mut machine = machine.clone();
            let mut instructions = machine.isa.instructions.iter_mut();
            let add = instructions.find(|i| i.name == name).unwrap();
            let [Effect::WriteRegister { value, .. }] = &mut add.effects[..] else {
                panic!("it only writes its result");
            };
            let result = value.known().expect("the result is known").clone();
            *value = match is_run {
                true => read_register(result, 32),
                false => derived_value("missing"),
            }
            .into();
            machine
        });
        for machine in &broken {
            model.machine = machine;
            assert_eq!(all(&model, "ADD", Some(&mut Trials::new(&model))), every);
        }
    }

    /// No answer about the target is not the same as "no".
    #[test]
    fn questions_without_an_answer_are_errors() {
        let (machine, abi) = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
        let good = TargetModel::derive(&machine, &abi).unwrap();
        let mut forms = good.syntax.forms.iter();
        let load = forms.position(|form| form.form.name == "LW").unwrap();
        // Nobody knows if this one loads.
        let instruction = with_unknown_guards(good.syntax.forms[load].instruction);
        let mut model = TargetModel::derive(&machine, &abi).unwrap();
        model.syntax.forms[load].instruction = &instruction;
        let error = crate::candidates(&model, &patterns()).unwrap_err();
        assert_eq!(error, "LW: no derived value missing");

        // The same for the check of a rule and for the work list.
        let text = include_str!("../../../tests/unproved-rules/toymin.rules");
        let set = RuleSet::parse(&good, text).unwrap();
        let uses_it = |rule: &&Rule| rule.steps().iter().any(|step| step.form == load);
        let rule = set.rules.iter().find(uses_it).unwrap();
        assert_eq!(refusal(&good, rule), Ok(None));
        let error = "no derived value missing".to_owned();
        assert_eq!(refusal(&model, rule), Err(error));
        assert!(WorkList::new(&model, &set).is_err());

        // It is no mistake of the rules, and no question of time.
        let error = "LW: no derived value missing".to_owned();
        let list = WorkList::decided(&model, &set);
        assert_eq!(list.unwrap_err(), NoList::Failed(error));
        let read = RuleSet::split(&model, text).unwrap_err();
        assert!(
            matches!(&read, NoList::Failed(error) if error.ends_with(": no derived value missing")),
            "{read:?}"
        );
    }
}
