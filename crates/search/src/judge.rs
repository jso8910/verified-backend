//! Decides about candidates, wherever they come from: rules go in, and proved rules
//! come out.
//!
//! Only the prover says that a rule is right. Random inputs, which
//! [`prover::decide`] tries first, sort out most of the wrong ones.
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use isa_spec::isa_specification::DecodeIndex;
use model::TargetModel;
use prover::{Answer, NEVER, decide};
use rules::{
    Node, Operand, Rule,
    number::{Constants, Number, NumberOperator},
    test::Failure,
};

/// What is known about the candidates for one pattern.
#[derive(Clone, Debug, Default)]
pub struct Judged {
    /// The best ones first. Each applies to constants that those before it do not
    /// apply to. If it is not for one single constant, only others like it count.
    pub proved: Vec<Rule>,
    /// The solver did not decide these in time, or cannot describe them, with the
    /// reason. They are neither right nor wrong.
    pub undecided: Vec<(Rule, String)>,
    /// The places of the wrong ones among the candidates of the group.
    pub wrong: Vec<usize>,
    /// Not decided, because a better one is proved for the same constants.
    pub unneeded: usize,
    /// How many candidates the solver was asked about.
    pub questions: usize,
    /// Whether the proved rules apply to all constants that were tried.
    pub is_complete: bool,
    pub time: Duration,
}

/// The rules for one pattern.
#[derive(Clone, Debug, Default)]
pub struct Group {
    /// Rules that this has proved before. They are not proved again.
    pub proved: Vec<Rule>,
    pub candidates: Vec<Rule>,
}

impl Group {
    pub fn new(candidates: Vec<Rule>) -> Self {
        Self {
            proved: vec![],
            candidates,
        }
    }
}

/// Decides about groups of candidates, several at the same time. `limit` is for the
/// solver and one candidate.
///
/// An error means that the prover or the random tester has a mistake.
pub fn judge(
    model: &TargetModel,
    groups: &[Group],
    limit: Duration,
    threads: usize,
) -> Result<Vec<Judged>, String> {
    judge_and_say(model, groups, limit, threads, &|_, _| ())
}

/// Like [`judge`]. Calls `end` with the index of each group and its result, as soon as
/// it is decided.
pub fn judge_and_say(
    model: &TargetModel,
    groups: &[Group],
    limit: Duration,
    threads: usize,
    end: &(dyn Fn(usize, &Judged) + Sync),
) -> Result<Vec<Judged>, String> {
    let next = AtomicUsize::new(0);
    let has_failed = AtomicBool::new(false);
    let results = Mutex::new(BTreeMap::new());
    thread::scope(|scope| {
        for _ in 0..threads.clamp(1, groups.len().max(1)) {
            scope.spawn(|| {
                while !has_failed.load(Ordering::Relaxed) {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(group) = groups.get(index) else {
                        break;
                    };
                    let result = judge_group(model, group, limit);
                    if let Ok(judged) = &result {
                        end(index, judged);
                    }
                    has_failed.fetch_or(result.is_err(), Ordering::Relaxed);
                    let mut results = results.lock().expect("no other thread has crashed");
                    results.insert(index, result);
                }
            });
        }
    });
    let results = results.into_inner().expect("no thread has crashed");
    results.into_values().collect()
}

fn judge_group(model: &TargetModel, group: &Group, limit: Duration) -> Result<Judged, String> {
    let start = Instant::now();
    let mut judged = Judged::default();
    let decoder = model.machine.isa.decode_index();
    // A candidate has its place, and a proved rule has none.
    let known = group.proved.iter().map(|rule| (rule, None));
    let candidates = group.candidates.iter().enumerate();
    let candidates = candidates.map(|(place, rule)| (rule, Some(place)));
    let rules = known.chain(candidates);
    let rules = rules.map(|(rule, place)| Ok((quality(model, &decoder, rule)?, rule, place)));
    let mut rules = rules.collect::<Result<Vec<_>, String>>()?;
    rules.sort_by(|(a, ..), (b, ..)| a.cmp(b));
    let rules: Vec<_> = rules
        .into_iter()
        .map(|(_, rule, place)| (rule, place))
        .collect();
    let mut missing = rules
        .first()
        .map_or(vec![], |(rule, _)| constants(&rule.pattern));
    // A rule for one single constant can be for one that is not among them.
    let single: BTreeSet<_> = rules.iter().filter_map(|(rule, _)| only(rule)).collect();
    for (name, value) in single {
        let constants = Constants::from([(name.clone(), value)]);
        if !missing.contains(&constants) && missing.first().is_none_or(|all| all.len() == 1) {
            missing.push(constants);
        }
    }
    // The same without rules for one single constant. A few of these can cover every
    // constant that is tried, but not all that a more general rule is for.
    let mut missing_in_general = missing.clone();
    for (rule, place) in rules {
        let is_general = only(rule).is_none();
        let applies = |constants: &Constants| rule.applies(model, constants);
        // Without any constants, one proved rule is enough.
        let mut proved = judged.proved.iter();
        let mut is_needed = proved.all(|known| is_general && only(known).is_some());
        let all = match is_general {
            true => &missing_in_general,
            false => &missing,
        };
        for constants in all {
            is_needed = is_needed || applies(constants)?;
        }
        if !is_needed {
            judged.unneeded += 1;
            continue;
        }
        let answer = if let Some(place) = place {
            let decision = match decide(model, rule, None, limit) {
                Err(error) if error == NEVER => {
                    judged.wrong.push(place);
                    continue;
                }
                decision => decision,
            };
            let decision =
                decision.map_err(|error| format!("{error}, for {}", rule.text(model)))?;
            // An example from random inputs needs no solver.
            judged.questions += usize::from(!matches!(decision.tested, Err(Failure::Example(_))));
            if let Answer::Wrong(_) = decision.answer {
                judged.wrong.push(place);
            }
            decision.answer
        } else {
            Answer::Proved
        };
        match answer {
            Answer::Proved => {
                let without = |all: Vec<Constants>| {
                    let mut left = vec![];
                    for constants in all {
                        if !applies(&constants)? {
                            left.push(constants);
                        }
                    }
                    Ok::<_, String>(left)
                };
                missing = without(missing)?;
                if is_general {
                    missing_in_general = without(missing_in_general)?;
                }
                judged.proved.push(rule.clone());
            }
            Answer::Wrong(_) => {}
            Answer::Unknown(open) => judged.undecided.push((rule.clone(), open.reason)),
            Answer::Unsupported(reason) => judged.undecided.push((rule.clone(), reason)),
        }
    }
    judged.is_complete = !judged.proved.is_empty() && missing.is_empty();
    judged.time = start.elapsed();
    Ok(judged)
}

/// The least one is tried first. This is the order of the compiler, and then the one
/// with the fewest numbers and other operands.
fn quality(
    model: &TargetModel,
    decoder: &DecodeIndex,
    rule: &Rule,
) -> Result<impl Ord + use<>, String> {
    let operands = || rule.steps().iter().flat_map(|step| &step.operands);
    let is_fixed = |operand: &&Operand| matches!(operand, Operand::Number(Number::Literal(_)));
    let priority = rule.priority(model, decoder);
    let priority = priority.map_err(|error| format!("{error}, for {}", rule.text(model)))?;
    Ok((
        priority,
        operands().filter(is_fixed).count(),
        operands().count(),
    ))
}

/// The constant and the value that it must have, if this is the rule's condition.
fn only(rule: &Rule) -> Option<(&String, i64)> {
    match rule.condition.as_ref()? {
        Number::Binary(NumberOperator::Equal, constant, value) => match (&**constant, &**value) {
            (Number::Constant(name), Number::Literal(value)) => Some((name, *value)),
            _ => None,
        },
        _ => None,
    }
}

/// Values for the constants of a pattern, to see for which of them a rule applies.
/// They are only examples. So a rule that applies to others alone counts as
/// unneeded, which is no mistake.
fn constants(pattern: &Node) -> Vec<Constants> {
    let mut names = vec![];
    pattern.visit(&mut |node| {
        if let Node::Constant(name) = node {
            names.push(name.clone());
        }
    });
    if names.is_empty() {
        return vec![];
    }
    let all = tried(names.len()).into_iter().map(|values| {
        let named = names.iter().cloned().zip(values);
        named
            .map(|(name, value)| (name, i64::from(value as i32)))
            .collect()
    });
    all.filter(|constants| has_result(pattern, constants))
        .collect()
}

/// Values for this many constants, about 200 of each. Only the first one gets every
/// value. The others are small, and not 0 together with the first one: a field without
/// any bits has no result, so nothing would be known about rules for 0.
pub fn tried(count: usize) -> Vec<Vec<u32>> {
    let powers = (0..32).map(|bit| 1u32 << bit);
    let near = powers.flat_map(|power| [power - 1, power, power + 1, !power, power.wrapping_neg()]);
    let mut values: Vec<_> = near
        .chain(0..32)
        .chain([0x1234_5678, 0x8765_4321])
        .collect();
    values.sort_unstable();
    values.dedup();
    let all = values.into_iter().enumerate();
    all.map(|(index, value)| {
        let others = (1..count).map(|_| ((index + 1) % 32) as u32);
        [value].into_iter().chain(others).collect()
    })
    .collect()
}

/// Whether the pattern has a result for these constants and some small registers.
fn has_result(pattern: &Node, constants: &Constants) -> bool {
    let Node::Operation(operation, operands) = pattern else {
        return true;
    };
    let values = operands.iter().map(|operand| match operand {
        Node::Constant(name) => Some(constants[name] as u32),
        Node::Register(_) => Some(1),
        _ => None,
    });
    let Some(values) = values.collect::<Option<Vec<_>>>() else {
        return true;
    };
    // Loads and stores cannot be calculated here.
    operation.calculate(&values).map_or(true, |r| r.is_some())
}

#[cfg(test)]
mod tests {
    use rules::RuleSet;
    use toy_isas::toymin;

    use super::*;

    /// Special rules have conditions such as `c == 16`. Random inputs meet it, so they
    /// sort out the wrong ones without the solver.
    #[test]
    fn random_inputs_meet_a_condition_for_one_number() {
        let (machine, abi) = (toymin::machine(), toymin::abi());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let rule = |instruction: &str| {
            let text = format!("select it\n (add $a #c)\n if c == 16\n {instruction}");
            RuleSet::parse(&model, &text).unwrap().rules
        };
        let wrong = [
            "XORI rd=$dst ra=$a imm=c",
            "ADDI rd=$dst ra=$a imm=17",
            "ADDI rd=$dst ra=$a imm=15",
        ];
        let right = "ADDI rd=$dst ra=$a imm=16";
        let groups = [wrong.map(rule).concat(), rule(right)].map(Group::new);
        let judged = judge(&model, &groups, Duration::ZERO, 1).unwrap();
        let counts = |judged: &Judged| (judged.wrong.len(), judged.undecided.len());
        let counts: Vec<_> = judged.iter().map(counts).collect();
        assert_eq!(counts, [(wrong.len(), 0), (0, 1)]);
        // Each wrong one is named by its place among the candidates.
        let mut places = judged[0].wrong.clone();
        places.sort_unstable();
        assert_eq!(places, [0, 1, 2]);
    }
}

/// Only for a measurement: what the order costs, and how many of some are right.
pub fn measure(model: &TargetModel, all: &[Vec<Rule>], limit: Duration) {
    let decoder = model.machine.isa.decode_index();
    let rules: Vec<&Rule> = all.iter().flatten().collect();
    let start = Instant::now();
    let mut orders = BTreeSet::new();
    for rule in &rules {
        orders.insert(quality(model, &decoder, rule).unwrap());
    }
    let time = start.elapsed();
    eprintln!("MEASURE order of {} rules: {time:?} on one thread, {} different", rules.len(), orders.len());
    let start = Instant::now();
    let copies: Vec<Rule> = rules.iter().map(|rule| (*rule).clone()).collect();
    eprintln!("MEASURE copies: {:?}, {} bytes without their lists", start.elapsed(), copies.len() * size_of::<Rule>());
    for (pattern, all) in all.iter().enumerate() {
        let step = (all.len() / 24).max(1);
        let some: Vec<&Rule> = all.iter().step_by(step).collect();
        if some.is_empty() {
            continue;
        }
        let next = AtomicUsize::new(0);
        let counts = [const { AtomicUsize::new(0) }; 5];
        let times = Mutex::new(Duration::ZERO);
        thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    while let Some(rule) = some.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let start = Instant::now();
                        let kind = match decide(model, rule, None, limit) {
                            Err(_) => 0,
                            Ok(decision) => match decision.answer {
                                Answer::Proved => 1,
                                Answer::Wrong(_) if matches!(decision.tested, Err(Failure::Example(_))) => 2,
                                Answer::Wrong(_) => 3,
                                _ => 4,
                            },
                        };
                        *times.lock().unwrap() += start.elapsed();
                        counts[kind].fetch_add(1, Ordering::Relaxed);
                    }
                });
            }
        });
        eprintln!(
            "MEASURE pattern {pattern}, {} asked: [never, proved, wrong by tester, wrong by solver, open] {counts:?}, {:?}",
            some.len(), times.into_inner().unwrap()
        );
    }
}
