//! Whether a `combine` rule makes expressions cheaper with a set of selection rules, so that it
//! is worth a proof. **Nothing here says that a rule is right.** The numbers come from
//! `Compiler::compare_sides`, and only `Cost::is_cheaper_step` compares them.
use std::collections::BTreeMap;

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

/// Only [`Costs::Worthwhile`] lets a rule go on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Costs {
    /// A `combine` rule is cheaper for all constants that it allows. A `select` rule does not
    /// cost more for all of them, because the compiler only takes it where it is the best.
    Worthwhile,
    /// A `select` rule costs more than the others for all of its constants.
    Dearer { examples: Vec<Example> },
    /// A `combine` rule is cheaper for none of its constants.
    NotCheaper { examples: Vec<Example> },
    /// Only for some of them.
    PartlyCheaper {
        cheaper: Vec<Example>,
        others: Vec<Example>,
    },
    /// For these constants, the rules cannot write one of the sides, or both. So there is
    /// nothing to compare.
    NoCost { examples: Vec<Example> },
    /// Nobody knows one of the costs. This is neither cheaper nor not cheaper.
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
    pub fn is_worthwhile(&self) -> bool {
        matches!(self.costs, Costs::Worthwhile)
    }

    /// Why the rule waits, for its agent. None if it does not.
    pub fn why_it_waits(&self) -> Option<String> {
        let rule = format!("`{}`", self.rule);
        let fill = |name, values: &[(&str, &dyn std::fmt::Display)]| {
            let rule: (&str, &dyn std::fmt::Display) = ("rule", &rule);
            fill(name, &[&[rule], values].concat())
        };
        Some(match &self.costs {
            Costs::Worthwhile => return None,
            Costs::Dearer { examples } => {
                let costs = shown(examples, ["prices with a select", "price of a select"]);
                fill("dearer select", &[("costs", &costs)])
            }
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
        let costs = match sides {
            Ok(sides) => judge(rule, &sides),
            Err(NotCompared { side, why }) => {
                let side = unknown(side);
                let error = match why {
                    NoCosts::Undecided(why) => {
                        let rule = rule.name.clone();
                        let costs = Costs::Undecided { side, why };
                        return Ok(ComparedSides { rule, costs });
                    }
                    NoCosts::Failed(error) => error,
                };
                let failure = compiler.failure();
                match failure.map_or(NoList::Failed(error), NoList::from) {
                    // The time for a question ran out. Another set of rules can have an answer.
                    late @ NoList::NoAnswer(_) => Costs::Undecided {
                        side,
                        why: no_list(model, late).1,
                    },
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::model;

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
        let model = model("toymin");
        let rules = |text| RuleSet::parse(model, text).unwrap();
        let combine = rules(combine).rules.remove(0);
        let mut compared = compare(model, &rules(selection), &[&combine]).unwrap();
        assert_eq!(compared.len(), 1);
        compared.remove(0)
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
