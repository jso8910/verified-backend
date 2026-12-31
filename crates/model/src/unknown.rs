//! Takes away what the solver knows about some values.
//!
//! An agent names a part of a claim as an unknown value. Each place that has this value gets
//! a new name without a definition, so the solver must show the claim for every value there.
//! What is true for every value is true for the real one too, if only places with the real
//! value were replaced. So this asks about each place first.
use std::collections::HashSet;

use isa_spec::{
    claim::Definition,
    instruction_semantics::{Expr, select},
};

use crate::context::{constant_value, negate};

/// A value of the claim, and the expression that stands for it from now on.
pub struct Unknown {
    pub value: Expr,
    pub name: Expr,
}

/// The same definitions and expressions, with a name for each unknown value.
///
/// `are_equal` gets some conditions and two expressions. It must only say yes if these have
/// the same value in every state that the claim is about and in which all the conditions are
/// true. It is always asked about the expressions as they were, and never about new names.
///
/// In each state of the claim, all results have their old value if every new name has the
/// value that it stands for. That also holds for an assumption that was needed to show that
/// two values are equal: only states in which it is true count.
pub fn replace(
    definitions: &[Definition],
    exprs: &[Expr],
    unknown: &[Unknown],
    are_equal: impl FnMut(&[Expr], &Expr, &Expr) -> bool,
) -> (Vec<Definition>, Vec<Expr>) {
    let mut replacing = Replacing {
        unknown,
        compared: HashSet::new(),
        path: vec![],
        are_equal,
    };
    let definitions = definitions.iter().map(|definition| {
        let Definition { name, value } = definition.clone();
        let read = value.expr_width().map(|bits| Definition::read(name, bits));
        let found = read.as_ref().and_then(|read| replacing.find(read));
        let value = found.unwrap_or_else(|| replacing.inside(value));
        replacing.compared.extend(read);
        Definition { name, value }
    });
    let definitions = definitions.collect();
    let exprs = exprs.iter().map(|expr| replacing.replace(expr.clone()));
    let exprs = exprs.collect();
    (definitions, exprs)
}

struct Replacing<'u, F> {
    unknown: &'u [Unknown],
    /// The names of definitions, which have new values already if they need one.
    compared: HashSet<Expr>,
    /// The conditions under which the current expression matters.
    path: Vec<Expr>,
    are_equal: F,
}

impl<F: FnMut(&[Expr], &Expr, &Expr) -> bool> Replacing<'_, F> {
    fn find(&mut self, expr: &Expr) -> Option<Expr> {
        let width = expr.expr_width()?;
        let mut unknown = self.unknown.iter();
        let found = unknown.find(|unknown| {
            unknown.value.expr_width() == Some(width)
                && (unknown.value == *expr || (self.are_equal)(&self.path, expr, &unknown.value))
        });
        found.map(|unknown| unknown.name.clone())
    }

    fn replace(&mut self, expr: Expr) -> Expr {
        // A number says what it is by itself. It can also name a register.
        if matches!(expr, Expr::Const { .. }) {
            return expr;
        }
        // In an arm, more values can be equal than in the definition.
        if self.path.is_empty() && self.compared.contains(&expr) {
            return expr;
        }
        match self.find(&expr) {
            Some(name) => name,
            None => self.inside(expr),
        }
    }

    fn inside(&mut self, expr: Expr) -> Expr {
        match expr {
            // An arm only has to be right if it is chosen.
            Expr::Select {
                condition,
                when_true,
                when_false,
            } => {
                let arms = [
                    (condition.as_ref().clone(), *when_true),
                    (negate(condition.as_ref().clone()), *when_false),
                ];
                let [when_true, when_false] = arms.map(|(condition, arm)| {
                    self.path.push(condition);
                    let arm = self.replace(arm);
                    self.path.pop();
                    arm
                });
                select(self.replace(*condition), when_true, when_false)
            }
            Expr::ReadRegister { ref register, .. } if constant_value(register).is_some() => expr,
            expr => expr.map_children(|child| self.replace(child)),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use isa_spec::{
        claim::Defined,
        evaluator::evaluate_with_endianness,
        instruction_semantics::{
            add, constant, equal, extract, mul, read_memory, read_register, sub, unsigned_divide,
            unsigned_less_than,
        },
        machine::Endianness,
        semantic_matching::{BitWord, MachineState},
    };

    use super::*;
    use crate::context::mix;

    const NAMES: u16 = 40;

    fn register(number: u128) -> Expr {
        read_register(constant(number, 5), 32)
    }

    fn name(number: u128) -> BitWord {
        BitWord::new(number, NAMES)
    }

    /// `are_equal` says exactly what is true in one state, so that everything that can be
    /// replaced there is. The values must stay the same.
    #[test]
    fn replacing_keeps_the_values() {
        let [a, b, c] = [0, 1, 2].map(register);
        let sum = Definition::read(name(100), 32);
        let quotient = Definition::read(name(101), 32);
        let is_less = unsigned_less_than(a.clone(), b.clone());
        let definitions = [
            Definition {
                name: name(100),
                value: add(a.clone(), b.clone()),
            },
            Definition {
                name: name(101),
                value: unsigned_divide(sum.clone(), c.clone()),
            },
            Definition {
                name: name(102),
                // The arms can have the same value only where they are chosen.
                value: select(
                    is_less.clone(),
                    add(sub(b.clone(), a.clone()), sum.clone()),
                    mul(quotient.clone(), add(b.clone(), a.clone())),
                ),
            },
        ];
        let exprs = [
            Definition::read(name(102), 32),
            select(
                equal(sum.clone(), c.clone()),
                mul(c.clone(), quotient.clone()),
                c.clone(),
            ),
            extract(add(quotient.clone(), c.clone()), 15, 0),
            equal(read_memory(sum.clone(), 8), constant(0, 8)),
        ];
        let news = [
            (quotient.clone(), name(200)),
            (add(b.clone(), a.clone()), name(201)),
        ];
        let unknown = news.clone().map(|(value, name)| Unknown {
            value,
            name: Definition::read(name, 32),
        });
        let mut counts = HashSet::new();
        for seed in 0..500 {
            let mut state = MachineState::default();
            for register in 0..3 {
                let random = mix(seed, register);
                // Few values, so that some are equal.
                let value = BitWord::new((random >> 60 & 3).into(), 32);
                state.registers.insert(register.into(), value);
            }
            for address in 0..8 {
                state.memory.insert((address, 8), BitWord::new(address, 8));
            }
            let order = Endianness::Little;
            let calculate = |definitions: &[Definition], expr: &Expr| {
                let defined = Defined::new(&state, definitions, order).unwrap();
                evaluate_with_endianness(expr, &defined, order).unwrap()
            };
            let replaced = Cell::new(0);
            let are_equal = |path: &[Expr], x: &Expr, y: &Expr| {
                let mut path = path.iter();
                let applies = path.all(|expr| calculate(&definitions, expr) == BitWord::bool(true));
                let is_equal = applies && calculate(&definitions, x) == calculate(&definitions, y);
                replaced.set(replaced.get() + usize::from(is_equal));
                is_equal
            };
            let (new_definitions, new_exprs) = replace(&definitions, &exprs, &unknown, are_equal);
            counts.insert(replaced.get());
            // The new names have the values that they stand for.
            let mut all = definitions.to_vec();
            let values = news.iter().map(|(value, name)| Definition {
                name: *name,
                value: constant(calculate(&definitions, value).value, 32),
            });
            all.splice(0..0, values);
            for definition in new_definitions {
                all.retain(|known| known.name != definition.name);
                all.push(definition);
            }
            for (new, old) in new_exprs.iter().zip(&exprs) {
                assert_eq!(calculate(&all, new), calculate(&definitions, old), "{seed}");
            }
        }
        assert!(counts.len() > 2, "{counts:?}");
    }

    /// Nothing is left of a value, and nothing else is replaced.
    #[test]
    fn only_equal_values_are_replaced() {
        let [a, b] = [0, 1].map(register);
        let quotient = unsigned_divide(a.clone(), b.clone());
        let [read, unknown] = [100, 200].map(|number| Definition::read(name(number), 32));
        let definitions = [Definition {
            name: name(100),
            value: quotient.clone(),
        }];
        let other = unsigned_divide(b.clone(), a.clone());
        let exprs = [
            add(mul(quotient.clone(), b.clone()), other.clone()),
            mul(read.clone(), a.clone()),
            constant(0, 32),
        ];
        let news = [Unknown {
            value: read.clone(),
            name: unknown.clone(),
        }];
        // It never compares what is written the same.
        let are_equal = |_: &[Expr], x: &Expr, y: &Expr| {
            assert_ne!(x, y);
            *x == quotient && *y == read
        };
        let (definitions, exprs) = replace(&definitions, &exprs, &news, are_equal);
        assert_eq!(definitions[0].value, unknown);
        let expected = [add(mul(unknown, b), other), mul(read, a), constant(0, 32)];
        assert_eq!(exprs, expected);
    }
}
