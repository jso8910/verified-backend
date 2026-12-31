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
    collections::{BTreeMap, BTreeSet, HashMap},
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
    parallel::in_parallel,
    pattern::{CONSTANTS, NUMBERS, Pattern, REGISTERS, Shape, by_shape},
    trial::{Expected, Leaves, Outcome, SAMPLES, expected},
};

/// How many other constants the solver looks for, for one instruction and pattern.
/// For a rotation there are millions, one for each multiple of 32.
const OTHERS: usize = 4;

/// The start and width of some fields. For most values, a pattern that extracts a field
/// is only defined if a constant is one of them.
const FIELDS: [[u32; 2]; 5] = [[31, 1], [16, 16], [8, 24], [20, 3], [3, 6]];

/// Rules for single constants.
#[derive(Default)]
pub struct Constants {
    /// For each pattern, in the order of the patterns.
    pub candidates: Vec<Vec<Rule>>,
    /// How often the solver was asked for a constant.
    pub questions: usize,
    /// For each pattern, instructions for which the solver did not say in time if there
    /// is a constant, with the reason. The rules have no condition, because nobody
    /// knows it.
    pub undecided: Vec<Vec<(Rule, String)>>,
    /// What was not compared to the end, with the reason.
    pub left_out: BTreeSet<String>,
    /// The patterns that this is about.
    pub not_compared: BTreeSet<usize>,
}

/// An instruction with its operands, for a pattern without its constant.
struct Fixed {
    form: usize,
    choice: u64,
    has_number: bool,
}

impl Fixed {
    fn matches(&self, pattern: usize, value: u32) -> Match {
        Match {
            pattern,
            form: self.form,
            choice: self.choice,
            value,
        }
    }
}

/// Instructions with the same outcomes for all samples.
struct Group {
    outcomes: Vec<Option<Outcome>>,
    members: Vec<Fixed>,
}

pub fn single_constants(
    model: &TargetModel,
    patterns: &[Pattern],
    limit: Duration,
) -> Result<Constants, String> {
    let mut result = Constants {
        candidates: vec![vec![]; patterns.len()],
        undecided: vec![vec![]; patterns.len()],
        ..Constants::default()
    };
    let semantics = Semantics::new(model);
    for (shape, same) in by_shape(patterns) {
        if shape.constants != 1 || shape.registers == 0 {
            continue;
        }
        let without = Shape {
            constants: 0,
            ..shape
        };
        let mut samples = samples(without);
        samples.extend(FIELDS.map(|[start, width]| Sample {
            registers: [start, width, 0x9abc_def0, 0x1357_9bdf],
            constants: vec![],
            symbol: 0,
        }));
        // The solver gets the first ones first, and divisions of small numbers are easy.
        samples.sort_by_key(|sample| sample.registers[..shape.registers].iter().max().copied());
        let (groups, forms) =
            instructions(model, &semantics, without, &samples, &mut result.left_out)?;
        let mut matches = vec![];
        let mut questions = vec![];
        for (index, pattern) in same {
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
                for group in &groups {
                    let mut pairs = group.outcomes.iter().zip(&wanted);
                    if pairs.all(|(outcome, wanted)| agrees(outcome.as_ref(), wanted)) {
                        matches.extend(group.members.iter().map(|m| m.matches(index, *value)));
                    }
                }
            }
            // For a rotation, all that matter are among those that are tried.
            if !pattern.has_rotation {
                let mut known = known;
                known.extend(NUMBERS.map(|number| number as u32));
                let without_numbers = |group: &&Group| group.members.iter().any(|m| !m.has_number);
                let some = groups.iter().filter(without_numbers);
                questions.extend(some.map(|group| (index, known.clone(), group)));
            }
        }

        let ask = |(semantics, answers): &mut (Semantics, Vec<_>), number: usize| {
            let (index, known, group) = &questions[number];
            let pattern = &patterns[*index];
            let others = others(semantics, model, pattern, &samples, group, known, limit);
            answers.push((number, others));
        };
        let answers = in_parallel(questions.len(), || (Semantics::new(model), vec![]), ask);
        // Threads finish in any order.
        let mut answers: Vec<_> = answers.into_iter().flat_map(|(_, all)| all).collect();
        answers.sort_by_key(|(number, _)| *number);
        for (number, others) in answers {
            let (index, _, group) = &questions[number];
            let Others {
                values,
                questions,
                end,
            } = others?;
            result.questions += questions;
            let members = || group.members.iter().filter(|member| !member.has_number);
            for value in values {
                matches.extend(members().map(|member| member.matches(*index, value)));
            }
            match end {
                End::NoMore => {}
                End::TooMany => {
                    let names = members().map(|member| forms[member.form].form);
                    let names: BTreeSet<_> =
                        names.map(|f| &*model.syntax.forms[f].form.name).collect();
                    let names = names.into_iter().collect::<Vec<_>>().join(", ");
                    let pattern = patterns[*index].node.text(model);
                    result.not_compared.insert(*index);
                    result.left_out.insert(format!(
                        "{names} for more than {OTHERS} constants of {pattern}"
                    ));
                }
                End::Unknown(reason) => {
                    for member in members() {
                        let form = &forms[member.form];
                        let rule = rule(model, &patterns[*index], form, member.choice, None);
                        if refusal(model, &rule)?.is_none() {
                            let reason = format!("for which constant, if any: {reason}");
                            result.undecided[*index].push((rule, reason));
                        }
                    }
                }
            }
        }
        for found in confirmed(model, &semantics, without, patterns, &forms, matches)? {
            let form = &forms[found.form];
            let pattern = &patterns[found.pattern];
            let rule = rule(model, pattern, form, found.choice, Some(found.value));
            if refusal(model, &rule)?.is_none() {
                result.candidates[found.pattern].push(rule);
            }
        }
    }
    Ok(result)
}

/// An instruction that does the same as a pattern with one constant, for all samples
/// so far.
struct Match {
    pattern: usize,
    /// Its position among all [`Filled`].
    form: usize,
    choice: u64,
    value: u32,
}

/// Inputs that tell an instruction from a pattern with this constant. The other samples
/// are the same for all constants, so `xor $a $a` would pass as `eq $a 17`. Here,
/// registers are close to the constant, or are the position of a bit that ends a row of
/// equal ones.
fn samples_near(value: u32) -> Vec<Sample> {
    let near = [
        value,
        value.wrapping_sub(1),
        value.wrapping_add(1),
        !value,
        value.wrapping_neg(),
    ];
    let near = near.map(|value| [[Some(value), None], [None, Some(value)]]);
    let bits = [
        value.trailing_zeros(),
        value.leading_zeros(),
        value.trailing_ones(),
        value.leading_ones(),
    ];
    // Also where a row begins if somebody counts from the other side.
    let bits = bits.into_iter().flat_map(|bit| [bit % 32, 31 - bit % 32]);
    let bits = bits.flat_map(|bit| [[bit, 1], [bit, 32 - bit], [1, bit]]);
    let all = near.into_iter().flatten().chain(bits.map(|b| b.map(Some)));
    all.zip(SAMPLES.iter().cycle())
        .map(|(chosen, others)| {
            let mut registers = *others;
            for (register, chosen) in registers.iter_mut().zip(chosen) {
                *register = chosen.unwrap_or(*register);
            }
            Sample {
                registers,
                constants: vec![],
                symbol: 0,
            }
        })
        .collect()
}

/// The matches that also agree for [`samples_near`] their constants, in the same order.
fn confirmed(
    model: &TargetModel,
    semantics: &Semantics,
    shape: Shape,
    patterns: &[Pattern],
    forms: &[Filled],
    matches: Vec<Match>,
) -> Result<Vec<Match>, String> {
    let mut by_form: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (index, found) in matches.iter().enumerate() {
        by_form.entry(found.form).or_default().push(index);
    }
    let mut expected: HashMap<(usize, u32), Vec<Expected>> = HashMap::new();
    let mut is_wrong = vec![false; matches.len()];
    for (form, indexes) in by_form {
        let mut first = HashMap::new();
        let mut samples = vec![];
        for index in &indexes {
            first
                .entry(matches[*index].value)
                .or_insert_with_key(|value| {
                    let first = samples.len();
                    samples.extend(samples_near(*value));
                    first..samples.len()
                });
        }
        let form = forms[form].form;
        let does = Some(shape.kind);
        let filled = Filled::new(
            model,
            semantics,
            (form, does),
            shape,
            Position::Only,
            &samples,
        )?
        .ok_or("an instruction ran before, but not again")?;
        let mut runner = Runner::new(model, &samples);
        for index in indexes {
            let Match { pattern, value, .. } = matches[index];
            let range = first[&value].clone();
            let wanted = expected.entry((pattern, value)).or_insert_with(|| {
                let samples = samples[range.clone()].iter();
                samples
                    .map(|sample| wanted(model, &patterns[pattern], sample, value))
                    .collect()
            });
            let mut ready = runner.ready(&filled, matches[index].choice, &[])?;
            let numbers: Vec<_> = range.collect();
            for (numbers, wanted) in numbers.chunks(LANES).zip(wanted.chunks(LANES)) {
                ready.run(numbers, &[]);
                for (lane, wanted) in wanted.iter().enumerate() {
                    let outcome = ready.outcome(model, shape.kind, lane);
                    is_wrong[index] |= !agrees(outcome.as_ref(), wanted);
                }
            }
        }
    }
    let all = matches.into_iter().zip(is_wrong);
    Ok(all
        .filter(|(_, wrong)| !wrong)
        .map(|(found, _)| found)
        .collect())
}

/// Runs every instruction that has all registers of a shape. The groups are in the order
/// of their first instructions.
fn instructions(
    model: &TargetModel,
    semantics: &Semantics,
    shape: Shape,
    samples: &[Sample],
    left_out: &mut BTreeSet<String>,
) -> Result<(Vec<Group>, Vec<Filled>), String> {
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
    let groups = groups.into_iter();
    let mut groups: Vec<_> = groups
        .map(|(outcomes, members)| Group { outcomes, members })
        .collect();
    groups.sort_by_key(|group| (group.members[0].form, group.members[0].choice));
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

/// Constants for which a pattern does the same as an instruction in all samples.
struct Others {
    values: Vec<u32>,
    questions: usize,
    end: End,
}

/// Why nobody looks for another one.
enum End {
    NoMore,
    TooMany,
    /// The solver does not know, with the reason.
    Unknown(String),
}

/// Looks for constants besides those that are known, [`OTHERS`] at most.
///
/// Many samples at once are hard for the solver, above all with divisions. So it gets
/// only one at first, and then each for which its answer is wrong. For most instructions
/// there is no constant at all, so it hears about the known ones only if it names one.
fn others(
    semantics: &Semantics,
    model: &TargetModel,
    pattern: &Pattern,
    samples: &[Sample],
    group: &Group,
    known: &[u32],
    limit: Duration,
) -> Result<Others, String> {
    let mut asked = vec![0];
    // With one of them, every question names the constant, so every answer has a value.
    let mut excluded = known[..1].to_vec();
    let mut result = Others {
        values: vec![],
        questions: 0,
        end: End::NoMore,
    };
    loop {
        result.questions += 1;
        let outcomes = &group.outcomes;
        let value = match for_some(
            semantics, model, pattern, samples, outcomes, &asked, &excluded, limit,
        )? {
            Ok(Some(value)) => value,
            Ok(None) => return Ok(result),
            Err(reason) => {
                result.end = End::Unknown(reason);
                return Ok(result);
            }
        };
        if known.contains(&value) {
            // Only the first time, because now it cannot name one again.
            excluded.extend(known);
            continue;
        }
        let wrong = samples.iter().zip(outcomes).position(|(sample, outcome)| {
            !agrees(outcome.as_ref(), &wanted(model, pattern, sample, value))
        });
        match wrong {
            None if result.values.len() == OTHERS => {
                result.end = End::TooMany;
                return Ok(result);
            }
            None => {
                result.values.push(value);
                excluded.push(value);
            }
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

/// Without a value, nobody knows for which constant it is.
fn rule(
    model: &TargetModel,
    pattern: &Pattern,
    form: &Filled,
    choice: u64,
    value: Option<u32>,
) -> Rule {
    let Node::Operation(operation, _) = &pattern.node else {
        unreachable!("every pattern is an operation");
    };
    let name = model.syntax.forms[form.form].form.name.to_lowercase();
    let condition = value.map(|value| {
        let value = Number::Literal((value as i32).into());
        let constant = Number::Constant(CONSTANTS[0].into());
        Number::Binary(NumberOperator::Equal, Box::new(constant), Box::new(value))
    });
    Rule {
        name: format!("{}_{name}", operation.name()),
        pattern: pattern.node.clone(),
        into: None,
        condition,
        action: Action::Select(vec![form.step(choice)]),
        moves_sp: None,
    }
}
