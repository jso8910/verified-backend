//! Which rule applies, and what no rule covers.
use isa_spec::syntax::ResolvedOperand;
use model::TargetModel;

use crate::{
    Action, Node, Operand, Rule, RuleSet,
    number::{Constants, Number},
    operation::{Binary, Comparison, OPERATIONS, Operation},
};

/// The operand value that stands for `number`, whose upper bits do not matter
/// because registers have 32 bits. `None` if the operand has no such value.
pub fn encodable(
    operand: &ResolvedOperand,
    number: &Number,
    constants: &Constants,
) -> Result<Option<i64>, String> {
    let number = number.evaluate(constants)?;
    let same = [number, i64::from(number as u32), i64::from(number as i32)];
    Ok(same
        .into_iter()
        .find(|value| operand.encode(*value).is_ok()))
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
            let operands = &model.syntax.forms[step.form].operands;
            for (operand, value) in operands.iter().zip(&step.operands) {
                if let Operand::Number(number) = value
                    && encodable(operand, number, constants)?.is_none()
                {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }

    /// Whether it applies to its operation with any operands in registers.
    fn is_general(&self) -> bool {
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
            .filter_map(|(_, operation)| match operation {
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

    /// What LLVM's code or a fixed template can do without a rule.
    fn has_fallback(self) -> bool {
        match self {
            // Library functions.
            Self::Operation(Operation::Binary(binary)) => matches!(
                binary,
                Binary::Mul
                    | Binary::MulHighUnsigned
                    | Binary::MulHighSigned
                    | Binary::DivUnsigned
                    | Binary::DivSigned
                    | Binary::RemUnsigned
                    | Binary::RemSigned
            ),
            // A branch around a copy.
            Self::Operation(Operation::Select | Operation::Compare(_)) => true,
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
            if need.has_fallback() || self.covers(model, need, &mut vec![])? {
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
                    Action::Rewrite(node) => {
                        let mut all = true;
                        for need in needs_of(node) {
                            all &= need.has_fallback() || self.covers(model, need, open)?;
                        }
                        all
                    }
                };
        }
        if need == Need::Constant {
            covered = self.constant_missing(model)?.is_none();
        }
        open.pop();
        Ok(covered)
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

/// What the operations of a replacement need.
fn needs_of(node: &Node) -> Vec<Need> {
    let mut needs = vec![];
    node.visit(&mut |node| match node {
        Node::Operation(Operation::Branch, operands) => {
            if let Node::Operation(Operation::Compare(comparison), _) = operands[0] {
                needs.push(Need::Branch(comparison));
            }
        }
        Node::Operation(Operation::Value, _) => {}
        Node::Operation(operation, _) => needs.push(Need::Operation(*operation)),
        Node::Constant(_) | Node::Number(_) => needs.push(Need::Constant),
        Node::Symbol(_) => needs.push(Need::Symbol),
        Node::Register(_) | Node::Fixed(_) | Node::Label(_) => {}
    });
    needs
}
