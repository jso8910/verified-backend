//! Makes rules for one single constant of the pattern. OpenRISC's `l.extbz` has no
//! number, but does the same as `and` with 255.
//!
//! An instruction without the pattern's constant always does the same, so only the
//! constant is unknown. There are two ways to find it:
//!
//! - All constants that [`tried`] has are compared with every instruction.
//! - For instructions without any number, the solver looks for all others. There are
//!   few of these, so it can.
//!
//! The rule then gets the condition that the constant has this value.
use std::{
    collections::{BTreeSet, HashMap},
    time::Duration,
};

use isa_spec::{
    claim::{Answer, Claim},
    evaluator::evaluate,
    instruction_semantics::{Expr, constant, equal, extract},
};
use model::{
    TargetModel,
    conditions::{all, any, both, either, negate},
    sequence::Semantics,
};
use rules::{
    Action, Node, Operand, Rule,
    number::{Number, NumberOperator},
    operation::{Meaning, Operation},
    refusal,
    tree::{Access, Side, Source, describe},
};

use crate::{
    code::{LANES, bytes},
    instructions::{Position, has_result, kind, needed},
    judge::tried,
    pairs::{Filled, Runner, Sample, samples},
    pattern::{CONSTANTS, NUMBERS, Pattern, REGISTERS, Shape},
    trial::{Expected, Leaves, Outcome, expected},
};

/// How many other constants the solver looks for, for one instruction and pattern.
/// For a rotation there are millions, one for each multiple of 32.
const OTHERS: usize = 4;

/// Rules for single constants.
#[derive(Default)]
pub struct Constants {
    /// For each pattern, in the order of the patterns.
    pub candidates: Vec<Vec<Rule>>,
    /// How often the solver was asked for a constant.
    pub questions: usize,
    /// What was not compared to the end, with the reason.
    pub left_out: BTreeSet<String>,
}

/// An instruction with its operands, for a pattern without its constant.
struct Fixed {
    form: usize,
    choice: u64,
    has_number: bool,
}

pub fn single_constants(
    model: &TargetModel,
    patterns: &[Pattern],
    limit: Duration,
) -> Result<Constants, String> {
    let mut result = Constants {
        candidates: vec![vec![]; patterns.len()],
        ..Constants::default()
    };
    let semantics = Semantics::new(model);
    let mut shapes: Vec<Shape> = vec![];
    for pattern in patterns {
        let shape = pattern.shape;
        if shape.constants == 1 && shape.registers > 0 && !shapes.contains(&shape) {
            shapes.push(shape);
        }
    }
    for shape in shapes {
        let without = Shape {
            constants: 0,
            ..shape
        };
        let samples = samples(without);
        let groups = instructions(model, &semantics, without, &samples, &mut result.left_out)?;
        let names = |members: &[Fixed]| {
            let forms = members.iter().filter(|member| !member.has_number);
            let forms = forms.map(|member| groups.1[member.form].form);
            let names: BTreeSet<_> = forms.map(|f| &*model.syntax.forms[f].form.name).collect();
            names.into_iter().collect::<Vec<_>>().join(", ")
        };
        let same = patterns
            .iter()
            .enumerate()
            .filter(|(_, p)| p.shape == shape);
        for (index, pattern) in same {
            let mut add = |form: &Filled, choice, value: u32| {
                let rule = rule(model, pattern, form, choice, value);
                if refusal(model, &rule)?.is_none() {
                    result.candidates[index].push(rule);
                }
                Ok::<_, String>(())
            };
            let known = tried(1).into_iter().map(|all| all[0]);
            let known: Vec<_> = known
                .filter(|value| !is_other_pattern(pattern, *value))
                .collect();
            for value in &known {
                // Most instructions differ for the first sample already.
                let wanted = samples
                    .iter()
                    .map(|sample| wanted(model, pattern, sample, *value));
                let wanted: Vec<_> = wanted.collect();
                if !wanted.iter().any(|w| matches!(w, Expected::Outcome(_))) {
                    continue;
                }
                for (outcomes, members) in &groups.0 {
                    let mut pairs = outcomes.iter().zip(&wanted);
                    if pairs.all(|(outcome, wanted)| agrees(outcome.as_ref(), wanted)) {
                        for member in members {
                            add(&groups.1[member.form], member.choice, *value)?;
                        }
                    }
                }
            }
            for (outcomes, members) in &groups.0 {
                if members.iter().all(|member| member.has_number) {
                    continue;
                }
                let mut excluded = known.clone();
                excluded.extend(NUMBERS.map(|number| number as u32));
                if pattern.has_rotation {
                    // All that matter are among those that are tried.
                    continue;
                }
                for count in 0..=OTHERS {
                    result.questions += 1;
                    let answer = other(
                        &semantics, model, pattern, &samples, outcomes, &excluded, limit,
                    )?;
                    let value = match answer {
                        Ok(value) => value,
                        Err(reason) => {
                            let names = names(members);
                            let pattern = pattern.node.text(model);
                            result
                                .left_out
                                .insert(format!("{names} for one constant of {pattern}: {reason}"));
                            break;
                        }
                    };
                    let Some(value) = value else { break };
                    if count == OTHERS {
                        let names = names(members);
                        let pattern = pattern.node.text(model);
                        result.left_out.insert(format!(
                            "{names} for more than {OTHERS} constants of {pattern}"
                        ));
                        break;
                    }
                    for member in members.iter().filter(|member| !member.has_number) {
                        add(&groups.1[member.form], member.choice, value)?;
                    }
                    excluded.push(value);
                }
            }
        }
    }
    Ok(result)
}

/// Instructions with the same outcomes for all samples.
type Groups = (HashMap<Vec<Option<Outcome>>, Vec<Fixed>>, Vec<Filled>);

/// Runs every instruction that has all registers of a shape.
fn instructions(
    model: &TargetModel,
    semantics: &Semantics,
    shape: Shape,
    samples: &[Sample],
    left_out: &mut BTreeSet<String>,
) -> Result<Groups, String> {
    let mut runner = Runner::new(model, samples);
    let mut groups: HashMap<Vec<Option<Outcome>>, Vec<Fixed>> = HashMap::new();
    let mut forms = vec![];
    for form in 0..model.syntax.forms.len() {
        let mut leave_out = |reason: String| {
            let name = &model.syntax.forms[form].form.name;
            left_out.insert(format!("{name}: {reason}"));
        };
        let does = kind(model, form, Position::Only)
            .map_err(|error| format!("{}: {error}", model.syntax.forms[form].form.name))?;
        let filled = Filled::new(
            model,
            semantics,
            (form, does),
            shape,
            Position::Only,
            samples,
        );
        let filled = match filled {
            Ok(Some(filled)) => filled,
            Ok(None) => continue,
            Err(reason) => {
                leave_out(reason);
                continue;
            }
        };
        for choice in 0..filled.count() {
            let chosen = filled.chosen(choice);
            let uses = chosen.iter().fold(0, |all, choice| all | choice.uses);
            if uses != needed(shape) || !has_result(shape, &chosen) {
                continue;
            }
            let is_number =
                |operand: &Operand| matches!(operand, Operand::Number(_) | Operand::Named(_));
            let has_number = chosen.iter().any(|choice| is_number(&choice.operand));
            let mut ready = match runner.ready(&filled, choice, &[]) {
                Ok(ready) => ready,
                Err(reason) => {
                    leave_out(reason);
                    break;
                }
            };
            if ready.applies().contains(&false) {
                // The ISA has no such instruction, whatever is in the registers.
                continue;
            }
            let all: Vec<_> = (0..samples.len()).collect();
            let mut outcomes = vec![];
            for some in all.chunks(LANES) {
                ready.run(some, &[]);
                outcomes.extend((0..some.len()).map(|lane| ready.outcome(model, shape.kind, lane)));
            }
            groups.entry(outcomes).or_default().push(Fixed {
                form: forms.len(),
                choice,
                has_number,
            });
        }
        forms.push(filled);
    }
    Ok((groups, forms))
}

fn wanted(model: &TargetModel, pattern: &Pattern, sample: &Sample, value: u32) -> Expected {
    let leaves = Leaves {
        model,
        registers: &sample.registers,
        constants: &[value],
        symbol: 0,
    };
    expected(&pattern.node, leaves)
}

fn agrees(outcome: Option<&Outcome>, wanted: &Expected) -> bool {
    match (outcome, wanted) {
        (_, Expected::Anything) => true,
        (None, _) => false,
        (Some(_), Expected::AnyResult) => true,
        (Some(outcome), Expected::Outcome(wanted)) => outcome == wanted,
    }
}

/// Whether another pattern has this number instead of the constant, LLVM leaves out
/// the operation, or a smaller constant does the same.
fn is_other_pattern(pattern: &Pattern, value: u32) -> bool {
    let Node::Operation(operation, _) = &pattern.node else {
        unreachable!("every pattern is an operation");
    };
    let has_numbers = matches!(
        operation,
        Operation::Compare(_) | Operation::Select | Operation::Branch | Operation::Store(_)
    );
    let is_number = NUMBERS.iter().any(|number| *number as u32 == value);
    let is_far = pattern.has_rotation && value >= 32;
    let does_nothing = (pattern.has_distance || pattern.has_rotation) && value == 0;
    has_numbers && is_number || is_far || does_nothing
}

/// The leaves of a pattern with an unknown constant.
struct Unknown<'u> {
    registers: &'u [u32],
    constant: &'u Expr,
}

impl Source for Unknown<'_> {
    type Error = String;

    fn leaf(&mut self, leaf: &Node) -> Result<Expr, String> {
        let number = |value: u32| constant(value.into(), 32);
        match leaf {
            Node::Constant(_) => Ok(self.constant.clone()),
            Node::Number(Number::Literal(value)) => Ok(number(*value as u32)),
            Node::Label(_) => Ok(number(0)),
            Node::Register(name) => {
                let index = REGISTERS.iter().position(|known| known == name);
                Ok(number(self.registers[index.ok_or("an unknown register")?]))
            }
            _ => Err("a pattern with another leaf".into()),
        }
    }

    fn access(&mut self, _access: &Access) -> Result<(), String> {
        Ok(())
    }

    fn shorten(&mut self, value: Expr) -> Result<Expr, String> {
        Ok(value)
    }
}

/// A constant for which the pattern does the same as an instruction in all samples,
/// besides those that are known. `Ok(None)` if there is none, and `Err` with the reason
/// if the solver does not know.
///
/// Many samples at once are hard for the solver, above all with divisions. So it gets
/// only one at first, and then each for which its answer is wrong.
fn other(
    semantics: &Semantics,
    model: &TargetModel,
    pattern: &Pattern,
    samples: &[Sample],
    outcomes: &[Option<Outcome>],
    known: &[u32],
    limit: Duration,
) -> Result<Result<Option<u32>, String>, String> {
    let mut asked = vec![0];
    loop {
        let value = match for_some(
            semantics, model, pattern, samples, outcomes, &asked, known, limit,
        )? {
            Ok(Some(value)) => value,
            answer => return Ok(answer),
        };
        let wrong = samples.iter().zip(outcomes).position(|(sample, outcome)| {
            !agrees(outcome.as_ref(), &wanted(model, pattern, sample, value))
        });
        match wrong {
            None => return Ok(Ok(Some(value))),
            Some(index) if asked.contains(&index) => {
                return Err("the solver and the evaluator do not agree".into());
            }
            Some(index) => asked.push(index),
        }
    }
}

/// The same for the samples that are asked.
#[allow(clippy::too_many_arguments)]
fn for_some(
    semantics: &Semantics,
    model: &TargetModel,
    pattern: &Pattern,
    samples: &[Sample],
    outcomes: &[Option<Outcome>],
    asked: &[usize],
    known: &[u32],
    limit: Duration,
) -> Result<Result<Option<u32>, String>, String> {
    let unknown = semantics.unknown(0, 32);
    let endianness = model.machine.data_endianness;
    let mut parts = vec![];
    let mut has_result = vec![];
    for (index, (sample, outcome)) in samples.iter().zip(outcomes).enumerate() {
        let mut source = Unknown {
            registers: &sample.registers,
            constant: &unknown,
        };
        let strict = model.machine.strict_alignment;
        let tree = describe(&pattern.node, Side::Pattern, strict, &mut source)?;
        has_result.push(both(tree.has_behavior.clone(), tree.has_result.clone()));
        if !asked.contains(&index) {
            continue;
        }
        let Some(outcome) = outcome else {
            parts.push(negate(tree.has_behavior));
            continue;
        };
        let same = match (&tree.meaning, outcome) {
            (Meaning::Value(value), Outcome::Value(actual)) => {
                equal(value.clone(), constant((*actual).into(), 32))
            }
            (Meaning::Branch(condition), Outcome::Branch(is_taken)) => {
                equal(condition.clone(), constant((*is_taken).into(), 1))
            }
            (Meaning::Store { address, value }, Outcome::Store(stored)) => {
                let world = crate::trial::World::default();
                let address = evaluate(address, &world).map_err(|error| error.to_string())?;
                let count = usize::from(value.expr_width().ok_or("no width")? / 8);
                // The position of each byte, in place of its value.
                let positions = bytes(
                    address.value as u32,
                    0x0706_0504_0302_0100,
                    count,
                    endianness,
                );
                let positions: Vec<_> = positions.collect();
                let find = |(at, position): &(u32, u8)| {
                    let byte = stored.iter().find(|(address, _)| address == at)?.1;
                    let low = u16::from(*position) * 8;
                    let part = extract(value.clone(), low + 7, low);
                    Some(equal(part, constant(byte.into(), 8)))
                };
                let same: Option<Vec<_>> = positions.iter().map(find).collect();
                match same {
                    Some(same) if stored.len() == count => all(same),
                    _ => return Ok(Ok(None)),
                }
            }
            _ => return Ok(Ok(None)),
        };
        let is_free = either(negate(tree.has_behavior), negate(tree.has_result));
        parts.push(either(is_free, same));
    }
    // Otherwise a distance of 32 would do everything.
    parts.push(any(has_result));
    let known = known
        .iter()
        .map(|value| negate(equal(unknown.clone(), constant((*value).into(), 32))));
    parts.extend(known);
    let conclusion = negate(all(parts));
    let claim = Claim {
        definitions: &[],
        assumptions: &[],
        conclusion: &conclusion,
        data_endianness: endianness,
    };
    Ok(
        match claim.check(limit).map_err(|error| error.to_string())? {
            Answer::AlwaysTrue => Ok(None),
            Answer::Counterexample(example) => {
                let value = evaluate(&unknown, &example);
                Ok(Some(value.map_err(|error| error.to_string())?.value as u32))
            }
            Answer::Contradiction => return Err("no assumption can be a contradiction".into()),
            Answer::Unknown(reason) => Err(format!("{reason:?}")),
        },
    )
}

fn rule(model: &TargetModel, pattern: &Pattern, form: &Filled, choice: u64, value: u32) -> Rule {
    let Node::Operation(operation, _) = &pattern.node else {
        unreachable!("every pattern is an operation");
    };
    let name = model.syntax.forms[form.form].form.name.to_lowercase();
    let value = Number::Literal((value as i32).into());
    let constant = Number::Constant(CONSTANTS[0].into());
    Rule {
        name: format!("{}_{name}", operation.name()),
        pattern: pattern.node.clone(),
        into: None,
        condition: Some(Number::Binary(
            NumberOperator::Equal,
            Box::new(constant),
            Box::new(value),
        )),
        action: Action::Select(vec![form.step(choice)]),
        moves_sp: None,
    }
}
