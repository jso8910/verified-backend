//! Whether a `combine` rule makes expressions cheaper with a set of selection rules, so that it
//! is worth a proof. **Nothing here says that a rule is right.** The numbers come from
//! `Compiler::compare_sides`, and only `Cost::is_cheaper_step` compares them.
use std::{
    collections::BTreeMap,
    sync::{Mutex, MutexGuard, PoisonError, TryLockError},
    time::{Duration, Instant},
};

use model::TargetModel;
use rules::{
    Action, Rule, RuleSet,
    compiler::{Compiler, NoCosts, NotCompared, Side, Sides, with_enough_stack},
    cost::Cost,
    work_list::NoList,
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
    pub costs: Costs,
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
    pub registers: u32,
    pub bytes: u32,
    pub flags: u32,
}

impl From<Cost> for Price {
    fn from(cost: Cost) -> Self {
        Self {
            cycles: cost.cycles,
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
                let costs = shown(examples, ["prices with a select", "price of a select"]);
                fill("dearer select", &[("costs", &costs)])
            }
            Costs::NotCheaper { examples } if examples.is_empty() => fill("never applies", &[]),
            Costs::NotCheaper { examples } => fill("not cheaper", &[("costs", &sides(examples))]),
            Costs::PartlyCheaper { cheaper, others } => fill(
                "partly cheaper",
                &[("cheaper", &sides(cheaper)), ("others", &sides(others))],
            ),
            Costs::NoCost { examples } => fill("no cost", &[("costs", &sides(examples))]),
            Costs::Undecided { side, why } => {
                let side = answer(match side {
                    Undecided::Pattern => "pattern unknown",
                    Undecided::Replacement => "replacement unknown",
                    Undecided::Constants => "constants unknown",
                });
                fill("undecided costs", &[("side", &side), ("why", why)])
            }
        })
    }
}

fn sides(examples: &[Example]) -> String {
    shown(examples, ["both prices", "price"])
}

/// With the names of the texts for both sides together, and for each of them.
fn shown(examples: &[Example], [both, one]: [&str; 2]) -> String {
    let price = |price: Option<Price>| match price {
        Some(price) => {
            let Price {
                cycles,
                registers,
                bytes,
                flags,
            } = price;
            let values: [(&str, &dyn std::fmt::Display); 4] = [
                ("cycles", &cycles),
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

/// Compares each of these rules with these selection rules, which include its own ones. The
/// rules have passed all checks. An error says nothing about them. `rewrite` rules are left out.
pub fn compare(
    model: &TargetModel,
    selection: &RuleSet,
    rules: &[&Rule],
) -> Result<Vec<ComparedSides>, (Reason, String)> {
    let compare = |rule: &&Rule| {
        // One question without an answer spoils everything that a compiler says afterwards.
        // So each rule has its own.
        let compiler = Compiler::new(model, selection).map_err(NoList::Refused)?;
        let sides = match rule.action {
            Action::Combine(_) => compiler.compare_sides(rule),
            Action::Select(_) | Action::Rewrite(_) => compiler.compare_selection(&rule.name),
        };
        let unknown = |side| match side {
            Some(Side::Before) => Undecided::Pattern,
            Some(Side::After) => Undecided::Replacement,
            None => Undecided::Constants,
        };
        let undecided = |side, why| match rule.action {
            Action::Combine(_) => Costs::Undecided { side, why },
            Action::Select(_) | Action::Rewrite(_) => Costs::Unknown,
        };
        let costs = match sides {
            Ok(sides) => judge(rule, &sides),
            Err(NotCompared { side, why }) => {
                let side = unknown(side);
                let error = match why {
                    NoCosts::Undecided(why) => {
                        let rule = rule.name.clone();
                        let costs = undecided(side, why);
                        return Ok(ComparedSides { rule, costs });
                    }
                    NoCosts::Failed(error) => error,
                };
                let failure = compiler.failure();
                match failure.map_or(NoList::Failed(error), NoList::from) {
                    // The time for a question ran out. Another set of rules can have an answer.
                    late @ NoList::NoAnswer(_) => undecided(side, no_list(model, late).1),
                    failed => return Err(failed),
                }
            }
        };
        let rule = rule.name.clone();
        Ok(ComparedSides { rule, costs })
    };
    let compared: Result<_, _> = with_enough_stack(|| {
        let rules = rules.iter();
        let compared = rules.filter(|rule| !is_rewrite(rule));
        compared.map(compare).collect()
    });
    compared.map_err(|why| no_list(model, why))
}

fn judge(rule: &Rule, sides: &[Sides]) -> Costs {
    let is_select = !is_combine(rule);
    // One that never applies does no harm either, and its agent hears that elsewhere.
    if is_select && (sides.is_empty() || !sides.iter().all(Sides::is_dearer)) {
        return Costs::Worthwhile;
    }
    let [mut cheaper, mut others, unknown] = examples(rule, sides);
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

/// Where the rule is cheaper, where it is not, and where one of the sides has no cost.
fn examples(rule: &Rule, sides: &[Sides]) -> [Vec<Example>; 3] {
    let (mut cheaper, mut others, mut unknown) = (vec![], vec![], vec![]);
    for side in sides {
        let kind = match side.is_cheaper() {
            Some(true) => &mut cheaper,
            Some(false) => &mut others,
            None => &mut unknown,
        };
        let new = Example {
            constants: side.constants(rule),
            before: side.before.map(Price::from),
            after: side.after.map(Price::from),
        };
        let is_same = |old: &Example| (old.before, old.after) == (new.before, new.after);
        if !kind.iter().any(is_same) {
            kind.push(new);
        }
    }
    // Small constants are the usual ones, and need the fewest instructions.
    for kind in [&mut cheaper, &mut others, &mut unknown] {
        kind.sort_by_key(|example| [example.before, example.after].map(|p| p.map(|p| p.cycles)));
        kind.truncate(MOST_EXAMPLES);
    }
    [cheaper, others, unknown]
}

/// What both sides of a `combine` rule cost with these selection rules, for people and agents
/// who look at it. Nothing is decided with this. None if nobody knows.
pub fn costs_of_sides(model: &TargetModel, selection: &RuleSet, combine: &Rule) -> Option<String> {
    let [cheaper, others, unknown] = with_enough_stack(|| {
        let compiler = Compiler::new(model, selection).ok()?;
        let sides = compiler.compare_sides(combine).ok()?;
        Some(examples(combine, &sides))
    })?;
    // Those where it is not cheaper come first, because nobody expects them.
    let mut all = [others, unknown, cheaper].concat();
    all.truncate(MOST_EXAMPLES);
    (!all.is_empty()).then(|| self::sides(&all))
}

/// The costs of the accepted `combine` rules for one version of the accepted rules, as far as
/// somebody has calculated them.
#[derive(Clone, Default)]
pub struct Known {
    version: Option<u64>,
    /// By the number and the name of the rule, because one change can add several.
    costs: BTreeMap<(u64, String), String>,
}

impl Known {
    pub fn of(&self, version: u64, number: u64, name: &str) -> Option<&String> {
        let costs = self.costs.get(&(number, name.into()));
        costs.filter(|_| self.version == Some(version))
    }
}

/// Calculates them one after the other, for whoever looks at them.
#[derive(Default)]
pub struct ShownCosts {
    /// Only locked to take the next rule or to store a result.
    known: Mutex<Known>,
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
    ) -> Result<Known, String> {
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
                    *known = Known {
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

    fn known(&self) -> MutexGuard<'_, Known> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, panic, time::Duration};

    use super::*;
    use crate::common::{model, model_within};

    /// They are never proved, so they may be wrong. Only what they cost counts.
    const ADDITION: &str = "select add\n(add $a $b)\nADD rd=$dst ra=$a rb=$b\n\n";
    /// Each step makes four products out of one, so the cost of the last one has more than 32
    /// bits.
    const QUARTER: &str = "rewrite quarter\n(mul $a #c)\nif c > 3 && (c & 3) == 0\n\
                           (add (add (mul $a #(c >> 2)) (mul $a #(c >> 2)))\
                            (add (mul $a #(c >> 2)) (mul $a #(c >> 2))))\n\n\
                           select one\n(mul $a 1)\nXOR rd=$t ra=$a rb=$a\n\
                           XOR rd=$u ra=$t rb=$a\nXOR rd=$v ra=$u rb=$a\n\
                           XOR rd=$w ra=$v rb=$a\nXOR rd=$dst ra=$w rb=$a\n\n";

    fn compared(selection: &str, combine: &str) -> ComparedSides {
        compared_on(model("toymin"), selection, combine)
    }

    /// The first rule of `rule`, with these selection rules.
    fn compared_on(model: &TargetModel, selection: &str, rule: &str) -> ComparedSides {
        let rules = |text| RuleSet::parse(model, text).unwrap();
        let rule = rules(rule).rules.remove(0);
        let mut compared = compare(model, &rules(selection), &[&rule]).unwrap();
        assert_eq!(compared.len(), 1);
        compared.remove(0)
    }

    /// A `select` rule, which is one of the selection rules.
    fn selected_on(model: &TargetModel, rule: &str, others: &str) -> ComparedSides {
        compared_on(model, &[rule, "\n\n", others].concat(), rule)
    }

    /// Q514: only a `select` rule that certainly costs more waits. For a `combine` rule, the
    /// same is no yes.
    #[test]
    fn a_select_rule_goes_on_if_nobody_knows_the_costs() {
        // Without temporary registers, so that these rules count for `far`.
        let times = "(mul $a 0x40000000)";
        let far =
            format!("select far\n(add (add {times} {times}) {times})\nSUB rd=$dst ra=$a rb=$a\n");
        let one = QUARTER.find("select one").unwrap();
        let one = [
            &QUARTER[..one],
            "select one\n(mul $a 1)\nXOR rd=$dst ra=$a rb=$a\n",
        ]
        .concat();
        let others = [ADDITION, &one].concat();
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
        let answer = compared_on(slow, &[ADDITION, other].concat(), &combine);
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
    }

    /// Cheaper for small constants, and no way to write the others.
    #[test]
    fn a_rule_without_a_cost_for_some_constants_is_not_worthwhile() {
        let small = "select small\n(mul $a #c)\nif c >= 0 && c < 4\n\
                     XOR rd=$t ra=$a rb=$a\nXOR rd=$dst ra=$t rb=$a\n\n";
        let combine = |condition| format!("combine one\n(mul $a #c)\n{condition}(add $a $a)\n");
        let rules = [ADDITION, small].concat();
        let answer = compared(&rules, &combine("if c >= 0 && c < 4\n"));
        assert_eq!(answer.costs, Costs::Worthwhile);
        let answer = compared(&rules, &combine(""));
        assert!(matches!(answer.costs, Costs::NoCost { .. }), "{answer:?}");
        assert!(answer.waits());
    }

    #[test]
    fn a_rule_that_never_applies_waits_and_says_so() {
        let answer = compared(
            ADDITION,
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
            costs_of_sides(model, &rules(selection), &rules(combine).rules[0])
        };
        let cheaper = "combine one\n(add (add $a $a) $a)\n(add $a $a)\n";
        assert_eq!(
            shown(ADDITION, cheaper).unwrap(),
            "Pattern: 2 cycles and 8 bytes, replacement: 1 cycles and 4 bytes"
        );
        // An accepted rule can get dearer than what it replaces.
        let small = "select small\n(mul $a #c)\nif c >= 0 && c < 4\n\
                     XOR rd=$t ra=$a rb=$a\nXOR rd=$dst ra=$t rb=$a\n\n";
        let rules = [ADDITION, small].concat();
        let costs = shown(&rules, "combine one\n(mul $a #c)\n(add $a $a)\n").unwrap();
        let (unknown, cheaper) = costs.split_once("; ").unwrap();
        assert!(unknown.contains("Pattern: no way to write it"), "{costs}");
        assert!(cheaper.contains("Pattern: 2 cycles and 8 bytes"), "{costs}");
        let far = "combine far\n(mul $a 0x40000000)\n(add $a $a)\n";
        assert_eq!(shown(&[ADDITION, QUARTER].concat(), far), None);
    }

    /// Two rules of the same change.
    fn two_rules() -> BTreeMap<(u64, String), &'static str> {
        ["a", "b"].map(|name| ((1, name.into()), name)).into()
    }

    fn names(known: &Known, version: u64) -> Vec<&'static str> {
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
            let answer = compared(&[ADDITION, QUARTER].concat(), &combine);
            assert!(
                matches!(answer.costs, Costs::Undecided { .. }),
                "{answer:?}"
            );
            let why = answer.why_it_waits().unwrap();
            assert!(why.starts_with("`far` waits without a proof"), "{why}");
            assert!(why.contains(side), "{why}");
        }
    }

    /// The rules can write only one side.
    #[test]
    fn a_side_without_a_way_is_not_compared() {
        let known = "2 cycles and 8 bytes";
        let none = "no way to write it";
        let (sum, other) = ("(add (add $a $a) $a)", "(sub $a $a)");
        for (pattern, replacement, before, after) in
            [(sum, other, known, none), (other, sum, none, known)]
        {
            let combine = format!("combine one\n{pattern}\n{replacement}\n");
            let answer = compared(ADDITION, &combine);
            assert!(matches!(answer.costs, Costs::NoCost { .. }), "{answer:?}");
            let why = answer.why_it_waits().unwrap();
            let costs = format!("Pattern: {before}, replacement: {after}");
            assert!(why.ends_with(&costs), "{why}");
        }
    }
}
