//! Which rule applies, and what no rule covers.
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
/// with an offset of 0 is another form.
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
    Ok(form.encodings.iter().any(agrees))
}

impl Rule {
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
    /// What the rules must cover and do not, in words.
    ///
    /// Constants are covered if some rule applies to each of many numbers, so
    /// this can miss one.
    pub fn missing(&self, model: &TargetModel) -> Result<Vec<String>, String> {
        let mut missing = vec![];
        for need in Need::all() {
            // The legalizer keeps an operation that a rule answers, also if that is
            // a rewrite into operations without rules.
            let has_rule = self.rules.iter().any(|rule| rule.answers(need));
            let is_optional = need.has_branch() || (need.is_replaced() && !has_rule);
            if is_optional || self.covers(model, need, &mut vec![])? {
                continue;
            }
            missing.push(match (need, self.constant_missing(model)?) {
                (Need::Constant, Some(word)) => format!("the constant {word:#x}"),
                _ => need.name(),
            });
        }
        Ok(missing)
    }

    fn covers(
        &self,
        model: &TargetModel,
        need: Need,
        open: &mut Vec<Need>,
    ) -> Result<bool, String> {
        // A rewrite into itself never ends.
        if open.contains(&need) {
            return Ok(false);
        }
        open.push(need);
        let mut covered = false;
        for rule in &self.rules {
            covered |= rule.answers(need)
                && match &rule.action {
                    Action::Select(_) => true,
                    Action::Rewrite(node) => self.covers_node(model, node, open)?,
                };
        }
        if need == Need::Constant {
            covered = self.constant_missing(model)?.is_none();
        }
        open.pop();
        Ok(covered)
    }

    /// Whether rules cover everything in a replacement.
    fn covers_node(
        &self,
        model: &TargetModel,
        node: &Node,
        open: &mut Vec<Need>,
    ) -> Result<bool, String> {
        let need = match node {
            Node::Operation(operation, operands) => {
                for operand in operands {
                    if !self.covers_node(model, operand, open)? {
                        return Ok(false);
                    }
                }
                match (operation, &operands[..]) {
                    (Operation::Value, _) => return Ok(true),
                    (Operation::Branch, [Node::Operation(Operation::Compare(c), _), ..]) => {
                        Need::Branch(*c)
                    }
                    _ => Need::Operation(*operation),
                }
            }
            Node::Constant(_) | Node::Number(_) => Need::Constant,
            Node::Symbol(_) => Need::Symbol,
            Node::Register(_) | Node::Fixed(_) | Node::Label(_) => return Ok(true),
        };
        Ok(need.has_branch()
            || self.covers(model, need, open)?
            || self.covers_numbers(model, node, open)?)
    }

    /// Whether a rule applies to an operation with exactly these numbers, such as
    /// a rotation by 8. Its operands must be covered.
    fn covers_numbers(
        &self,
        model: &TargetModel,
        node: &Node,
        open: &mut Vec<Need>,
    ) -> Result<bool, String> {
        let Node::Operation(operation, operands) = node else {
            return Ok(false);
        };
        let need = Need::Operation(*operation);
        if open.contains(&need) {
            return Ok(false);
        }
        open.push(need);
        let mut applies = false;
        let mut all_work = true;
        for rule in &self.rules {
            let Node::Operation(found, _) = &rule.pattern else {
                continue;
            };
            if found != operation {
                continue;
            }
            applies |= rule.applies_to(model, operands)?;
            // The compiler does not try another rule after a rewrite. This does not
            // work out which rule it tries first, so all rewrites must work.
            if let Action::Rewrite(node) = &rule.action {
                all_work &= self.covers_node(model, node, open)?;
            }
        }
        open.pop();
        Ok(applies && all_work)
    }

    /// A constant to which no rule applies, if one is found.
    pub fn constant_missing(&self, model: &TargetModel) -> Result<Option<u32>, String> {
        let edges = (0..32).flat_map(|bit| {
            let power = 1u32 << bit;
            [power, power - 1, power.wrapping_neg(), !power, power | 1]
        });
        let mut rng = rand::SeedableRng::seed_from_u64(1);
        let random = (0..20_000).map(|_| crate::test::random_word(&mut rng));
        for word in edges.chain(random) {
            let mut found = false;
            for rule in &self.rules {
                let Node::Operation(Operation::Value, operands) = &rule.pattern else {
                    continue;
                };
                let constant = i64::from(word as i32);
                found |= match &operands[0] {
                    Node::Constant(name) => {
                        let constants = Constants::from([(name.clone(), constant)]);
                        rule.applies(model, &constants)?
                    }
                    Node::Number(number) => number.evaluate(&Constants::new())? == constant,
                    _ => false,
                };
                if found {
                    break;
                }
            }
            if !found {
                return Ok(Some(word));
            }
        }
        Ok(None)
    }
}

impl Rule {
    /// Whether it applies to its operation with these operands, for any values of
    /// those that are not numbers. It can miss a case, such as a number that the
    /// replacement calculates.
    fn applies_to(&self, model: &TargetModel, operands: &[Node]) -> Result<bool, String> {
        let Node::Operation(_, patterns) = &self.pattern else {
            return Ok(false);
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
                _ => false,
            };
            if !fits {
                return Ok(false);
            }
        }
        Ok(self.into.is_none() && self.applies(model, &constants)?)
    }

    fn answers(&self, need: Need) -> bool {
        let Node::Operation(operation, operands) = &self.pattern else {
            return false;
        };
        match (need, operation, &operands[..]) {
            (Need::Symbol, Operation::Value, [Node::Symbol(_)]) => self.condition.is_none(),
            (Need::Operation(wanted), found, _) => wanted == *found && self.is_general(),
            // The operands can change places, and so can the two targets.
            (
                Need::Branch(wanted),
                Operation::Branch,
                [Node::Operation(Operation::Compare(found), _), _],
            ) => {
                let opposite = found.opposite();
                let same = [*found, found.swapped(), opposite, opposite.swapped()];
                same.contains(&wanted) && self.is_general()
            }
            _ => false,
        }
    }
}
