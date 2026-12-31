//! Writes rules as text, so that reading it gives the same rule.
use isa_spec::{isa_specification::ArchitecturalRegister, syntax::OperandKind};
use model::TargetModel;

use crate::{
    Action, Node, Operand, Place, PoolValue, Rule, Step,
    number::{Number, PRECEDENCE},
    steps::{self, Case, Fact, Method, Proof, Use},
};

impl Rule {
    /// The rule as in a rule file. The model must be the one that it is for.
    pub fn text(&self, model: &TargetModel) -> String {
        let action = match &self.action {
            Action::Select(steps) => {
                let steps = steps.iter().map(|step| step.text(model));
                steps.collect::<Vec<_>>().join("\n  ")
            }
            Action::Rewrite(node) | Action::Combine(node) => node.text(model),
        };
        let pattern = self.pattern.text(model);
        let into = self.into.map(|r| format!(" -> {}", fixed(model, r)));
        let condition = self.condition.as_ref();
        let condition = condition.map(|number| format!("  if {}\n", number.text()));
        format!(
            "{} {}\n  {pattern}{}\n{}  {action}\n",
            self.action.kind(),
            self.name,
            into.unwrap_or_default(),
            condition.unwrap_or_default(),
        )
    }
}

impl Node {
    pub fn text(&self, model: &TargetModel) -> String {
        match self {
            Self::Operation(operation, operands) => {
                let operands = operands.iter().map(|operand| operand.text(model));
                let operands: Vec<_> = operands.collect();
                format!("({} {})", operation.name(), operands.join(" "))
            }
            Self::Register(name) => format!("${name}"),
            Self::Fixed(register) => fixed(model, *register),
            Self::Constant(name) => format!("#{name}"),
            Self::Number(Number::Literal(number)) => number.to_string(),
            Self::Number(number) => format!("#({})", number.text()),
            Self::Symbol(name) | Self::Label(name) => format!("@{name}"),
        }
    }
}

impl Step {
    /// The instruction, as a line of a rule.
    pub fn text(&self, model: &TargetModel) -> String {
        let form = &model.syntax.forms[self.form];
        let operands = form.operands.iter().zip(&self.operands);
        let operands = operands.map(|(known, operand)| {
            let value = match (&known.operand.kind, operand) {
                (OperandKind::Names(names), Operand::Number(Number::Literal(value))) => {
                    let mut names = names.iter();
                    let name = names.find(|(known, _)| i64::from(*known) == *value);
                    name.map(|(_, name)| format!("\"{name}\""))
                }
                _ => None,
            };
            let value = value.unwrap_or_else(|| operand.text(model));
            format!(" {}={value}", known.operand.name)
        });
        format!("{}{}", form.form.name, operands.collect::<String>())
    }
}

/// This names every field, so that a new one cannot be left out of the text.
impl Proof {
    /// A `proof RULE` block, always in the same notation.
    pub fn text(&self, model: &TargetModel) -> String {
        let Self {
            rule,
            facts,
            steps,
            cases,
        } = self;
        let mut lines = vec![format!("proof {rule}")];
        for fact in facts {
            fact.write(model, &mut lines);
        }
        steps
            .iter()
            .for_each(|step| step.write(model, "  ", &mut lines));
        for Case { condition, steps } in cases {
            let condition = condition.as_ref();
            let condition = condition.map_or_else(|| "else".into(), |node| node.text(model));
            lines.push(format!("  case {condition}"));
            steps
                .iter()
                .for_each(|step| step.write(model, "    ", &mut lines));
        }
        lines.join("\n") + "\n"
    }
}

impl Fact {
    /// As in a `proof RULE` block.
    pub fn text(&self, model: &TargetModel) -> String {
        let mut lines = vec![];
        self.write(model, &mut lines);
        lines.join("\n")
    }

    fn write(&self, model: &TargetModel, lines: &mut Vec<String>) {
        let Self {
            name,
            variables,
            conditions,
            uses,
            statement,
            method,
        } = self;
        let variables = variables.iter().map(|variable| format!(" ${variable}"));
        lines.push(format!("  fact {name}{}", variables.collect::<String>()));
        let conditions = conditions.iter();
        lines.extend(conditions.map(|node| format!("    if {}", node.text(model))));
        lines.extend(uses.iter().map(|used| format!("    {}", used.text(model))));
        lines.push(format!("    {}", statement.text(model)));
        lines.extend(method.map(|method| format!("    {}", method.text())));
    }
}

impl Method {
    fn text(self) -> String {
        let mut words = Self::WORDS.iter();
        let word = words.find(|(known, _)| *known == self);
        let (_, word) = word.expect("WORDS has every method");
        format!("with {word}")
    }
}

impl steps::Step {
    fn write(&self, model: &TargetModel, indentation: &str, lines: &mut Vec<String>) {
        let (step, method) = match self {
            Self::Use(used) => (used.text(model), &None),
            Self::Unknown { name, value } => {
                (format!("unknown ${name} {}", value.text(model)), &None)
            }
            Self::Then { value, method } => (format!("then {}", value.text(model)), method),
        };
        lines.push(format!("{indentation}{step}"));
        lines.extend(method.map(|method| format!("{indentation}  {}", method.text())));
    }
}

impl Use {
    fn text(&self, model: &TargetModel) -> String {
        let Self { fact, values } = self;
        let values = values.iter().map(|value| format!(" {}", value.text(model)));
        format!("use {fact}{}", values.collect::<String>())
    }
}

impl Operand {
    fn text(&self, model: &TargetModel) -> String {
        let place = |place: &Place| match place {
            Place::Virtual(name) => format!("${name}"),
            Place::Fixed(register) => fixed(model, *register),
        };
        match self {
            Self::Register { input, output } => {
                let places = [input, output].into_iter().flatten().map(place);
                places.collect::<Vec<_>>().join(" -> ")
            }
            Self::Number(number) | Self::Named(number) => number.text(),
            Self::Symbol {
                operator: None,
                symbol,
            } => format!("@{symbol}"),
            Self::Symbol {
                operator: Some(operator),
                symbol,
            } => format!("reloc(\"{operator}\", @{symbol})"),
            Self::Pool(PoolValue::Number(number)) => format!("pool({})", number.text()),
            Self::Pool(PoolValue::Symbol(symbol)) => format!("pool(@{symbol})"),
        }
    }
}

impl Number {
    pub fn text(&self) -> String {
        // Operators bind more tightly than any other.
        let inside = |number: &Self| match number {
            Self::Binary(..) => format!("({})", number.text()),
            _ => number.text(),
        };
        match self {
            Self::Literal(value) => value.to_string(),
            Self::Constant(name) => name.clone(),
            Self::Negate(number) => format!("-{}", inside(number)),
            Self::Not(number) => format!("~{}", inside(number)),
            Self::Extend {
                signed,
                bits,
                number,
            } => {
                let name = if *signed { "sext" } else { "zext" };
                format!("{name}({}, {bits})", number.text())
            }
            Self::Binary(operator, a, b) => {
                let level = self.level();
                // Equal operators go from left to right.
                let part = |number: &Self, is_enough: bool| match is_enough {
                    true => number.text(),
                    false => format!("({})", number.text()),
                };
                let (left, right) = (part(a, a.level() >= level), part(b, b.level() > level));
                let mut symbols = PRECEDENCE.iter().copied().flatten();
                let symbol = symbols.find(|(_, known)| known == operator);
                let (symbol, _) = symbol.expect("PRECEDENCE has every operator");
                format!("{left} {symbol} {right}")
            }
        }
    }

    /// How tightly its operator binds. Highest if it needs no parentheses.
    fn level(&self) -> usize {
        let Self::Binary(operator, ..) = self else {
            return PRECEDENCE.len();
        };
        let has = |level: &&[(&str, _)]| level.iter().any(|(_, known)| known == operator);
        let level = PRECEDENCE.iter().position(has);
        level.expect("PRECEDENCE has every operator")
    }
}

fn fixed(model: &TargetModel, register: ArchitecturalRegister) -> String {
    let role = model.abi.registers.get(register);
    role.expect("the ABI names every register that a rule can")
        .name
        .clone()
}
