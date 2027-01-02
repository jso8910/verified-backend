//! Whether a `combine` rule makes expressions cheaper with a set of selection rules, so that it
//! is worth a proof. **Nothing here says that a rule is right.** The numbers come from
//! `Compiler::compare_sides`, and only `Cost::is_cheaper_step` compares them.
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError},
    time::{Duration, Instant},
};

use rules::{
    Action, Rule, RuleSet,
    cases::KnownCases,
    compiler::{Compiler, NoCosts, NotCompared, Side, Sides, with_enough_stack},
    cost::Cost,
    work_list::{NoList, replaced_operation},
};
use serde::{Deserialize, Serialize};

use crate::{
    log::Reason,
    review::no_list,
    texts::{answer, fill},
};

/// An answer shows at most so many different pairs of costs for each kind of constants.
const MOST_EXAMPLES: usize = 4;

/// What the costs say about one rule.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComparedSides {
    pub rule: String,
    /// It is not a rule of the submission, but an accepted `combine` rule whose cost the
    /// submission would hide (Q512).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_accepted: bool,
    /// One of these costs is only an estimate that can be too high, because the search reached
    /// its limit.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_estimate: bool,
    pub costs: Costs,
}

/// Whether a `combine` rule needs another new rule (Q549).
#[derive(Debug, PartialEq, Eq)]
pub enum Need {
    None,
    Shown,
    /// This does not show it. With the reason.
    Unknown(String),
}

/// `with` compares the rule with the whole submission, and `without` without the other rule.
pub fn need(with: &ComparedSides, without: &ComparedSides) -> Need {
    if with.waits() {
        return Need::None;
    }
    // Q554: the right cost could say something else.
    if with.is_estimate || without.is_estimate {
        return Need::Unknown(answer("estimated costs").into());
    }
    match &without.costs {
        Costs::Worthwhile | Costs::Unknown => Need::None,
        Costs::Undecided { why, .. } => Need::Unknown(why.clone()),
        Costs::Dearer { .. }
        | Costs::NotCheaper { .. }
        | Costs::PartlyCheaper { .. }
        | Costs::NoCost { .. }
        | Costs::NoRule { .. } => Need::Shown,
    }
}

/// Only [`Costs::Worthwhile`] and [`Costs::Unknown`] let a rule go on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Costs {
    /// A `combine` rule is cheaper for all constants that it allows. A `select` rule does not
    /// cost more for all of them, because the compiler only takes it where it is the best.
    Worthwhile,
    /// A `select` rule costs more than the others that can be used wherever it can (Q527), for
    /// all of its constants.
    Dearer { examples: Vec<Example> },
    /// Nobody knows whether a `select` rule costs more, because the search reached its limit or
    /// the solver had no answer in time. It does not wait (Q514).
    Unknown,
    /// A `combine` rule is cheaper for none of its constants. No examples if there are none.
    NotCheaper { examples: Vec<Example> },
    /// Only for some of them.
    PartlyCheaper {
        cheaper: Vec<Example>,
        others: Vec<Example>,
    },
    /// For these constants, the rules cannot write one of the sides, or both. So there is
    /// nothing to compare.
    NoCost { examples: Vec<Example> },
    /// This side of a `combine` rule has an operation that no selection rule covers for any
    /// registers. LLVM replaces it before, so the compiler cannot use the rule.
    NoRule { side: Undecided, operation: String },
    /// Nobody knows one of the costs of a `combine` rule. This is neither cheaper nor not
    /// cheaper.
    Undecided { side: Undecided, why: String },
}

/// The side whose cost nobody knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Undecided {
    Pattern,
    Replacement,
    /// It is not known for which constants the rule applies.
    Constants,
}

/// The costs of both sides for some constants, with values for which they are like this.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Example {
    pub constants: BTreeMap<String, i64>,
    /// None if the rules cannot write this side.
    pub before: Option<Price>,
    pub after: Option<Price>,
}

/// The numbers of a [`Cost`]. They are only shown, so nothing here compares them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Price {
    pub cycles: u32,
    /// Logs from before this number was compared do not have it.
    #[serde(default)]
    pub overwritten: u32,
    pub registers: u32,
    pub bytes: u32,
    pub flags: u32,
}

impl From<Cost> for Price {
    fn from(cost: Cost) -> Self {
        Self {
            cycles: cost.cycles,
            overwritten: cost.overwritten,
            registers: cost.registers,
            bytes: cost.bytes,
            flags: cost.flags,
        }
    }
}

impl ComparedSides {
    /// Whether the submission waits because of this rule.
    pub fn waits(&self) -> bool {
        !matches!(self.costs, Costs::Worthwhile | Costs::Unknown)
    }

    /// Why the rule waits, for its agent. None if it does not.
    pub fn why_it_waits(&self) -> Option<String> {
        let rule = format!("`{}`", self.rule);
        let fill = |name, values: &[(&str, &dyn std::fmt::Display)]| {
            let rule: (&str, &dyn std::fmt::Display) = ("rule", &rule);
            fill(name, &[&[rule], values].concat())
        };
        Some(match &self.costs {
            Costs::Worthwhile | Costs::Unknown => return None,
            Costs::Dearer { examples } => {
                let costs = select_sides(examples);
                fill("dearer select", &[("costs", &costs)])
            }
            Costs::NotCheaper { examples } if examples.is_empty() => fill("never applies", &[]),
            Costs::NotCheaper { examples } => fill("not cheaper", &[("costs", &sides(examples))]),
            Costs::PartlyCheaper { cheaper, others } => fill(
                "partly cheaper",
                &[("cheaper", &sides(cheaper)), ("others", &sides(others))],
            ),
            Costs::NoCost { examples } => {
                let what = match self.is_accepted {
                    true => "accepted without a cost",
                    false => "no cost",
                };
                fill(what, &[("costs", &sides(examples))])
            }
            Costs::NoRule { side, operation } => {
                let side = answer(match side {
                    Undecided::Replacement => "side replacement",
                    Undecided::Pattern | Undecided::Constants => "side pattern",
                });
                let what = match self.is_accepted {
                    true => "accepted without a rule",
                    false => "no rule for an operation",
                };
                fill(what, &[("side", &side), ("operation", operation)])
            }
            Costs::Undecided { side, why } => {
                let side = answer(match side {
                    Undecided::Pattern => "pattern unknown",
                    Undecided::Replacement => "replacement unknown",
                    Undecided::Constants => "constants unknown",
                });
                let what = match self.is_accepted {
                    true => "accepted undecided",
                    false => "undecided costs",
                };
                fill(what, &[("side", &side), ("why", why)])
            }
        })
    }
}

fn sides(examples: &[Example]) -> String {
    shown(examples, ["both prices", "price"])
}

fn select_sides(examples: &[Example]) -> String {
    shown(examples, ["prices with a select", "price of a select"])
}

/// With the names of the texts for both sides together, and for each of them.
fn shown(examples: &[Example], [both, one]: [&str; 2]) -> String {
    let price = |price: Option<Price>| match price {
        Some(price) => {
            let Price {
                cycles,
                overwritten,
                registers,
                bytes,
                flags,
            } = price;
            let values: [(&str, &dyn std::fmt::Display); 5] = [
                ("cycles", &cycles),
                ("overwritten", &overwritten),
                ("registers", &registers),
                ("bytes", &bytes),
                ("flags", &flags),
            ];
            fill(one, &values)
        }
        None => answer("no price").into(),
    };
    let examples = examples.iter().map(|example| {
        let (before, after) = (price(example.before), price(example.after));
        let costs = fill(both, &[("before", &before), ("after", &after)]);
        if example.constants.is_empty() {
            return costs;
        }
        let constants = example.constants.iter();
        let constants: Vec<_> = constants
            .map(|(name, value)| format!("{name} = {value}"))
            .collect();
        let constants = constants.join(", ");
        fill(
            "prices for constants",
            &[("constants", &constants), ("costs", &costs)],
        )
    });
    examples.collect::<Vec<_>>().join("; ")
}

pub fn is_combine(rule: &Rule) -> bool {
    matches!(rule.action, Action::Combine(_))
}

pub fn is_rewrite(rule: &Rule) -> bool {
    matches!(rule.action, Action::Rewrite(_))
}

/// What both sides of a rule cost, or why nobody knows it.
pub type Known = Result<Vec<Sides>, (Undecided, String)>;

/// The cases of all comparisons of a rule together, for whoever asks whether something holds for
/// all of them. If nobody knows one comparison, nobody knows that.
pub fn all_cases(comparisons: Vec<Known>) -> Known {
    let all = comparisons.into_iter().collect::<Result<Vec<_>, _>>();
    all.map(|sides| sides.concat())
}

/// Compares each of these rules with these selection rules, which include its own ones. The
/// rules have passed all checks. An error says nothing about them. `rewrite` rules are left out.
pub fn compare(
    cases: &Arc<KnownCases>,
    selection: &RuleSet,
    rules: &[&Rule],
) -> Result<Vec<ComparedSides>, (Reason, String)> {
    let rules: Vec<_> = rules.iter().filter(|rule| !is_rewrite(rule)).collect();
    let rules = rules.iter().map(|rule| (selection, **rule));
    compare_all(cases, rules, |rule, comparisons| {
        // A `select` rule waits only if it costs more in both comparisons (Q650).
        let known = all_cases(comparisons);
        let is_estimate = matches!(&known, Ok(sides) if sides.iter().any(|side| side.is_estimate));
        let costs = without_rule(rule, selection).unwrap_or_else(|| match known {
            Ok(sides) => judge(rule, &sides),
            Err((side, why)) if is_combine(rule) => Costs::Undecided { side, why },
            Err(_) => Costs::Unknown,
        });
        ComparedSides {
            rule: rule.name.clone(),
            is_accepted: false,
            is_estimate: is_estimate && !matches!(costs, Costs::NoRule { .. }),
            costs,
        }
    })
}

fn without_rule(rule: &Rule, selection: &RuleSet) -> Option<Costs> {
    let Action::Combine(replacement) = &rule.action else {
        return None;
    };
    let sides = [
        (Undecided::Pattern, &rule.pattern),
        (Undecided::Replacement, replacement),
    ];
    sides.into_iter().find_map(|(side, tree)| {
        let operation = replaced_operation(tree, selection)?.name().to_owned();
        Some(Costs::NoRule { side, operation })
    })
}

/// The accepted `combine` rules of which nobody would know the costs of both sides any more,
/// with the selection rules before and after a submission. The compiler needs them to use a
/// rule. One that is only not cheaper any more is not among them, and neither is one that has
/// no cost without the submission either: that is not the fault of its agent. `compare` is
/// [`compare`] for the model.
pub fn lost_costs(
    mut compare: impl FnMut(&RuleSet, &[&Rule]) -> Result<Vec<ComparedSides>, (Reason, String)>,
    [before, after]: [&RuleSet; 2],
    combines: &[&Rule],
) -> Result<Vec<ComparedSides>, (Reason, String)> {
    let is_lost = |compared: &ComparedSides| {
        matches!(
            compared.costs,
            Costs::Undecided { .. } | Costs::NoCost { .. } | Costs::NoRule { .. }
        )
    };
    let now = compare(after, combines)?.into_iter().zip(combines);
    let now: Vec<_> = now.filter(|(compared, _)| is_lost(compared)).collect();
    let rules: Vec<_> = now.iter().map(|(_, rule)| **rule).collect();
    let earlier = compare(before, &rules)?;
    let lost = now.into_iter().zip(earlier);
    let lost = lost.filter(|(_, earlier)| !is_lost(earlier));
    let accepted = lost.map(|((compared, _), _)| ComparedSides {
        is_accepted: true,
        ..compared
    });
    Ok(accepted.collect())
}

/// The same for rules that each have their own selection rules. `judge` says what the costs of a
/// rule mean. It gets one comparison for a `combine` rule, and for a `select` rule those of
/// [`Compiler::compare_selection`]. None of them is a `rewrite` rule.
pub fn compare_all<'a, T: Send>(
    cases: &Arc<KnownCases>,
    rules: impl Iterator<Item = (&'a RuleSet, &'a Rule)> + Send,
    judge: impl Fn(&Rule, Vec<Known>) -> T + Sync,
) -> Result<Vec<T>, (Reason, String)> {
    let model = cases.model;
    let compare = |(selection, rule): (&RuleSet, &Rule)| {
        // One question without an answer spoils everything that a compiler says afterwards.
        // So each rule has its own.
        let compiler = Compiler::with_cases(cases, selection).map_err(NoList::Refused)?;
        let comparisons = match rule.action {
            Action::Combine(_) => vec![compiler.compare_sides(rule)],
            Action::Select(_) | Action::Rewrite(_) => compiler.compare_selection(&rule.name),
        };
        let unknown = |side| match side {
            Some(Side::Before) => Undecided::Pattern,
            Some(Side::After) => Undecided::Replacement,
            None => Undecided::Constants,
        };
        let known = |sides| {
            let NotCompared { side, why } = match sides {
                Ok(sides) => return Ok(Ok(sides)),
                Err(why) => why,
            };
            let side = unknown(side);
            let error = match why {
                NoCosts::Undecided(why) => return Ok(Err((side, why))),
                NoCosts::Failed(error) => error,
            };
            let failure = compiler.failure();
            match failure.map_or(NoList::Failed(error), NoList::from) {
                // The time for a question ran out. Another set of rules can have an answer.
                late @ NoList::NoAnswer(_) => Ok(Err((side, no_list(model, late).1))),
                failed => Err(failed),
            }
        };
        let known = comparisons.into_iter().map(known);
        Ok(judge(rule, known.collect::<Result<_, _>>()?))
    };
    let compared: Result<_, _> = with_enough_stack(|| rules.map(compare).collect());
    compared.map_err(|why| no_list(model, why))
}

/// These costs of a rule, for an answer.
pub fn shown_costs<'a>(rule: &Rule, costs: impl Iterator<Item = &'a Sides>) -> String {
    let examples = examples(rule, costs);
    match is_combine(rule) {
        true => sides(&examples),
        false => select_sides(&examples),
    }
}

/// Different pairs of costs, with constants for each.
fn examples<'a>(rule: &Rule, sides: impl Iterator<Item = &'a Sides>) -> Vec<Example> {
    let mut examples: Vec<Example> = vec![];
    for side in sides {
        let new = Example {
            constants: side.constants(rule),
            before: side.before.map(Price::from),
            after: side.after.map(Price::from),
        };
        let is_same = |old: &Example| (old.before, old.after) == (new.before, new.after);
        if !examples.iter().any(is_same) {
            examples.push(new);
        }
    }
    // Small constants are the usual ones, and need the fewest instructions.
    examples.sort_by_key(|example| [example.before, example.after].map(|p| p.map(|p| p.cycles)));
    examples.truncate(MOST_EXAMPLES);
    examples
}

fn judge(rule: &Rule, sides: &[Sides]) -> Costs {
    let is_select = !is_combine(rule);
    // One that never applies does no harm either, and its agent hears that elsewhere.
    if is_select && (sides.is_empty() || !sides.iter().all(Sides::is_dearer)) {
        return Costs::Worthwhile;
    }
    let kind = |kind| examples(rule, sides.iter().filter(|side| side.is_cheaper() == kind));
    let [mut cheaper, mut others, unknown] = [Some(true), Some(false), None].map(kind);
    if is_select {
        // All cases of it, whether it needs fewer cycles or bytes or not.
        cheaper.append(&mut others);
        return Costs::Dearer { examples: cheaper };
    }
    match (cheaper.is_empty(), others.is_empty(), unknown.is_empty()) {
        (_, _, false) => Costs::NoCost { examples: unknown },
        (false, true, true) => Costs::Worthwhile,
        (false, false, true) => Costs::PartlyCheaper { cheaper, others },
        // Also without any constants for which it applies, so that it is never proved for that.
        (true, _, true) => Costs::NotCheaper { examples: others },
    }
}

/// What both sides of a `combine` rule cost with these selection rules, for whoever looks at it.
/// Nothing is decided with this. None if nobody knows.
pub fn costs_of_sides(
    cases: &Arc<KnownCases>,
    selection: &RuleSet,
    combine: &Rule,
) -> Option<String> {
    let rule = [(selection, combine)].into_iter();
    let costs = compare_all(cases, rule, |rule, comparisons| {
        let sides = all_cases(comparisons).ok()?;
        let is_cheaper = |side: &&Sides| side.is_cheaper() == Some(true);
        // Those where it is not cheaper come first, because nobody expects them.
        let (cheaper, others): (Vec<_>, Vec<_>) = sides.iter().partition(is_cheaper);
        let kinds = [others, cheaper]
            .into_iter()
            .filter(|kind| !kind.is_empty());
        let shown: Vec<_> = kinds
            .map(|kind| shown_costs(rule, kind.into_iter()))
            .collect();
        (!shown.is_empty()).then(|| shown.join("; "))
    });
    costs.ok()?.pop()?
}

/// The costs of the accepted `combine` rules for one version of the accepted rules, as far as
/// somebody has calculated them.
#[derive(Clone, Default)]
pub struct KnownCosts {
    version: Option<u64>,
    /// By the number and the name of the rule, because one change can add several.
    costs: BTreeMap<(u64, String), String>,
}

impl KnownCosts {
    pub fn of(&self, version: u64, number: u64, name: &str) -> Option<&String> {
        let costs = self.costs.get(&(number, name.into()));
        costs.filter(|_| self.version == Some(version))
    }
}

/// Calculates them one after the other, for whoever looks at them.
#[derive(Default)]
pub struct ShownCosts {
    /// Only locked to take the next rule or to store a result.
    known: Mutex<KnownCosts>,
    /// Whoever holds this calculates. It is free again after each error and panic.
    turn: Mutex<()>,
}

impl ShownCosts {
    /// Everything that is known now. If nobody else calculates, this first goes on with what is
    /// missing, until `most` has passed: at least one rule, and it never stops within one.
    /// `rules` gives the version of the accepted rules now, and their `combine` rules by number
    /// and name.
    pub fn look<R>(
        &self,
        most: Duration,
        rules: impl Fn() -> Result<(u64, BTreeMap<(u64, String), R>), String>,
        costs: impl Fn(&R) -> String,
    ) -> Result<KnownCosts, String> {
        let _turn = match self.turn.try_lock() {
            Ok(turn) => turn,
            Err(TryLockError::Poisoned(turn)) => turn.into_inner(),
            Err(TryLockError::WouldBlock) => return Ok(self.known().clone()),
        };
        let start = Instant::now();
        loop {
            let (version, all) = rules()?;
            let next = {
                let mut known = self.known();
                if known.version != Some(version) {
                    *known = KnownCosts {
                        version: Some(version),
                        costs: BTreeMap::new(),
                    };
                }
                all.iter().find(|(id, _)| !known.costs.contains_key(*id))
            };
            let Some((id, rule)) = next else {
                break;
            };
            let costs = costs(rule);
            // Otherwise it is about rules that are not the accepted ones any more.
            if rules()?.0 == version {
                self.known().costs.insert(id.clone(), costs);
            }
            if start.elapsed() >= most {
                break;
            }
        }
        Ok(self.known().clone())
    }

    fn known(&self) -> MutexGuard<'_, KnownCosts> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// With these rules, `(mul $a 1)` costs 1 cycle, by 6 rewrites inside each other. The last two
/// take the search to its limit. Then it only tries at most 4, and its estimate is 2 cycles.
#[cfg(test)]
pub const ESTIMATED: &str = "\
select end
(mul $a 7)
XOR rd=$dst ra=$a rb=$a

rewrite next
(mul $a #c)
if c >= 1 && c < 7
(mul $a #(c + 1))

rewrite dearer
(mul $a 1)
(add (sub $a $a) $a)

select sub
(sub $a $b)
SUB rd=$dst ra=$a rb=$b

select add
(add $a $b)
ADD rd=$dst ra=$a rb=$b

select add_small
(add $a #c)
if c >= 0 && c < 16
ADDI rd=$dst ra=$a imm=c

select shift
(shl $a #c)
if c >= 0 && c < 32
SLLI rd=$dst ra=$a shamt=c

rewrite shift_both
(sub $a $b)
(sub (shl $a 1) (shl $b 2))

rewrite add_one
(sub $a $b)
(sub (add $a 1) (add $b 1))";

#[cfg(test)]
mod tests {
    use std::{cell::Cell, panic, time::Duration};

    use model::TargetModel;
    use rules::work_list::WorkList;

    use super::*;
    use crate::{
        common::{model, model_within},
        unnoticed::tests::{EQUAL, WITHOUT_EQUAL, or1k},
    };

    /// They are never proved, so they may be wrong. Only what they cost counts. Nothing here
    /// writes a constant.
    const REGISTERS: &str = "select add\n(add $a $b)\nADD rd=$dst ra=$a rb=$b\n\n\
                             select mul\n(mul $a $b)\nXOR rd=$dst ra=$a rb=$b\n\n";
    /// Each step makes four products out of one, so the cost of the last one has more than 32
    /// bits.
    const QUARTER: &str = "rewrite quarter\n(mul $a #c)\nif c > 3 && (c & 3) == 0\n\
                           (add (add (mul $a #(c >> 2)) (mul $a #(c >> 2)))\
                            (add (mul $a #(c >> 2)) (mul $a #(c >> 2))))\n\n\
                           select one\n(mul $a 1)\nXOR rd=$t ra=$a rb=$a\n\
                           XOR rd=$u ra=$t rb=$a\nXOR rd=$v ra=$u rb=$a\n\
                           XOR rd=$w ra=$v rb=$a\nXOR rd=$dst ra=$w rb=$a\n\n";

    #[test]
    fn a_price_has_each_number_in_its_place() {
        let cost = Cost {
            cycles: 1,
            overwritten: 2,
            registers: 3,
            bytes: 4,
            flags: 5,
        };
        let example = Example {
            constants: BTreeMap::new(),
            before: Some(cost.into()),
            after: None,
        };
        let shown = select_sides(&[example]);
        let numbers = "1 cycles, 2 overwritten operands, 3 additional registers, 4 bytes and 5 \
                       changed flags";
        assert!(shown.contains(numbers), "{shown}");
    }

    fn compared(selection: &str, combine: &str) -> ComparedSides {
        compared_on(model("toymin"), selection, combine)
    }

    /// The first rule of `rule`, with these selection rules.
    fn compared_on(model: &TargetModel, selection: &str, rule: &str) -> ComparedSides {
        let rules = |text| RuleSet::parse(model, text).unwrap();
        let rule = rules(rule).rules.remove(0);
        let mut compared = compare(&KnownCases::new(model), &rules(selection), &[&rule]).unwrap();
        assert_eq!(compared.len(), 1);
        compared.remove(0)
    }

    /// For a trial: what each comparison of each `select` rule says.
    #[test]
    fn trial_pairs() {
        let Ok(files) = std::env::var("VB_TRIAL_RULES") else {
            return;
        };
        for file in files.split_whitespace() {
            let isa = std::path::Path::new(file).file_stem().unwrap();
            let target = match isa.to_str().unwrap() {
                "rv32im" => (isa_riscv::machine(), isa_riscv::abi::ilp32()),
                "arm7tdmi" => (isa_arm::machine(), isa_arm::abi::aapcs32()),
                "or1k" => (isa_or1k::machine(), isa_or1k::abi::abi()),
                "lanai" => (isa_lanai::machine(), isa_lanai::abi::abi()),
                other => panic!("{other}"),
            };
            let (machine, abi) = Box::leak(Box::new(target));
            let model: &'static TargetModel =
                Box::leak(Box::new(TargetModel::derive(machine, abi).unwrap()));
            let path = format!("{}/../../{file}", env!("CARGO_MANIFEST_DIR"));
            let rules = RuleSet::parse(model, &std::fs::read_to_string(path).unwrap()).unwrap();
            let (selecting, _) = rules.split_combines();
            let asked = selecting.rules.iter().filter(|rule| !is_rewrite(rule));
            let asked = asked.map(|rule| (&selecting, rule));
            let all = compare_all(&KnownCases::new(model), asked, |rule, comparisons| {
                let one = |known: Known| match known {
                    Err(_) => "unknown".to_owned(),
                    Ok(sides) => {
                        let is_gain = |side: &Sides| {
                            side.before.is_none_or(|before| side.after < Some(before))
                        };
                        let what = match sides.iter().any(is_gain) {
                            true => "needed",
                            false => "useless",
                        };
                        let cycles = |cost: Option<Cost>| cost.map_or(-1, |c| i64::from(c.cycles));
                        let first = sides.iter().find(|side| is_gain(side)).or(sides.first());
                        let first = first.map(|s| (cycles(s.before), cycles(s.after)));
                        let (before, after) = first.unwrap_or((-2, -2));
                        format!("{what}:{before}:{after}")
                    }
                };
                let texts: Vec<_> = comparisons.into_iter().map(one).collect();
                let root = match &rule.pattern {
                    rules::Node::Operation(operation, _) => operation.name(),
                    _ => "?",
                };
                format!("{root} {} {}", rule.name, texts.join(" "))
            });
            for text in all.unwrap() {
                println!("PAIR {file} {text}");
            }
        }
    }

    /// For a trial: the state of each rule in the files that the variable names.
    #[test]
    fn trial_states() {
        let Ok(files) = std::env::var("VB_TRIAL_RULES") else {
            return;
        };
        for file in files.split_whitespace() {
            let isa = std::path::Path::new(file).file_stem().unwrap();
            let target = match isa.to_str().unwrap() {
                "rv32im" => (isa_riscv::machine(), isa_riscv::abi::ilp32()),
                "arm7tdmi" => (isa_arm::machine(), isa_arm::abi::aapcs32()),
                "or1k" => (isa_or1k::machine(), isa_or1k::abi::abi()),
                "lanai" => (isa_lanai::machine(), isa_lanai::abi::abi()),
                other => panic!("{other}"),
            };
            let (machine, abi) = Box::leak(Box::new(target));
            let model: &'static TargetModel =
                Box::leak(Box::new(TargetModel::derive(machine, abi).unwrap()));
            let path = format!("{}/../../{file}", env!("CARGO_MANIFEST_DIR"));
            let rules = RuleSet::parse(model, &std::fs::read_to_string(path).unwrap()).unwrap();
            let (selecting, combines) = rules.split_combines();
            let all: Vec<_> = selecting.rules.iter().chain(&combines).collect();
            for one in compare(&KnownCases::new(model), &selecting, &all).unwrap() {
                let text = format!("{:?}", one.costs);
                let kind = text.split([' ', '{']).next().unwrap();
                let is_combine = combines.iter().any(|rule| rule.name == one.rule);
                let what = if is_combine { "combine" } else { "select" };
                println!(
                    "STATE {file} {what} {} {kind} {}",
                    one.rule, one.is_estimate
                );
            }
        }
    }

    /// A `select` rule, which is one of the selection rules.
    fn selected_on(model: &TargetModel, rule: &str, others: &str) -> ComparedSides {
        compared_on(model, &[rule, "\n\n", others].concat(), rule)
    }

    /// Q514: only a `select` rule that certainly costs more waits. For a `combine` rule, the
    /// same is no yes.
    #[test]
    fn a_select_rule_goes_on_if_nobody_knows_the_costs() {
        // No rule needs more additional registers than `far`, so these count for it.
        let times = "(mul $a 0x40000000)";
        let far =
            format!("select far\n(add (add {times} {times}) {times})\nSUB rd=$dst ra=$a rb=$a\n");
        let one = QUARTER.find("select one").unwrap();
        let one = [
            &QUARTER[..one],
            "select one\n(mul $a 1)\nXOR rd=$dst ra=$a rb=$a\n",
        ]
        .concat();
        let others = [REGISTERS, &one].concat();
        let answer = selected_on(model("toymin"), &far, &others);
        assert_eq!(answer.costs, Costs::Unknown, "the limit of the search");
        assert!(!answer.waits());
        assert_eq!(answer.why_it_waits(), None);

        // The solver has no time, and no example says for which constants `other` applies.
        let slow = model_within("toymin", Duration::ZERO);
        let odd = "(mul $a #c)\nif c * 3 == 21";
        let select = format!("select odd\n{odd}\nSUB rd=$dst ra=$a rb=$a\n");
        let other = "select other\n(mul $a #c)\nif c * 5 == 35\nSUB rd=$dst ra=$a rb=$a\n";
        let answer = selected_on(slow, &select, other);
        assert_eq!(answer.costs, Costs::Unknown, "no answer of the solver");
        assert!(!answer.waits());
        let combine = format!("combine odd\n{odd}\n(add $a $a)\n");
        let answer = compared_on(slow, &[REGISTERS, other].concat(), &combine);
        assert!(
            matches!(answer.costs, Costs::Undecided { .. }),
            "{answer:?}"
        );
        assert!(answer.waits());
    }

    /// Q527: a rule that changes the flags cannot be used where one that leaves them alone can.
    #[test]
    fn only_rules_that_can_be_used_as_widely_count_for_a_select_rule() {
        let model = model("toyshort");
        let copy = "select copy\n  (copy $a)\n  MOV rd=$dst rs=$a\n";
        let slow = "select slow\n  (copy $a)\n  MOV rd=$t rs=$a\n  MOV rd=$u rs=$t\n  \
                    MOV rd=$dst rs=$u\n";
        let answer = selected_on(model, slow, copy);
        assert!(matches!(answer.costs, Costs::Dearer { .. }), "{answer:?}");
        assert!(answer.waits());
        let flags = [copy, "  CMP rs=$dst rb=$dst\n"].concat();
        let answer = selected_on(model, slow, &flags);
        assert_eq!(answer.costs, Costs::Worthwhile);
        // A value in between changes nothing (Q637).
        let shorter = "select shorter\n  (copy $a)\n  MOV rd=$t rs=$a\n  MOV rd=$dst rs=$t\n";
        let answer = selected_on(model, slow, shorter);
        assert!(matches!(answer.costs, Costs::Dearer { .. }), "{answer:?}");
    }

    /// Q651: also if a last resort is cheaper, see [`WITHOUT_EQUAL`].
    #[test]
    fn a_select_rule_waits_if_a_last_resort_is_cheaper() {
        // 3 cycles, and the last resort costs 2.
        let longer = "ORI rd=$t ra=$a imm=0\nSFEQI ra=$t imm=c";
        let longer = EQUAL.replace("SFEQI ra=$a imm=c", longer);
        let [opposite, general, constant] = WITHOUT_EQUAL;
        for (others, waits) in [
            (vec![opposite], true),
            (vec![opposite, general, constant], true),
            // 4 cycles for the rule with two registers, and more for the constant.
            (vec![general, constant], false),
        ] {
            let answer = selected_on(or1k(), &longer, &others.join("\n\n"));
            assert_eq!(answer.waits(), waits, "{answer:?}");
        }
    }

    /// Cheaper for small constants, and no way to write the others.
    #[test]
    fn a_rule_without_a_cost_for_some_constants_is_not_worthwhile() {
        let small = "select small\n(mul $a #c)\nif c >= 0 && c < 4\n\
                     XOR rd=$t ra=$a rb=$a\nXOR rd=$dst ra=$t rb=$a\n\n";
        let combine = |condition| format!("combine one\n(mul $a #c)\n{condition}(add $a $a)\n");
        let rules = [REGISTERS, small].concat();
        let answer = compared(&rules, &combine("if c >= 0 && c < 4\n"));
        assert_eq!(answer.costs, Costs::Worthwhile);
        let answer = compared(&rules, &combine(""));
        assert!(matches!(answer.costs, Costs::NoCost { .. }), "{answer:?}");
        assert!(answer.waits());
    }

    #[test]
    fn a_rule_that_never_applies_waits_and_says_so() {
        let answer = compared(
            REGISTERS,
            "combine never\n(add $a #c)\nif c < 0 && c > 0\n$a\n",
        );
        assert!(answer.waits());
        let why = answer.why_it_waits().unwrap();
        assert!(why.contains("its condition allows no constants"), "{why}");
    }

    /// For the list of the accepted rules.
    #[test]
    fn both_sides_of_a_rule_have_costs() {
        let model = model("toymin");
        let shown = |selection: &str, combine: &str| {
            let rules = |text| RuleSet::parse(model, text).unwrap();
            costs_of_sides(
                &KnownCases::new(model),
                &rules(selection),
                &rules(combine).rules[0],
            )
        };
        let cheaper = "combine one\n(add (add $a $a) $a)\n(add $a $a)\n";
        assert_eq!(
            shown(REGISTERS, cheaper).unwrap(),
            "Pattern: 2 cycles and 8 bytes, replacement: 1 cycles and 4 bytes"
        );
        // An accepted rule can get dearer than what it replaces.
        let small = "select small\n(mul $a #c)\nif c >= 0 && c < 4\n\
                     XOR rd=$t ra=$a rb=$a\nXOR rd=$dst ra=$t rb=$a\n\n";
        let rules = [REGISTERS, small].concat();
        let costs = shown(&rules, "combine one\n(mul $a #c)\n(add $a $a)\n").unwrap();
        let (unknown, cheaper) = costs.split_once("; ").unwrap();
        assert!(unknown.contains("Pattern: no way to write it"), "{costs}");
        assert!(cheaper.contains("Pattern: 2 cycles and 8 bytes"), "{costs}");
        let far = "combine far\n(mul $a 0x40000000)\n(add $a $a)\n";
        assert_eq!(shown(&[REGISTERS, QUARTER].concat(), far), None);
    }

    /// Two rules of the same change.
    fn two_rules() -> BTreeMap<(u64, String), &'static str> {
        ["a", "b"].map(|name| ((1, name.into()), name)).into()
    }

    fn names(known: &KnownCosts, version: u64) -> Vec<&'static str> {
        let is_known = |name: &&str| known.of(version, 1, name).is_some();
        ["a", "b"].into_iter().filter(is_known).collect()
    }

    /// One answer does not have to calculate everything, and nobody waits for another one.
    #[test]
    fn a_later_look_goes_on_with_the_costs() {
        let shown = ShownCosts::default();
        let rules = || Ok((7, two_rules()));
        let meanwhile = Cell::new(vec![]);
        let look = || {
            let costs = |rule: &&str| {
                // If this waited for the first one, the test would never end.
                let never = |_: &&str| panic!("two calculate at the same time");
                let second = shown.look(Duration::MAX, rules, never).unwrap();
                meanwhile.set(names(&second, 7));
                rule.to_string()
            };
            shown.look(Duration::ZERO, rules, costs).unwrap()
        };
        assert_eq!(names(&look(), 7), ["a"]);
        assert_eq!(meanwhile.take(), [""; 0]);
        let known = look();
        assert_eq!(names(&known, 7), ["a", "b"]);
        assert_eq!(meanwhile.take(), ["a"]);
        assert_eq!(known.of(7, 1, "b").unwrap(), "b");
        assert_eq!(names(&known, 8), [""; 0], "for other accepted rules");
    }

    #[test]
    fn costs_for_rules_that_have_changed_are_not_stored() {
        let shown = ShownCosts::default();
        let version = Cell::new(1);
        let rules = || Ok((version.get(), two_rules()));
        let costs = |rule: &&str| {
            version.set(2);
            rule.to_string()
        };
        let known = shown.look(Duration::ZERO, rules, costs).unwrap();
        assert_eq!(names(&known, 1), [""; 0]);
        assert_eq!(names(&known, 2), [""; 0]);
        let known = shown.look(Duration::MAX, rules, costs).unwrap();
        assert_eq!(names(&known, 2), ["a", "b"]);
    }

    #[test]
    fn a_look_goes_on_after_a_failure() {
        let shown = ShownCosts::default();
        let rules = || Ok((1, two_rules()));
        let look = |costs: fn(&&str) -> String| shown.look(Duration::MAX, rules, costs).unwrap();
        let fails = panic::AssertUnwindSafe(|| look(|_| panic!("a mistake")));
        assert!(panic::catch_unwind(fails).is_err());
        let error = shown.look(
            Duration::MAX,
            || Err("no state".into()),
            |_: &&str| "".into(),
        );
        assert_eq!(error.err().unwrap(), "no state");
        assert_eq!(names(&look(|rule| rule.to_string()), 1), ["a", "b"]);
    }

    /// Neither cheaper nor not cheaper, whichever side has no answer.
    #[test]
    fn nobody_knows_a_cost_that_is_too_large() {
        let far = "(mul $a 0x40000000)";
        for (pattern, replacement, side) in [
            (far, "(add $a $a)", "the cost of the pattern"),
            ("(add $a $a)", far, "the cost of the replacement"),
        ] {
            let combine = format!("combine far\n{pattern}\n{replacement}\n");
            let answer = compared(&[REGISTERS, QUARTER].concat(), &combine);
            assert!(
                matches!(answer.costs, Costs::Undecided { .. }),
                "{answer:?}"
            );
            let why = answer.why_it_waits().unwrap();
            assert!(why.starts_with("`far` waits without a proof"), "{why}");
            assert!(why.contains(side), "{why}");
        }
    }

    /// Q512: only what this change hides.
    #[test]
    fn a_change_can_hide_the_costs_of_an_accepted_rule() {
        const TIMES: &str = "select times\n(mul $a #c)\nXOR rd=$t ra=$a rb=$a\n\
                             XOR rd=$dst ra=$t rb=$a\n\n";
        const MOVE: &str = "select far\n(mul $a 0x40000000)\nMOV rd=$dst ra=$a\n\n";
        let model = model("toymin");
        let rules = |parts: &[&str]| RuleSet::parse(model, &parts.concat()).unwrap();
        let combine = rules(&["combine twice\n(mul $a 0x40000000)\n(add $a $a)\n"]);
        let lost = |before: &[&str], after: &[&str]| {
            let sets = [&rules(before), &rules(after)];
            lost_costs(
                |rules, combines| compare(&KnownCases::new(model), rules, combines),
                sets,
                &[&combine.rules[0]],
            )
            .unwrap()
        };
        let known = [REGISTERS, TIMES];
        for (after, expected) in [
            (
                &[REGISTERS, QUARTER],
                "does not know the cost of the pattern",
            ),
            (&[REGISTERS, "\n"], "cannot write both of its sides"),
        ] {
            let [compared] = &lost(&known, after)[..] else {
                panic!("one rule");
            };
            assert!(compared.waits());
            let why = compared.why_it_waits().unwrap();
            assert!(why.starts_with("`twice` is an accepted rule"), "{why}");
            assert!(why.contains(expected), "{why}");
        }
        // It is not cheaper any more, so the compiler does not use it, but it knows why.
        assert_eq!(lost(&known, &[REGISTERS, TIMES, MOVE]), []);
        // Nobody knew the costs before.
        assert_eq!(lost(&[REGISTERS], &[REGISTERS, QUARTER]), []);
        assert_eq!(lost(&[REGISTERS, QUARTER], &[REGISTERS]), []);
        assert_eq!(lost(&[REGISTERS], &known), []);
    }

    /// LLVM replaces such an operation before the rules see it.
    #[test]
    fn an_operation_without_a_rule_is_named() {
        let (add, _) = REGISTERS.split_once("select mul").unwrap();
        let model = model("toymin");
        let [before, after] = [REGISTERS, add].map(|text| RuleSet::parse(model, text).unwrap());
        for (sides, name) in [
            ("(add (mul $a $b) $b)\n$a", "pattern"),
            ("(add (add $a $a) $b)\n(mul $a $b)", "replacement"),
        ] {
            let combine = format!("combine one\n{sides}\n");
            assert_eq!(compared(REGISTERS, &combine).costs, Costs::Worthwhile);
            let why = compared(add, &combine).why_it_waits().unwrap();
            assert!(why.contains(&format!("its {name} has `mul`")), "{why}");
            let combine = RuleSet::parse(model, &combine).unwrap();
            let lost = lost_costs(
                |rules, combines| compare(&KnownCases::new(model), rules, combines),
                [&before, &after],
                &[&combine.rules[0]],
            )
            .unwrap();
            let why = lost[0].why_it_waits().unwrap();
            assert!(why.contains(&format!("`mul` in its {name}")), "{why}");
        }
    }

    /// Q554: an estimate can be too high, so it shows no need.
    #[test]
    fn an_estimate_shows_no_need() {
        let combine = "combine one\n(add (add $a $b) $b)\n(mul $a 1)\n";
        let other = "select new\n(mul $a 1)\nXOR rd=$dst ra=$a rb=$a\n";
        // Without a rule for all registers, `one` would have no cost at all.
        let any = "select any\n(mul $a $b)\nXOR rd=$t ra=$a rb=$b\nXOR rd=$u ra=$t rb=$b\n\
                   XOR rd=$dst ra=$u rb=$b";
        let need = |rules: &str| {
            let rules = format!("{rules}\n\n{any}\n");
            let [with, without] = [&format!("{rules}\n{other}"), &rules]
                .map(|rules| compared_on(model("toymin"), rules, combine));
            assert!(!with.waits(), "{with:?}");
            super::need(&with, &without)
        };
        // Without the limit of the search, `one` is worthwhile without `new` too.
        let Need::Unknown(why) = need(ESTIMATED) else {
            panic!("the need is not known");
        };
        assert!(why.contains("only an estimate"), "{why}");
        // These two take the search to its limit.
        let exact: Vec<_> = ESTIMATED.split("\n\n").collect();
        let grows = |rule: &&&str| {
            rule.starts_with("rewrite shift_both") || rule.starts_with("rewrite add_one")
        };
        let exact: Vec<_> = exact.iter().filter(|rule| !grows(rule)).copied().collect();
        assert_eq!(need(&exact.join("\n\n")), Need::None);
        // Without a way to be cheaper alone, the need is shown.
        let dear: Vec<_> = exact
            .iter()
            .filter(|rule| !rule.starts_with("rewrite next"))
            .copied()
            .collect();
        assert_eq!(need(&dear.join("\n\n")), Need::Shown);
    }

    /// Q522: an estimate still decides whether a rule is worth a proof, and no warning changes.
    #[test]
    fn an_estimate_is_enough_for_a_proof() {
        let model = model("toymin");
        let step = "XOR rd=$dst ra=$a rb=$a";
        let new = format!("select new\n(mul $a 1)\n{step}\n");
        assert_eq!(selected_on(model, &new, ESTIMATED).costs, Costs::Worthwhile);
        // The estimate is 2 cycles, and 1 would be right.
        let more = "XOR rd=$t ra=$a rb=$a\nXOR rd=$u ra=$t rb=$a";
        let dearer = format!(
            "select more\n(mul $a 1)\n{more}\n{}\n",
            step.replace("ra=$a", "ra=$u")
        );
        let answer = selected_on(model, &dearer, ESTIMATED);
        assert!(matches!(answer.costs, Costs::Dearer { .. }), "{answer:?}");
        let combine = "combine less\n(add (mul $a 1) $a)\n(add $a $a)\n";
        // Nothing here writes the 1 into a register, so this rule does not count.
        let any = format!("{ESTIMATED}\n\nselect mul\n(mul $a $b)\nXOR rd=$dst ra=$a rb=$b\n");
        let answer = compared_on(model, &any, combine);
        assert_eq!(answer.costs, Costs::Worthwhile);

        // With a rule for any registers, because LLVM replaces `mul` without one.
        let rules = [&dearer, "\n", &new, "\n", &any].concat();
        let rules = RuleSet::parse(model, &rules).unwrap();
        let warnings = WorkList::new(model, &rules).unwrap().warnings;
        // They have a search of their own, which says nothing at its limit.
        assert_eq!(warnings, []);
    }

    /// The rules can write only one side.
    #[test]
    fn a_side_without_a_way_is_not_compared() {
        let known = "2 cycles and 8 bytes";
        let none = "no way to write it";
        let (sum, other) = ("(add (add $a $a) $a)", "(add $a 5)");
        for (pattern, replacement, before, after) in
            [(sum, other, known, none), (other, sum, none, known)]
        {
            let combine = format!("combine one\n{pattern}\n{replacement}\n");
            let answer = compared(REGISTERS, &combine);
            assert!(matches!(answer.costs, Costs::NoCost { .. }), "{answer:?}");
            let why = answer.why_it_waits().unwrap();
            let costs = format!("Pattern: {before}, replacement: {after}");
            assert!(why.ends_with(&costs), "{why}");
        }
    }
}
