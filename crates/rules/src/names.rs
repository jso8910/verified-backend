//! Whether two rules are the same one, whatever names they use.
use crate::{Action, Node, Operand, Place, PoolValue, RESULT, Rule, Step, number::Number};

/// The names of one kind, in the order in which the rule uses them first.
#[derive(Default)]
struct Known(Vec<String>);

impl Known {
    fn rename(&mut self, name: &str) -> String {
        let index = self.0.iter().position(|known| known == name);
        let index = index.unwrap_or_else(|| {
            self.0.push(name.into());
            self.0.len() - 1
        });
        // No rule file can have such a name, so it is never `dst`.
        index.to_string()
    }
}

/// `$a`, `#c` and `@s` are different values, also if they have the same name.
#[derive(Default)]
struct Names {
    registers: Known,
    constants: Known,
    /// And labels: an instruction does not say which of the two it means.
    symbols: Known,
    /// Whether `$dst` is the result, and not one more value between two instructions.
    has_result: bool,
}

impl Rule {
    /// Two rules are the same one exactly if this is equal (Q606): they differ only in their own
    /// names, in those of their values, constants, symbols and labels, and in their marks. Which
    /// value is used where still counts, and so does `$dst` for the result. Everything that
    /// compares contradictions uses this.
    ///
    /// Each name becomes a number, counted from the left side on. So this is no rule that a file
    /// can have, and only good for comparing.
    pub fn without_names(&self) -> Self {
        // This names every field, so that a new one cannot be forgotten.
        let Self {
            name: _,
            pattern,
            into,
            condition,
            action,
            moves_sp: _,
        } = self;
        let mut names = Names {
            has_result: self.slots().result.is_some(),
            ..Names::default()
        };
        Self {
            name: String::new(),
            pattern: names.node(pattern),
            into: *into,
            condition: condition.as_ref().map(|number| names.number(number)),
            action: match action {
                Action::Select(steps) => {
                    Action::Select(steps.iter().map(|step| names.step(step)).collect())
                }
                Action::Rewrite(node) => Action::Rewrite(names.node(node)),
                Action::Combine(node) => Action::Combine(names.node(node)),
            },
            moves_sp: None,
        }
    }
}

impl Names {
    fn node(&mut self, node: &Node) -> Node {
        match node {
            Node::Operation(operation, operands) => {
                let operands = operands.iter().map(|operand| self.node(operand));
                Node::Operation(*operation, operands.collect())
            }
            Node::Register(name) => Node::Register(self.registers.rename(name)),
            Node::Fixed(register) => Node::Fixed(*register),
            Node::Constant(name) => Node::Constant(self.constants.rename(name)),
            Node::Number(number) => Node::Number(self.number(number)),
            Node::Symbol(name) => Node::Symbol(self.symbols.rename(name)),
            Node::Label(name) => Node::Label(self.symbols.rename(name)),
        }
    }

    fn number(&mut self, number: &Number) -> Number {
        match number {
            Number::Literal(value) => Number::Literal(*value),
            Number::Constant(name) => Number::Constant(self.constants.rename(name)),
            Number::Negate(a) => Number::Negate(self.number(a).into()),
            Number::Not(a) => Number::Not(self.number(a).into()),
            Number::Binary(operator, a, b) => {
                let a = self.number(a);
                Number::Binary(*operator, a.into(), self.number(b).into())
            }
            Number::Extend {
                signed,
                bits,
                number,
            } => Number::Extend {
                signed: *signed,
                bits: *bits,
                number: self.number(number).into(),
            },
        }
    }

    fn step(&mut self, Step { form, operands }: &Step) -> Step {
        Step {
            form: *form,
            operands: operands.iter().map(|one| self.operand(one)).collect(),
        }
    }

    fn operand(&mut self, operand: &Operand) -> Operand {
        match operand {
            Operand::Register { input, output } => Operand::Register {
                input: input.as_ref().map(|place| self.place(place)),
                output: output.as_ref().map(|place| self.place(place)),
            },
            Operand::Number(number) => Operand::Number(self.number(number)),
            Operand::Named(number) => Operand::Named(self.number(number)),
            Operand::Symbol { operator, symbol } => Operand::Symbol {
                operator: operator.clone(),
                symbol: self.symbols.rename(symbol),
            },
            Operand::Pool(PoolValue::Number(number)) => {
                Operand::Pool(PoolValue::Number(self.number(number)))
            }
            Operand::Pool(PoolValue::Symbol(symbol)) => {
                Operand::Pool(PoolValue::Symbol(self.symbols.rename(symbol)))
            }
        }
    }

    fn place(&mut self, place: &Place) -> Place {
        match place {
            Place::Virtual(name) if self.has_result && name == RESULT => place.clone(),
            Place::Virtual(name) => Place::Virtual(self.registers.rename(name)),
            Place::Fixed(register) => Place::Fixed(*register),
        }
    }
}
