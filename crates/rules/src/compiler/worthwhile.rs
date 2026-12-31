//! What a rule saves. It only says what the instructions cost with it and without it. Who asks
//! decides what to do with a rule that saves nothing.
use std::{collections::HashSet, rc::Rc};

use super::{
    Compiler, Match, NoCosts, Path, Prepared, Register, Tree, everything, extract, name,
    own_constants, replacement_of, unknowns,
};
use crate::{Action, Node, Rule, cost::Cost, number::Constants, registers::Registers};

/// Constants for which the costs without a rule and with it are always the same two.
#[derive(Clone, Debug)]
pub struct Sides {
    pub path: Path,
    /// What the other rules need for the pattern. None if they cannot write it.
    pub before: Option<Cost>,
    /// What the selection rule needs, or the other rules for what a `combine` rule puts there.
    /// None if they cannot write that.
    pub after: Option<Cost>,
    /// One of the costs is only an estimate, so there can be a cheaper way.
    pub is_estimate: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Before,
    After,
}

/// Why the two sides of a rule cannot be compared.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotCompared {
    /// The side whose cost has no answer. None if the rule itself is the problem.
    pub side: Option<Side>,
    pub why: NoCosts,
}

impl NotCompared {
    fn failed(error: String) -> Self {
        Self {
            side: None,
            why: NoCosts::Failed(error),
        }
    }

    fn at(side: Side) -> impl Fn(NoCosts) -> Self {
        move |why| Self {
            side: Some(side),
            why,
        }
    }
}

impl Sides {
    /// Whether the step of a `combine` rule is worthwhile. None if one of the sides has no
    /// cost, so there is nothing to compare.
    pub fn is_cheaper(&self) -> Option<bool> {
        Some(self.after?.is_cheaper_step(self.before?))
    }

    /// Whether a selection rule costs more than the others, in the order in which the compiler
    /// chooses. It does not if they cannot write its pattern.
    pub fn is_dearer(&self) -> bool {
        self.before.is_some_and(|before| self.after > Some(before))
    }

    /// Some of these constants, by their names in this rule.
    pub fn constants(&self, rule: &Rule) -> Constants {
        let names = constants_of(rule).into_iter().enumerate();
        let example = self.path.example();
        names
            .map(|(index, own)| (own, example[&name(index)]))
            .collect()
    }
}

/// In the order in which the program of the rule numbers them.
fn constants_of(rule: &Rule) -> Vec<String> {
    let mut constants = vec![];
    rule.pattern.visit(&mut |node| {
        if let Node::Constant(name) = node {
            constants.push(name.clone());
        }
    });
    constants
}

impl Compiler<'_> {
    /// What the cheapest instructions for both sides of a `combine` rule cost, by cases of
    /// its constants. Together, the cases have exactly the constants for which it applies,
    /// each one once. There is none if it never applies.
    ///
    /// The rule must have passed [`Rule::check`]. All rules of this compiler count. No other
    /// `combine` rule does, because a compiler has none.
    pub fn compare_sides(&self, combine: &Rule) -> Result<Vec<Sides>, NotCompared> {
        let Action::Combine(replacement) = &combine.action else {
            let error = format!("`{}` is not a `combine` rule", combine.name);
            return Err(NotCompared::failed(error));
        };
        let constants = constants_of(combine);
        let slots = combine.slots().names.into_iter().enumerate();
        let values = slots.map(|(slot, name)| {
            let register = Register::Virtual(slot as u32);
            (name, Rc::new(Tree::Value(register)))
        });
        let found = Match {
            values: values.collect(),
            constants: own_constants(&constants),
            conditions: vec![],
        };
        let side = |node| replacement_of(node, &found).map_err(NotCompared::failed);
        let (before, after) = (side(&combine.pattern)?, side(replacement)?);

        let applies = self.split_by_combine(combine, &found, constants.len());
        let Some(path) = applies.map_err(NotCompared::failed)? else {
            return Ok(vec![]);
        };
        let is_used = vec![true; self.rules.len()];
        let mut sides = vec![];
        let old = self.costs(&is_used, &before, &[], None, path);
        for old in old.map_err(NotCompared::at(Side::Before))? {
            // Only for the constants of this case, so that both costs belong together.
            let new = self.costs(&is_used, &after, &[], None, old.path);
            for new in new.map_err(NotCompared::at(Side::After))? {
                sides.push(Sides {
                    path: new.path,
                    before: old.cost,
                    after: new.cost,
                    is_estimate: old.is_estimate || new.is_estimate,
                });
            }
        }
        Ok(sides)
    }

    /// The rules that can be used wherever this one can: with all registers that it takes, and
    /// at least as late, because some rules are not possible any more while flags are in use or
    /// after registers are chosen. It is one of them.
    pub(super) fn usable_instead(&self, index: usize) -> Result<Vec<bool>, String> {
        let own = &self.rules[index];
        let classes = |rule| -> Result<Vec<_>, String> {
            let registers = Registers::new(self.model, rule)?;
            Ok(registers
                .classes()
                .map(|(_, class)| class.to_vec())
                .collect())
        };
        // The registers that at least one of its values can be in.
        let taken: HashSet<_> = classes(own.rule)?.into_iter().flatten().collect();
        let is_wide = |other| {
            classes(other).is_ok_and(|classes| {
                let is_in_all = |register| classes.iter().all(|class| class.contains(register));
                taken.iter().all(is_in_all)
            })
        };
        let others = self.rules.iter().enumerate();
        let is_usable = others.map(|(number, other)| {
            number == index || other.latest >= own.latest && is_wide(other.rule)
        });
        Ok(is_usable.collect())
    }

    /// What a selection rule of this compiler costs, and what the cheapest instructions for
    /// its pattern cost without it, by cases like [`Self::compare_sides`]. Only the rules that
    /// can be used wherever it can count (Q527).
    pub fn compare_selection(&self, name: &str) -> Result<Vec<Sides>, NotCompared> {
        let mut rules = self.rules.iter();
        let own = rules.position(|own| own.rule.name == name && !own.rule.steps().is_empty());
        let Some(index) = own else {
            let error = format!("no `select` rule has the name `{name}`");
            return Err(NotCompared::failed(error));
        };
        let (tree, path) = self.own_program(index).map_err(NotCompared::failed)?;
        let Some(path) = path else {
            return Ok(vec![]);
        };
        let mut is_used = self.usable_instead(index).map_err(NotCompared::failed)?;
        is_used[index] = false;
        let Prepared { rule, cost, .. } = &self.rules[index];
        let old = self.costs(&is_used, &Rc::new(tree), &[], rule.into, path);
        let old = old.map_err(NotCompared::at(Side::Before))?;
        let sides = old.into_iter().map(|old| Sides {
            path: old.path,
            before: old.cost,
            after: Some(cost.cost),
            is_estimate: old.is_estimate,
        });
        Ok(sides.collect())
    }

    /// The constants for which a `combine` rule applies, if there are any.
    fn split_by_combine(
        &self,
        combine: &Rule,
        found: &Match,
        count: usize,
    ) -> Result<Option<Path>, String> {
        // The names in the rule are not those of the unknown constants.
        let holds = |example: &_| {
            let constants = found.constants.iter().map(|(name, number)| {
                let value = number.evaluate(example)?;
                Ok::<_, String>((name.clone(), value))
            });
            let constants = constants.collect::<Result<_, _>>();
            constants.is_ok_and(|known| combine.applies(self.model, &known).unwrap_or(false))
        };
        let unknown = unknowns(count);
        let named = found.constants.iter().map(|(name, number)| {
            let value = number.calculated(&unknown)?.value;
            Ok::<_, String>((name.clone(), extract(value, 31, 0)))
        });
        let applies = combine.applicability(self.model, &named.collect::<Result<_, _>>()?)?;
        let condition = self.solver.condition(applies);
        let question = format!("for which constants the rule `{}` applies", combine.name);
        let [path, _] = self
            .solver
            .split(everything(count), &condition, holds, &question)?;
        Ok(path)
    }
}
