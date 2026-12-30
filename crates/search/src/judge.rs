//! Decides about candidates, wherever they come from: rules go in, and proved rules
//! come out.
//!
//! Only the prover says that a rule is right. Random inputs, which
//! [`prover::decide`] tries first, sort out most of the wrong ones.
use std::{
    collections::BTreeMap,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use model::TargetModel;
use prover::{Answer, NEVER, decide};
use rules::{
    Node, Operand, Rule,
    number::{Constants, Number},
};

/// What is known about the candidates for one pattern.
#[derive(Clone, Debug, Default)]
pub struct Judged {
    /// The best ones first. Each applies to constants that those before it do not
    /// apply to.
    pub proved: Vec<Rule>,
    /// The solver did not decide these in time, or cannot describe them, with the
    /// reason. They are neither right nor wrong.
    pub undecided: Vec<(Rule, String)>,
    pub wrong: usize,
    /// Not decided, because a better one is proved for the same constants.
    pub unneeded: usize,
    pub time: Duration,
}

/// Decides about groups of candidates, several at the same time. All candidates of
/// a group have the same pattern. `limit` is for the solver and one candidate.
///
/// An error means that the prover or the random tester has a mistake.
pub fn judge(
    model: &TargetModel,
    groups: Vec<Vec<Rule>>,
    limit: Duration,
    threads: usize,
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

fn judge_group(model: &TargetModel, group: &[Rule], limit: Duration) -> Result<Judged, String> {
    let start = Instant::now();
    let mut judged = Judged::default();
    let mut rules: Vec<_> = group.iter().collect();
    rules.sort_by_cached_key(|rule| quality(model, rule));
    let mut missing = rules
        .first()
        .map_or(vec![], |rule| constants(&rule.pattern));
    for rule in rules {
        let applies = |constants: &Constants| rule.applies(model, constants);
        // Without any constants, one proved rule is enough.
        let mut is_needed = judged.proved.is_empty();
        for constants in &missing {
            is_needed = is_needed || applies(constants)?;
        }
        if !is_needed {
            judged.unneeded += 1;
            continue;
        }
        let decision = match decide(model, rule, None, limit) {
            Err(error) if error == NEVER => {
                judged.wrong += 1;
                continue;
            }
            decision => decision,
        };
        let decision = decision.map_err(|error| format!("{error}, for {}", rule.text(model)))?;
        match decision.answer {
            Answer::Proved => {
                let mut left = vec![];
                for constants in missing {
                    if !applies(&constants)? {
                        left.push(constants);
                    }
                }
                missing = left;
                judged.proved.push(rule.clone());
            }
            Answer::Wrong(_) => judged.wrong += 1,
            Answer::Unknown(open) => judged.undecided.push((rule.clone(), open.reason)),
            Answer::Unsupported(reason) => judged.undecided.push((rule.clone(), reason)),
        }
    }
    judged.time = start.elapsed();
    Ok(judged)
}

/// The least one is tried first. Instructions have no costs yet, so what counts is
/// the size of the code, then how many registers and flags the rule changes besides
/// its result, and then how many numbers and other operands its instructions have.
///
/// This is the one place to use costs instead.
fn quality(model: &TargetModel, rule: &Rule) -> impl Ord + use<> {
    let operands = || rule.steps().iter().flat_map(|step| &step.operands);
    let is_fixed = |operand: &&Operand| matches!(operand, Operand::Number(Number::Literal(_)));
    (
        rule.bytes(model),
        rule.changes(model).len(),
        operands().filter(is_fixed).count(),
        operands().count(),
    )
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
    let powers = (0..32).map(|bit| 1u32 << bit);
    let near = powers.flat_map(|power| [power - 1, power, power + 1, !power, power.wrapping_neg()]);
    let mut values: Vec<_> = near
        .chain(0..32)
        .chain([0x1234_5678, 0x8765_4321])
        .collect();
    values.sort_unstable();
    values.dedup();
    let all = values.iter().enumerate().map(|(index, value)| {
        let named = names.iter().enumerate().map(|(place, name)| {
            // Only the first one gets every value. The others are small.
            let value = if place == 0 {
                *value
            } else {
                (index % 32) as u32
            };
            (name.clone(), i64::from(value as i32))
        });
        named.collect()
    });
    all.filter(|constants| has_result(pattern, constants))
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
        let groups = [wrong.map(rule).concat(), rule(right)].into();
        let judged = judge(&model, groups, Duration::ZERO, 1).unwrap();
        let counts = |judged: &Judged| (judged.wrong, judged.undecided.len());
        let counts: Vec<_> = judged.iter().map(counts).collect();
        assert_eq!(counts, [(wrong.len(), 0), (0, 1)]);
    }
}
