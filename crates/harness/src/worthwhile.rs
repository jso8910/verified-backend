//! Whether a `combine` rule makes expressions cheaper with a set of selection rules, so that it
//! is worth a proof. **Nothing here says that a rule is right.** The numbers come from
//! `Compiler::compare_sides`, and only `Cost::is_cheaper_step` compares them.
use std::collections::BTreeMap;

use model::TargetModel;
use rules::{
    Action, Rule, RuleSet,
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

/// What both sides of a rule cost, or why nobody knows it.
pub type Known = Result<Vec<Sides>, (Undecided, String)>;

/// Compares each of these rules with these selection rules, which include its own ones. The
/// rules have passed all checks. An error says nothing about them. `rewrite` rules are left out.
pub fn compare(
    model: &TargetModel,
    selection: &RuleSet,
    rules: &[&Rule],
) -> Result<Vec<ComparedSides>, (Reason, String)> {
    let rules: Vec<_> = rules.iter().filter(|rule| !is_rewrite(rule)).collect();
    let rules = rules.iter().map(|rule| (selection, **rule));
    compare_all(model, rules, |rule, known| {
        let costs = without_rule(rule, selection).unwrap_or_else(|| match known {
            Ok(sides) => judge(rule, &sides),
            Err((side, why)) if is_combine(rule) => Costs::Undecided { side, why },
            Err(_) => Costs::Unknown,
        });
        ComparedSides {
            rule: rule.name.clone(),
            is_accepted: false,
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
/// no cost without the submission either: that is not the fault of its agent.
pub fn lost_costs(
    model: &TargetModel,
    [before, after]: [&RuleSet; 2],
    combines: &[&Rule],
) -> Result<Vec<ComparedSides>, (Reason, String)> {
    let is_lost = |compared: &ComparedSides| {
        matches!(
            compared.costs,
            Costs::Undecided { .. } | Costs::NoCost { .. } | Costs::NoRule { .. }
        )
    };
    let now = compare(model, after, combines)?.into_iter().zip(combines);
    let now: Vec<_> = now.filter(|(compared, _)| is_lost(compared)).collect();
    let rules: Vec<_> = now.iter().map(|(_, rule)| **rule).collect();
    let earlier = compare(model, before, &rules)?;
    let lost = now.into_iter().zip(earlier);
    let lost = lost.filter(|(_, earlier)| !is_lost(earlier));
    let accepted = lost.map(|((compared, _), _)| ComparedSides {
        is_accepted: true,
        ..compared
    });
    Ok(accepted.collect())
}

/// The same for rules that each have their own selection rules. `judge` says what the costs of a
/// rule mean. None of them is a `rewrite` rule.
pub fn compare_all<'a, T: Send>(
    model: &TargetModel,
    rules: impl Iterator<Item = (&'a RuleSet, &'a Rule)> + Send,
    judge: impl Fn(&Rule, Known) -> T + Sync,
) -> Result<Vec<T>, (Reason, String)> {
    let compare = |(selection, rule): (&RuleSet, &Rule)| {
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
        let NotCompared { side, why } = match sides {
            Ok(sides) => return Ok(judge(rule, Ok(sides))),
            Err(why) => why,
        };
        let side = unknown(side);
        let error = match why {
            NoCosts::Undecided(why) => return Ok(judge(rule, Err((side, why)))),
            NoCosts::Failed(error) => error,
        };
        let failure = compiler.failure();
        match failure.map_or(NoList::Failed(error), NoList::from) {
            // The time for a question ran out. Another set of rules can have an answer.
            late @ NoList::NoAnswer(_) => Ok(judge(rule, Err((side, no_list(model, late).1)))),
            failed => Err(failed),
        }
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
    use std::time::Duration;

    use rules::work_list::WorkList;

    use super::*;
    use crate::common::{model, model_within};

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
            lost_costs(model, sets, &[&combine.rules[0]]).unwrap()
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
            let lost = lost_costs(model, [&before, &after], &[&combine.rules[0]]).unwrap();
            let why = lost[0].why_it_waits().unwrap();
            assert!(why.contains(&format!("`mul` in its {name}")), "{why}");
        }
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

        let rules = [&dearer, "\n", &new, "\n", ESTIMATED].concat();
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
