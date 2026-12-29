//! Which rule applies, and what no rule covers.
use std::{cmp::Reverse, collections::HashSet};

use isa_spec::{
    bit::{Bit, BitPattern},
    syntax::OperandKind,
};
use model::TargetModel;

use crate::{
    Action, Node, Operand, Rule, RuleSet,
    number::{Constants, Number},
    operation::{Binary, Comparison, OPERATIONS, Operation},
};

/// The value of an operand that is a number, or `None` if it does not fit. The
/// number's upper bits do not matter, because registers have 32 bits.
pub fn operand_value(
    model: &TargetModel,
    form: usize,
    operand: usize,
    value: &Operand,
    constants: &Constants,
) -> Result<Option<i64>, String> {
    let resolved = &model.syntax.forms[form].operands[operand];
    let number = match value {
        Operand::Number(number) | Operand::Named(number) => number.evaluate(constants)?,
        _ => return Ok(None),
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

impl Rule {
    /// The compiler tries the rule with the least value first, and of equal ones
    /// the first in the file.
    ///
    /// What counts is how many operations of the program the rule replaces, with
    /// constants and symbols that are operands, then how special its operands
    /// are, then that it is no rewrite, and then its size.
    fn priority(&self, model: &TargetModel) -> impl Ord + use<> {
        let mut replaced = self.pattern.size();
        let mut special = usize::from(self.into.is_some());
        let mut registers = HashSet::new();
        // The only operand of `value` is what the operation is about.
        if let Node::Operation(Operation::Value, _) = self.pattern {
            replaced -= 1;
        }
        self.pattern.visit(&mut |node| match node {
            Node::Number(_) => {
                replaced += 1;
                special += 1;
            }
            Node::Constant(_) | Node::Symbol(_) => replaced += 1,
            Node::Fixed(_) => special += 1,
            // The same register again.
            Node::Register(name) => special += usize::from(!registers.insert(name.clone())),
            Node::Operation(..) | Node::Label(_) => {}
        });
        (
            Reverse(replaced),
            Reverse(special),
            matches!(self.action, Action::Rewrite(_)),
            self.bytes(model),
        )
    }

    /// Whether the condition holds and the instructions can hold the numbers.
    pub fn applies(&self, model: &TargetModel, constants: &Constants) -> Result<bool, String> {
        if let Some(condition) = &self.condition
            && condition.evaluate(constants)? == 0
        {
            return Ok(false);
        }
        for step in self.steps() {
            let mut known = vec![];
            for (index, operand) in step.operands.iter().enumerate() {
                if let Operand::Number(_) | Operand::Named(_) = operand {
                    match operand_value(model, step.form, index, operand, constants)? {
                        Some(value) => known.push((index, value)),
                        None => return Ok(false),
                    }
                }
            }
            if !allows(model, step.form, &known)? {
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

/// Something that every C program can need.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Need {
    Constant,
    Symbol,
    Operation(Operation),
    Branch(Comparison),
}

impl Need {
    fn all() -> Vec<Self> {
        let operations = OPERATIONS
            .iter()
            .filter_map(|(_, operation, _)| match operation {
                Operation::Value | Operation::Branch => None,
                _ => Some(Self::Operation(*operation)),
            });
        let branches = [
            Comparison::Eq,
            Comparison::LessUnsigned,
            Comparison::LessSigned,
        ];
        [Self::Constant, Self::Symbol]
            .into_iter()
            .chain(operations)
            .chain(branches.map(Self::Branch))
            .collect()
    }

    /// Whether the compiler can do without a rule while it selects instructions,
    /// also for a part of a replacement: with a branch around a copy.
    fn has_branch(self) -> bool {
        matches!(
            self,
            Self::Operation(Operation::Select | Operation::Compare(_))
        )
    }

    /// Whether the legalizer replaces this operation if there is no rule for it:
    /// by a library function, or by other operations. It cannot replace a few,
    /// such as averages, but LLVM never makes these without a rule.
    fn is_replaced(self) -> bool {
        match self {
            Self::Operation(Operation::Binary(binary)) => !matches!(
                binary,
                Binary::Add
                    | Binary::Sub
                    | Binary::And
                    | Binary::Or
                    | Binary::Xor
                    | Binary::ShiftLeft
                    | Binary::ShiftRightLogical
                    | Binary::ShiftRightArithmetic
            ),
            Self::Operation(Operation::Unary(_) | Operation::Ternary(_)) => true,
            _ => false,
        }
    }

    fn name(self) -> String {
        match self {
            Self::Constant => "a constant".into(),
            Self::Symbol => "the address of a symbol".into(),
            Self::Operation(operation) => format!("`{}`", operation.name()),
            Self::Branch(comparison) => {
                format!("a branch on `{}`", Operation::Compare(comparison).name())
            }
        }
    }
}

impl RuleSet {
    /// The rules in the order in which the compiler tries them.
    pub fn by_priority(&self, model: &TargetModel) -> Vec<&Rule> {
        let mut rules: Vec<_> = self.rules.iter().collect();
        rules.sort_by_cached_key(|rule| rule.priority(model));
        rules
    }

    /// What the rules must cover and do not, in words.
    ///
    /// Constants are covered if some rule applies to each of many numbers, so
    /// this can miss one.
    pub fn missing(&self, model: &TargetModel) -> Result<Vec<String>, String> {
        let coverage = Coverage {
            rules: &self.rules,
            model,
            missing_constant: self.missing_constant(model)?,
        };
        let mut missing = vec![];
        for need in Need::all() {
            // The legalizer keeps an operation that a rule answers, also if that is
            // a rewrite into operations without rules.
            let has_rule = self.rules.iter().any(|rule| rule.answers(need));
            let is_covered = if need.has_branch() {
                coverage.rewrites_work(need, &mut vec![])?
            } else {
                (need.is_replaced() && !has_rule) || coverage.covers(need, &mut vec![])?
            };
            if is_covered {
                continue;
            }
            missing.push(match (need, coverage.missing_constant) {
                (Need::Constant, Some(word)) => format!("the constant {word:#x}"),
                _ => need.name(),
            });
        }
        Ok(missing)
    }

    /// A constant that no rule can make, if one is found.
    fn missing_constant(&self, model: &TargetModel) -> Result<Option<u32>, String> {
        let edges = (0..32).flat_map(|bit| {
            let power = 1u32 << bit;
            [power, power - 1, power.wrapping_neg(), !power, power | 1]
        });
        let mut rng = rand::SeedableRng::seed_from_u64(1);
        let random = (0..20_000).map(|_| crate::test::random_word(&mut rng));
        for word in edges.chain(random) {
            if !self.makes(model, word, &mut vec![])? {
                return Ok(Some(word));
            }
        }
        Ok(None)
    }

    /// Whether some rule makes this constant, and every rewrite of it leads to
    /// constants that rules make. `open` has those that led here.
    fn makes(&self, model: &TargetModel, word: u32, open: &mut Vec<u32>) -> Result<bool, String> {
        // More steps than this are no sensible way to make a constant.
        if open.contains(&word) || open.len() > 8 {
            return Ok(false);
        }
        open.push(word);
        let operands = [Node::Number(Number::Literal((word as i32).into()))];
        let mut is_made = false;
        let mut all_work = true;
        for rule in &self.rules {
            if !rule.is_for(Need::Constant) {
                continue;
            }
            let Some(constants) = rule.matches(model, &operands)? else {
                continue;
            };
            is_made = true;
            if let Action::Rewrite(node) = &rule.action {
                let mut numbers = vec![];
                node.visit(&mut |node| match node {
                    Node::Number(number) => numbers.push(number.clone()),
                    Node::Constant(name) => numbers.push(Number::Constant(name.clone())),
                    _ => {}
                });
                for number in numbers {
                    all_work &= self.makes(model, number.evaluate(&constants)? as u32, open)?;
                }
            }
        }
        open.pop();
        Ok(is_made && all_work)
    }
}

/// Finds out what rules cover. `open` has the needs whose rewrites led to a
/// question, because a rewrite into itself never ends.
struct Coverage<'a> {
    rules: &'a [Rule],
    model: &'a TargetModel<'a>,
    missing_constant: Option<u32>,
}

impl Coverage<'_> {
    fn covers(&self, need: Need, open: &mut Vec<Need>) -> Result<bool, String> {
        let has_rule = match need {
            Need::Constant => self.missing_constant.is_none(),
            _ => self.rules.iter().any(|rule| rule.answers(need)),
        };
        Ok(has_rule && self.rewrites_work(need, open)?)
    }

    /// Whether rules cover the replacement of every rewrite that can answer this
    /// need, also of those only for some operands. The compiler does not try
    /// another rule after a rewrite, and this does not work out which one it
    /// tries first. It also refuses a rewrite that leads back to its own
    /// operation, even if its condition makes that end.
    fn rewrites_work(&self, need: Need, open: &mut Vec<Need>) -> Result<bool, String> {
        if open.contains(&need) {
            return Ok(false);
        }
        open.push(need);
        let mut all_work = true;
        for rule in self.rules.iter().filter(|rule| rule.is_for(need)) {
            if let Action::Rewrite(node) = &rule.action {
                all_work &= match need {
                    // `RuleSet::makes` follows the numbers.
                    Need::Constant => self.covers_operations(node, open)?,
                    _ => self.covers_node(node, open)?,
                };
            }
        }
        open.pop();
        Ok(all_work)
    }

    /// Whether rules cover the operations in a replacement, for any operands.
    fn covers_operations(&self, node: &Node, open: &mut Vec<Need>) -> Result<bool, String> {
        let Node::Operation(operation, operands) = node else {
            return Ok(true);
        };
        for operand in operands {
            if !self.covers_operations(operand, open)? {
                return Ok(false);
            }
        }
        let need = Need::Operation(*operation);
        Ok(*operation == Operation::Value || need.has_branch() || self.covers(need, open)?)
    }

    /// Whether rules cover everything in a replacement.
    fn covers_node(&self, node: &Node, open: &mut Vec<Need>) -> Result<bool, String> {
        let (need, operands) = match node {
            Node::Operation(operation, operands) => {
                for operand in operands {
                    if !self.covers_node(operand, open)? {
                        return Ok(false);
                    }
                }
                let need = match (operation, &operands[..]) {
                    (Operation::Value, _) => return Ok(true),
                    (Operation::Branch, [Node::Operation(Operation::Compare(c), _), ..]) => {
                        Need::Branch(*c)
                    }
                    _ => Need::Operation(*operation),
                };
                (need, &operands[..])
            }
            Node::Constant(_) | Node::Number(_) => (Need::Constant, &[][..]),
            Node::Symbol(_) => (Need::Symbol, &[][..]),
            Node::Register(_) | Node::Fixed(_) | Node::Label(_) => return Ok(true),
        };
        if need.has_branch() || self.covers(need, open)? {
            return Ok(true);
        }
        // Perhaps a rule applies to exactly these numbers, such as a rotation by 8.
        for rule in self.rules.iter().filter(|rule| rule.is_for(need)) {
            if matches!(need, Need::Operation(_)) && rule.matches(self.model, operands)?.is_some() {
                return self.rewrites_work(need, open);
            }
        }
        Ok(false)
    }
}

impl Rule {
    /// The constants if it applies to its operation with these operands, for any
    /// values of those that are not numbers. It can miss a case, such as a number
    /// that a replacement calculates.
    fn matches(&self, model: &TargetModel, operands: &[Node]) -> Result<Option<Constants>, String> {
        let Node::Operation(_, patterns) = &self.pattern else {
            return Ok(None);
        };
        let mut constants = Constants::new();
        let mut names = vec![];
        for (pattern, operand) in patterns.iter().zip(operands) {
            let fits = match (pattern, operand) {
                (Node::Register(name), _) if !names.contains(&name) => {
                    names.push(name);
                    true
                }
                (Node::Constant(name), Node::Number(Number::Literal(number))) => {
                    // The compiler calculates with signed constants.
                    let number = i64::from(*number as i32);
                    constants.insert(name.clone(), number).is_none()
                }
                (Node::Number(wanted), Node::Number(Number::Literal(number))) => {
                    wanted.evaluate(&Constants::new())? as u32 == *number as u32
                }
                _ => false,
            };
            if !fits {
                return Ok(None);
            }
        }
        let applies = self.into.is_none() && self.applies(model, &constants)?;
        Ok(applies.then_some(constants))
    }

    /// Whether it is about what a need asks for, perhaps only for some operands.
    fn is_for(&self, need: Need) -> bool {
        let Node::Operation(operation, operands) = &self.pattern else {
            return false;
        };
        match (need, operation, &operands[..]) {
            (Need::Symbol, Operation::Value, [Node::Symbol(_)]) => true,
            (Need::Constant, Operation::Value, [Node::Constant(_) | Node::Number(_)]) => true,
            (Need::Operation(wanted), found, _) => wanted == *found,
            // The operands can change places, and so can the two targets.
            (
                Need::Branch(wanted),
                Operation::Branch,
                [Node::Operation(Operation::Compare(found), _), _],
            ) => {
                let opposite = found.opposite();
                let same = [*found, found.swapped(), opposite, opposite.swapped()];
                same.contains(&wanted)
            }
            _ => false,
        }
    }

    /// Whether it answers a need for any operands. For constants,
    /// `RuleSet::missing_constant` finds this out.
    fn answers(&self, need: Need) -> bool {
        let is_enough = match need {
            Need::Constant => false,
            Need::Symbol => self.condition.is_none() && self.into.is_none(),
            Need::Operation(_) | Need::Branch(_) => self.is_general(),
        };
        is_enough && self.is_for(need)
    }
}
