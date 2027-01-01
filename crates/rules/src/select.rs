//! Which rule applies.
use std::{cmp::Reverse, collections::HashSet};

use isa_spec::{
    bit::{Bit, BitPattern},
    isa_specification::DecodeIndex,
    syntax::OperandKind,
};
use model::TargetModel;

use crate::{
    Node, Operand, Rule, RuleSet, Step,
    cost::{Cost, RuleCost},
    number::Constants,
    operation::Operation,
    refuse_combines,
    registers::Registers,
};

/// The value of an operand that is a number, or `None` if it does not fit or if a
/// shift goes too far, as in `Rules.cpp`. The number's upper bits do not matter,
/// because registers have 32 bits.
pub fn operand_value(
    model: &TargetModel,
    form: usize,
    operand: usize,
    value: &Operand,
    constants: &Constants,
) -> Result<Option<i64>, String> {
    let resolved = &model.syntax.forms[form].operands[operand];
    let number = match value {
        Operand::Number(number) | Operand::Named(number) => number.evaluate(constants),
        _ => return Ok(None),
    };
    let Ok(number) = number else {
        return Ok(None);
    };
    if let (Operand::Named(_), OperandKind::Names(names)) = (value, &resolved.operand.kind) {
        let text = format!("{}{number}", model.syntax.syntax.immediate_prefix);
        let named = names.iter().find(|(_, name)| *name == text);
        return Ok(named.map(|(value, _)| (*value).into()));
    }
    let same = [number, i64::from(number as u32), i64::from(number as i32)];
    let mut same = same.into_iter();
    Ok(same.find(|value| resolved.encode(*value).is_ok()))
}

/// Whether the ISA allows a form with these values for some choice of the other
/// operands. It can refuse a number that an operand has bits for: Lanai's load
/// with an offset of 0 is another form. Registers that must differ count only if
/// both are known.
pub fn allows(model: &TargetModel, form: usize, known: &[(usize, i64)]) -> Result<bool, String> {
    let form = &model.syntax.forms[form];
    let mut mask = 0;
    let mut bits = 0;
    for &(operand, value) in known {
        let operand = &form.operands[operand];
        mask |= operand.insert(u64::MAX);
        bits |= operand.insert(operand.encode(value)?);
    }
    let agrees = |encoding: &BitPattern| {
        let encoding = encoding.bits.iter().rev().enumerate();
        encoding.into_iter().all(|(index, bit)| match bit {
            _ if mask >> index & 1 == 0 => true,
            Bit::High => bits >> index & 1 == 1,
            Bit::Low => bits >> index & 1 == 0,
            _ => true,
        })
    };
    let value = |operand: usize| known.iter().find(|(other, _)| *other == operand);
    let are_equal = |[a, b]: &[usize; 2]| match (value(*a), value(*b)) {
        (Some((_, a)), Some((_, b))) => a == b,
        _ => false,
    };
    Ok(!form.distinct.iter().any(are_equal) && form.incomplete_patterns().iter().any(agrees))
}

/// Some value for an operand whose own one is not known, such as a symbol before
/// its relocation. Some forms do not allow 0, and some allow neither 0 nor all ones,
/// so the form's own encodings come last.
pub(crate) fn placeholder(model: &TargetModel, step: &Step, operand: usize) -> Result<i64, String> {
    let form = &model.syntax.forms[step.form];
    let resolved = &form.operands[operand];
    let ones = (1 << resolved.bits.len()) - 1;
    let encodings = form.incomplete_patterns().iter().map(|encoding| {
        let bits = encoding.bits.iter().rev().enumerate();
        let high = bits.filter(|(_, bit)| **bit == Bit::High);
        resolved.extract(high.map(|(index, _)| 1 << index).sum())
    });
    let mut values = [0, ones]
        .into_iter()
        .chain(encodings)
        .filter_map(|raw| resolved.decode(raw).ok());
    let allowed = |value: &i64| allows(model, step.form, &[(operand, *value)]) == Ok(true);
    values
        .find(allowed)
        .ok_or_else(|| "no placeholder for an operand".into())
}

/// Whether the instruction can hold its numbers. Without `constants`, only the
/// numbers count that do not depend on them. Then it is an error if one of these
/// has no value, because it never gets one.
pub fn holds_numbers(
    model: &TargetModel,
    step: &Step,
    constants: Option<&Constants>,
) -> Result<bool, String> {
    let mut known = vec![];
    for (index, operand) in step.operands.iter().enumerate() {
        if let Operand::Number(number) | Operand::Named(number) = operand
            && (constants.is_some() || !number.has_constants())
        {
            if constants.is_none() {
                number.evaluate(&Constants::new())?;
            }
            let constants = constants.unwrap_or(const { &Constants::new() });
            match operand_value(model, step.form, index, operand, constants)? {
                Some(value) => known.push((index, value)),
                None => return Ok(false),
            }
        }
    }
    allows(model, step.form, &known)
}

/// One of the numbers in a [`Cost`].
fn number(count: usize) -> Result<u32, String> {
    u32::try_from(count).map_err(|_| "it costs too much".to_string())
}

impl Rule {
    /// The compiler tries the rule with the least value first, and of equal ones the first
    /// in the file. If the values that a rule needs are in registers, that one is the best.
    /// Many rules share the `decoder`, because making it takes long.
    pub fn priority(&self, model: &TargetModel, decoder: &DecodeIndex) -> Result<RuleCost, String> {
        let least = self.least_priority(model)?;
        Ok(RuleCost {
            cost: Cost {
                cycles: self.cost_with(model, decoder)?,
                registers: number(Registers::new(model, self)?.additional(model, self)?)?,
                ..least.cost
            },
            ..least
        })
    }

    /// Never behind [`Self::priority`], and calculated in much less time. Only the numbers
    /// of cycles and registers can be too small.
    pub fn least_priority(&self, model: &TargetModel) -> Result<RuleCost, String> {
        let mut covered = self.pattern.size();
        let mut fixed = usize::from(self.into.is_some());
        let mut registers = HashSet::new();
        // The only operand of `value` is what the operation is about.
        if let Node::Operation(Operation::Value, _) = self.pattern {
            covered -= 1;
        }
        self.pattern.visit(&mut |node| match node {
            Node::Number(_) => {
                covered += 1;
                fixed += 1;
            }
            Node::Constant(_) | Node::Symbol(_) => covered += 1,
            Node::Fixed(_) => fixed += 1,
            // The same register again.
            Node::Register(name) => fixed += usize::from(!registers.insert(name.clone())),
            Node::Operation(..) | Node::Label(_) => {}
        });
        let flags = self.changes(model).into_iter().filter(|r| r.width == 1);
        Ok(RuleCost {
            covered: Reverse(covered),
            fixed: Reverse(fixed),
            cost: Cost {
                cycles: self.least_cycles(model),
                overwritten: number(self.overwritten(model))?,
                registers: 0,
                bytes: number(self.bytes_with_words(model))?,
                flags: number(flags.count())?,
            },
        })
    }

    /// Whether the condition holds and the instructions can hold the numbers.
    pub fn applies(&self, model: &TargetModel, constants: &Constants) -> Result<bool, String> {
        if let Some(condition) = &self.condition
            && condition.evaluate(constants).unwrap_or(0) == 0
        {
            return Ok(false);
        }
        for step in self.steps() {
            if !holds_numbers(model, step, Some(constants))? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Whether it applies to its operation with any operands in registers. Such a
    /// rule makes an operation legal, as `RuleSelector::covers` in `Rules.cpp`.
    pub fn is_general(&self) -> bool {
        let Node::Operation(operation, operands) = &self.pattern else {
            return false;
        };
        let operands = match (operation, &operands[..]) {
            (Operation::Branch, [Node::Operation(_, compared), _]) => &compared[..],
            (_, operands) => operands,
        };
        let mut names = vec![];
        self.condition.is_none()
            && self.into.is_none()
            && operands.iter().all(|operand| match operand {
                Node::Register(name) if !names.contains(&name) => {
                    names.push(name);
                    true
                }
                _ => false,
            })
    }
}

impl RuleSet {
    /// The rules in the order in which the compiler tries them. An error for `combine`
    /// rules, which it cannot apply yet. So every analysis of the compiler refuses them.
    pub fn by_priority(&self, model: &TargetModel) -> Result<Vec<&Rule>, String> {
        let rules = self.with_costs(model)?.into_iter();
        Ok(rules.map(|(_, rule)| rule).collect())
    }

    /// The place of one of the rules in the file.
    pub fn position(&self, rule: &Rule) -> usize {
        let mut rules = self.rules.iter();
        let place = rules.position(|other| std::ptr::eq(other, rule));
        place.expect("it is one of them")
    }

    /// The same, with the numbers of each rule.
    pub fn with_costs(&self, model: &TargetModel) -> Result<Vec<(RuleCost, &Rule)>, String> {
        refuse_combines(&self.rules)?;
        let decoder = model.machine.isa.decode_index();
        let rules = self.rules.iter().map(|rule| {
            let cost = rule.priority(model, &decoder);
            let cost = cost.map_err(|error| format!("rule `{}`: {error}", rule.name))?;
            Ok((cost, rule))
        });
        let mut rules = rules.collect::<Result<Vec<_>, String>>()?;
        rules.sort_by_key(|(cost, _)| *cost);
        Ok(rules)
    }
}
