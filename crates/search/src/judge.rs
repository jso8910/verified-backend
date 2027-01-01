//! Decides about candidates, wherever they come from: rules go in, and proved rules
//! come out.
//!
//! Only the prover says that a rule is right. Random inputs, which
//! [`prover::decide`] tries first, sort out most of the wrong ones.
use std::{
    collections::{BTreeMap, BTreeSet},
    mem,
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
    cost::RuleCost,
    number::{Constants, Number, NumberOperator},
    test::Failure,
};

use crate::limits::{Limits, solver_time};

/// What is known about the candidates for one pattern.
#[derive(Clone, Debug, Default)]
pub struct Judged {
    /// The best ones first. Each applies to constants that those before it do not
    /// apply to. If it is not for one single constant, only others like it count.
    pub proved: Vec<Rule>,
    /// The solver did not decide these in time, or cannot describe them, with the
    /// reason. They are neither right nor wrong.
    pub undecided: Vec<(Rule, String)>,
    /// The places of the wrong ones among the candidates. If these come in several parts,
    /// each part counts from 0.
    pub wrong: Vec<usize>,
    /// Not decided, because a better one is proved for the same constants.
    pub unneeded: usize,
    /// How many candidates the solver was asked about.
    pub questions: usize,
    /// Whether the proved rules apply to all constants that were tried.
    pub is_complete: bool,
    /// The solver's time for all proofs of the pattern, also those for
    /// [`Group::proved`].
    pub used: Duration,
    pub time: Duration,
}

/// The rules for one pattern.
#[derive(Clone, Debug, Default)]
pub struct Group {
    /// Rules that this has proved before. They are not proved again.
    pub proved: Vec<Rule>,
    pub candidates: Vec<Rule>,
    /// What earlier proofs for this pattern took, from [`Judged::used`].
    pub used: Duration,
}

impl Group {
    pub fn new(candidates: Vec<Rule>) -> Self {
        Self {
            proved: vec![],
            candidates,
            used: Duration::ZERO,
        }
    }
}

/// Decides about groups of candidates, several at the same time.
///
/// An error means that the prover or the random tester has a mistake.
pub fn judge(
    model: &TargetModel,
    groups: &[Group],
    limits: impl Into<Limits>,
    threads: usize,
) -> Result<Vec<Judged>, String> {
    judge_and_say(model, groups, limits, threads, &|_, _| ())
}

/// Like [`judge`]. Calls `end` with the index of each group and its result, as soon as
/// it is decided.
pub fn judge_and_say(
    model: &TargetModel,
    groups: &[Group],
    limits: impl Into<Limits>,
    threads: usize,
    end: &(dyn Fn(usize, &Judged) + Sync),
) -> Result<Vec<Judged>, String> {
    let limits = limits.into();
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
                    let mut judging = Judging::new(group.proved.clone(), group.used);
                    let result = judging.go_on(model, &group.candidates, false, limits);
                    let result = result.map(|()| judging.judged);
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

/// Decides about the candidates for one pattern, the best ones first. They can come in
/// several parts, each behind the one before. The result is the same as with all of
/// them at once.
#[derive(Clone, Debug, Default)]
pub struct Judging {
    pub judged: Judged,
    /// Proved before, and their turn has not come yet.
    known: Vec<Rule>,
    has_begun: bool,
    /// The constants for which there is no proved rule yet.
    missing: Vec<Constants>,
    /// The same without rules for one single constant. A few of these can cover every
    /// constant that is tried, but not all that a more general rule is for.
    missing_in_general: Vec<Constants>,
}

impl Judging {
    /// `proved` are rules that are not proved again, and `used` is what earlier proofs for
    /// this pattern took.
    pub fn new(proved: Vec<Rule>, used: Duration) -> Self {
        Self {
            judged: Judged {
                used,
                ..Judged::default()
            },
            known: proved,
            ..Self::default()
        }
    }

    /// Whether a candidate could still be needed that is not for one single constant.
    pub fn is_open(&self) -> bool {
        !self.has_general() || !self.missing_in_general.is_empty()
    }

    /// Without any constants, one proved rule is enough.
    fn has_general(&self) -> bool {
        self.judged.proved.iter().any(|known| only(known).is_none())
    }

    /// Whether no better rule is proved for the same constants. Once this is false, it
    /// stays false.
    pub fn needs(&self, model: &TargetModel, rule: &Rule) -> Result<bool, String> {
        let is_general = only(rule).is_none();
        let mut is_needed = match is_general {
            true => !self.has_general(),
            false => self.judged.proved.is_empty(),
        };
        let all = match is_general {
            true => &self.missing_in_general,
            false => &self.missing,
        };
        for constants in all {
            is_needed = is_needed || rule.applies(model, constants)?;
        }
        Ok(is_needed)
    }

    /// `has_more` says that more candidates can follow, all behind these.
    pub fn go_on(
        &mut self,
        model: &TargetModel,
        candidates: &[Rule],
        has_more: bool,
        limits: Limits,
    ) -> Result<(), String> {
        let start = Instant::now();
        let decoder = model.machine.isa.decode_index();
        let known = mem::take(&mut self.known);
        // A candidate has its place, and a proved rule has none.
        let known = known.iter().map(|rule| (rule, None));
        let candidates = candidates.iter().enumerate();
        let candidates = candidates.map(|(place, rule)| (rule, Some(place)));
        let rules = known.chain(candidates);
        let rules = rules.map(|(rule, place)| Ok((quality(model, &decoder, rule)?, rule, place)));
        let mut rules = rules.collect::<Result<Vec<_>, String>>()?;
        rules.sort_by_key(|(quality, ..)| *quality);
        let mut rules: Vec<_> = rules
            .into_iter()
            .map(|(_, rule, place)| (rule, place))
            .collect();
        // A rule for one single constant can be for one that is not among them.
        let single: BTreeSet<_> = rules.iter().filter_map(|(rule, _)| only(rule)).collect();
        if !self.has_begun {
            self.missing = rules
                .first()
                .map_or(vec![], |(rule, _)| constants(&rule.pattern));
            let missing = &mut self.missing;
            for (name, value) in single {
                let constants = Constants::from([(name.clone(), value)]);
                if !missing.contains(&constants) && missing.first().is_none_or(|all| all.len() == 1)
                {
                    missing.push(constants);
                }
            }
            self.missing_in_general = self.missing.clone();
        }
        let is_single =
            |(rule, place): &(&Rule, Option<_>)| place.is_some() && only(rule).is_some();
        if (self.has_begun || has_more) && rules.iter().any(is_single) {
            // Its constant would have to be known from the beginning.
            return Err("a candidate for one constant is in a list with several parts".into());
        }
        self.has_begun = true;
        if has_more {
            // Candidates that are not here can be better than these.
            let last = rules.iter().rposition(|(_, place)| place.is_some());
            let later = rules.split_off(last.map_or(0, |last| last + 1));
            self.known = later.into_iter().map(|(rule, _)| rule.clone()).collect();
        }
        for (rule, place) in rules {
            if !self.needs(model, rule)? {
                self.judged.unneeded += 1;
                continue;
            }
            let answer = match place {
                Some(place) => self.ask(model, rule, place, limits)?,
                None => Some(Answer::Proved),
            };
            match answer {
                Some(Answer::Proved) => {
                    let without = |all: &mut Vec<Constants>| {
                        let mut left = vec![];
                        for constants in mem::take(all) {
                            if !rule.applies(model, &constants)? {
                                left.push(constants);
                            }
                        }
                        *all = left;
                        Ok::<_, String>(())
                    };
                    without(&mut self.missing)?;
                    if only(rule).is_none() {
                        without(&mut self.missing_in_general)?;
                    }
                    self.judged.proved.push(rule.clone());
                }
                Some(Answer::Wrong(_)) | None => {}
                Some(Answer::Unknown(open)) => {
                    self.judged.undecided.push((rule.clone(), open.reason));
                }
                Some(Answer::Unsupported(reason)) => {
                    self.judged.undecided.push((rule.clone(), reason));
                }
            }
        }
        self.judged.is_complete = !self.judged.proved.is_empty() && self.missing.is_empty();
        self.judged.time += start.elapsed();
        Ok(())
    }

    /// `None` if the rule can never apply.
    fn ask(
        &mut self,
        model: &TargetModel,
        rule: &Rule,
        place: usize,
        limits: Limits,
    ) -> Result<Option<Answer>, String> {
        let limit = limits.next(self.judged.used);
        // Random inputs still sort out wrong ones. They need no solver, and without time
        // it does not start.
        let mut decision = match decide(model, rule, None, limit.unwrap_or_default()) {
            Err(error) if error == NEVER => {
                self.judged.wrong.push(place);
                return Ok(None);
            }
            decision => decision.map_err(|error| format!("{error}, for {}", rule.text(model)))?,
        };
        if limit.is_some() {
            // An example from random inputs needs no solver.
            let is_wrong = matches!(decision.tested, Err(Failure::Example(_)));
            self.judged.questions += usize::from(!is_wrong);
            self.judged.used += solver_time(&decision);
        } else if let Answer::Unknown(open) = &mut decision.answer {
            open.reason = limits.is_over();
        }
        if let Answer::Wrong(_) = decision.answer {
            self.judged.wrong.push(place);
        }
        Ok(Some(decision.answer))
    }
}

/// The least one is tried first. This is the order of the compiler, and then the one
/// with the fewest numbers and other operands.
pub type Quality = (RuleCost, usize, usize);

pub fn quality(model: &TargetModel, decoder: &DecodeIndex, rule: &Rule) -> Result<Quality, String> {
    with_operands(rule.priority(model, decoder), model, rule)
}

/// Never behind [`quality`], see [`Rule::least_priority`].
pub fn least_quality(model: &TargetModel, rule: &Rule) -> Result<Quality, String> {
    with_operands(rule.least_priority(model), model, rule)
}

fn with_operands(
    priority: Result<RuleCost, String>,
    model: &TargetModel,
    rule: &Rule,
) -> Result<Quality, String> {
    let priority = priority.map_err(|error| format!("{error}, for {}", rule.text(model)))?;
    let operands = || rule.steps().iter().flat_map(|step| &step.operands);
    let is_fixed = |operand: &&Operand| matches!(operand, Operand::Number(Number::Literal(_)));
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
    use crate::{LIMIT, PATTERN_LIMIT};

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

    /// Q311 and Q320: the proof that uses up the time goes on, and no new one starts.
    #[test]
    fn all_proofs_of_a_pattern_share_a_limit() {
        let (machine, abi) = (toymin::machine(), toymin::abi());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let rule = |constant: u32, number: u32| {
            let text = format!(
                "select it\n (add $a #c)\n if c == {constant}\n ADDI rd=$dst ra=$a imm={number}"
            );
            RuleSet::parse(&model, &text).unwrap().rules.remove(0)
        };
        let candidates = vec![rule(16, 16), rule(17, 17), rule(18, 19), rule(20, 20)];
        let judge = |pattern: Duration, used: Duration| {
            let limits = Limits {
                pattern,
                ..LIMIT.into()
            };
            let group = Group {
                used,
                ..Group::new(candidates.clone())
            };
            // Another pattern has its own time.
            let groups = [group, Group::new(vec![rule(16, 16)])];
            let judged = super::judge(&model, &groups, limits, 1).unwrap();
            assert_eq!(judged[1].proved.len(), usize::from(!pattern.is_zero()));
            // Random inputs still find the wrong one.
            assert_eq!(judged[0].wrong, [2]);
            judged.into_iter().next().unwrap()
        };
        let counts = |judged: &Judged| {
            let questions = judged.questions;
            (judged.proved.len(), judged.undecided.len(), questions)
        };

        let all = judge(PATTERN_LIMIT, Duration::ZERO);
        assert_eq!(counts(&all), (3, 0, 3));
        assert!(all.used > Duration::ZERO && all.used < all.time);
        let first = judge(Duration::from_nanos(1), Duration::ZERO);
        assert_eq!(counts(&first), (1, 2, 1));
        assert!(first.used > Duration::from_nanos(1));
        // What was used before counts too.
        let none = judge(PATTERN_LIMIT, PATTERN_LIMIT);
        assert_eq!(counts(&none), (0, 3, 0));
        assert_eq!(none.used, PATTERN_LIMIT);
        assert_eq!(counts(&judge(Duration::ZERO, Duration::ZERO)), (0, 3, 0));
        for (_, reason) in none.undecided {
            let expected = "the 600 seconds for all proofs of this pattern together were over";
            assert_eq!(reason, expected);
        }
    }

    /// Calls `test` with `sub`, which is wrong, `add`, and two instructions that cost
    /// more than `add`, all for `(add $a $b)` on toymin.
    fn with_rules_for_add(test: impl Fn(&TargetModel, Rule, Rule, Rule)) {
        let (machine, abi) = (toymin::machine(), toymin::abi());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let rule = |steps: &str| {
            let text = format!("select it\n (add $a $b)\n {steps}");
            RuleSet::parse(&model, &text).unwrap().rules.remove(0)
        };
        let wrong = rule("SUB rd=$dst ra=$a rb=$b");
        let right = rule("ADD rd=$dst ra=$a rb=$b");
        let longer = rule("ADD rd=$t1 ra=$a rb=$b\n ADDI rd=$dst ra=$t1 imm=0");
        test(&model, wrong, right, longer);
    }

    /// Better candidates can still follow, so its turn comes only with the last part.
    #[test]
    fn known_rule_behind_the_first_part() {
        with_rules_for_add(|model, wrong, _, known| {
            let mut judging = Judging::new(vec![known.clone()], Duration::ZERO);
            judging.go_on(model, &[wrong], true, LIMIT.into()).unwrap();
            assert!(judging.judged.proved.is_empty() && judging.is_open());
            judging.go_on(model, &[], false, LIMIT.into()).unwrap();
            assert_eq!(judging.judged.proved, [known]);
        });
    }

    /// If the first part has used up the time, the second one starts no proof.
    #[test]
    fn time_counts_over_parts() {
        with_rules_for_add(|model, wrong, right, _| {
            let limits = Limits::from(LIMIT);
            let mut judging = Judging::default();
            judging.go_on(model, &[wrong], true, limits).unwrap();
            judging.judged.used = limits.pattern;
            judging.go_on(model, &[right], false, limits).unwrap();
            let judged = &judging.judged;
            let counts = (
                judged.questions,
                judged.proved.len(),
                judged.undecided.len(),
            );
            assert_eq!(counts, (0, 0, 1));
        });
    }
}
