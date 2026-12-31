//! What a `combine` rule saves. It only says what both sides cost. Who asks decides what to
//! do with a rule that saves nothing.
use std::rc::Rc;

use super::{
    Compiler, Match, NoCosts, Path, Register, Tree, everything, extract, own_constants,
    replacement_of, unknowns,
};
use crate::{Action, Node, Rule, cost::Cost};

/// Constants for which each side of a `combine` rule costs the same.
#[derive(Clone, Debug)]
pub struct Sides {
    pub path: Path,
    /// None if the rules cannot write what the rule replaces.
    pub before: Option<Cost>,
    /// None if they cannot write what it puts there.
    pub after: Option<Cost>,
}

impl Sides {
    /// None if one of the sides has no cost, so there is nothing to compare.
    pub fn is_cheaper(&self) -> Option<bool> {
        Some(self.after?.is_cheaper_step(self.before?))
    }
}

impl Compiler<'_> {
    /// What the cheapest instructions for both sides of a `combine` rule cost, by cases of
    /// its constants. Together, the cases have exactly the constants for which it applies,
    /// each one once. There is none if it never applies.
    ///
    /// The rule must have passed [`Rule::check`]. All rules of this compiler count. No other
    /// `combine` rule does, because a compiler has none.
    pub fn compare_sides(&self, combine: &Rule) -> Result<Vec<Sides>, NoCosts> {
        let Action::Combine(replacement) = &combine.action else {
            let error = format!("`{}` is not a `combine` rule", combine.name);
            return Err(NoCosts::Failed(error));
        };
        let mut constants = vec![];
        combine.pattern.visit(&mut |node| {
            if let Node::Constant(name) = node {
                constants.push(name.clone());
            }
        });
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
        let side = |node| replacement_of(node, &found).map_err(NoCosts::Failed);
        let (before, after) = (side(&combine.pattern)?, side(replacement)?);

        let applies = self.split_by_combine(combine, &found, constants.len());
        let Some(path) = applies.map_err(NoCosts::Failed)? else {
            return Ok(vec![]);
        };
        let is_used = vec![true; self.rules.len()];
        let mut sides = vec![];
        for old in self.costs(&is_used, &before, &[], None, path)? {
            // Only for the constants of this case, so that both costs belong together.
            for new in self.costs(&is_used, &after, &[], None, old.path)? {
                sides.push(Sides {
                    path: new.path,
                    before: old.cost,
                    after: new.cost,
                });
            }
        }
        Ok(sides)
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
