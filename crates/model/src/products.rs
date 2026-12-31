//! Makes equal products, quotients and remainders look equal to the solver.
//!
//! A solver compares two products bit by bit, which can take hours. That two
//! factors are equal is easy to show, even if one is a copy in another register.
//! So this shows it first, and then uses the same name for both products. Most
//! claims are then true whatever the products are.
use isa_spec::{
    claim::Definition,
    instruction_semantics::{Expr, extract, mul, select},
    semantic_matching::BitWord,
};

use crate::context::{negate, visit};

/// A claim in which each product, quotient and remainder has a name. Equal ones
/// have the same name.
pub struct Shared {
    pub definitions: Vec<Definition>,
    pub conclusion: Expr,
    /// The facts, with the same names.
    pub facts: Vec<Expr>,
    /// The definitions of the new names. Without them, the claim is about any
    /// products.
    products: Vec<BitWord>,
}

impl Shared {
    /// `None` if the claim and the facts have no products. `facts` are true in every state, and say
    /// how products of the claim are related, which their names alone do not.
    ///
    /// `are_equal` gets the definitions so far, also those of products, some
    /// conditions, and two expressions. It must only say yes if these have the same
    /// value in every state that the claim is about and in which all the conditions
    /// are true.
    pub fn new(
        definitions: &[Definition],
        conclusion: &Expr,
        facts: &[Expr],
        new_name: impl FnMut() -> BitWord,
        are_equal: impl FnMut(&[Definition], &[Expr], &Expr, &Expr) -> bool,
    ) -> Option<Self> {
        let mut sharing = Sharing {
            known: vec![],
            definitions: vec![],
            path: vec![],
            new_name,
            are_equal,
        };
        // A definition uses only earlier ones, also the new ones for products.
        for definition in definitions {
            let value = sharing.share(definition.value.clone());
            let name = definition.name;
            sharing.definitions.push(Definition { name, value });
        }
        let conclusion = sharing.share(conclusion.clone());
        let facts = facts.iter().map(|fact| sharing.share(fact.clone()));
        let facts = facts.collect();
        if sharing.known.is_empty() {
            return None;
        }
        Some(Self {
            definitions: sharing.definitions,
            conclusion,
            facts,
            products: sharing.known.into_iter().map(|(_, name)| name).collect(),
        })
    }

    /// The definitions without those of products. Whatever is always true with
    /// these is always true.
    pub fn without_products(&self) -> Vec<Definition> {
        let definitions = self.definitions.iter();
        let others = definitions.filter(|d| !self.products.contains(&d.name));
        others.cloned().collect()
    }
}

/// Whether there is a product, quotient or remainder in one of these.
pub fn are_in(exprs: &[Expr], definitions: &[Definition]) -> bool {
    let values = definitions.iter().map(|definition| &definition.value);
    exprs.iter().chain(values).any(is_there)
}

fn is_there(expr: &Expr) -> bool {
    let mut is_there = false;
    visit(expr, &mut |part| is_there |= operands(part).is_some());
    is_there
}

struct Sharing<N, F> {
    /// Every different product, quotient and remainder, with its name.
    known: Vec<(Expr, BitWord)>,
    definitions: Vec<Definition>,
    /// The conditions under which the current expression matters.
    path: Vec<Expr>,
    new_name: N,
    are_equal: F,
}

impl<N, F> Sharing<N, F>
where
    N: FnMut() -> BitWord,
    F: FnMut(&[Definition], &[Expr], &Expr, &Expr) -> bool,
{
    fn share(&mut self, expr: Expr) -> Expr {
        if !is_there(&expr) {
            return expr;
        }
        let expr = match narrow(expr) {
            // A product in one arm only has to be right if that arm is chosen.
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
                    let arm = self.share(arm);
                    self.path.pop();
                    arm
                });
                select(self.share(*condition), when_true, when_false)
            }
            expr => expr.map_children(|child| self.share(child)),
        };
        if operands(&expr).is_none() {
            return expr;
        }
        let width = expr.expr_width().expect("both factors have the same width");
        for index in 0..self.known.len() {
            let (known, name) = self.known[index].clone();
            let is_same = have_equal_operands(&expr, &known, |a, b| {
                (self.are_equal)(&self.definitions, &self.path, a, b)
            });
            if is_same {
                return Definition::read(name, width);
            }
        }
        let name = (self.new_name)();
        self.known.push((expr.clone(), name));
        self.definitions.push(Definition { name, value: expr });
        Definition::read(name, width)
    }
}

/// Whether both are products, both quotients or both remainders, of the same two values.
/// Then they are equal. `are_equal` is only asked about operands that are written in
/// different ways.
pub fn have_equal_operands(
    ours: &Expr,
    theirs: &Expr,
    mut are_equal: impl FnMut(&Expr, &Expr) -> bool,
) -> bool {
    let (Some(ours), Some(theirs)) = (operands(ours), operands(theirs)) else {
        return false;
    };
    let mut are_both_equal = |ours: [&Expr; 2], theirs: [&Expr; 2]| {
        let mut pairs = ours.into_iter().zip(theirs);
        pairs.all(|(a, b)| a == b || are_equal(a, b))
    };
    theirs.kind == ours.kind
        && theirs.left.expr_width() == ours.left.expr_width()
        && (are_both_equal([ours.left, ours.right], [theirs.left, theirs.right])
            || ours.kind == Kind::Product
                && are_both_equal([ours.left, ours.right], [theirs.right, theirs.left]))
}

/// The low bits of a product, as a product of the factors' low bits. The other
/// bits of the factors only count for higher bits of the product. Some ISAs
/// describe a product of 32 bits as half of one of 64.
fn narrow(expr: Expr) -> Expr {
    match &expr {
        Expr::Extract {
            value,
            high,
            low: 0,
        } => match value.as_ref() {
            Expr::Mul(a, b) => {
                let [a, b] = [a, b].map(|factor| extract(factor.as_ref().clone(), *high, 0));
                mul(a, b)
            }
            _ => expr,
        },
        _ => expr,
    }
}

#[derive(PartialEq, Eq)]
enum Kind {
    Product,
    Quotient,
    Remainder,
}

struct Operands<'e> {
    kind: Kind,
    left: &'e Expr,
    right: &'e Expr,
}

/// `None` for everything that the solver is fast with.
fn operands(expr: &Expr) -> Option<Operands<'_>> {
    let (kind, left, right) = match expr {
        Expr::Mul(left, right) => (Kind::Product, left, right),
        Expr::UnsignedDivide(left, right) => (Kind::Quotient, left, right),
        Expr::UnsignedRemainder(left, right) => (Kind::Remainder, left, right),
        _ => return None,
    };
    Some(Operands { kind, left, right })
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeSet, slice};

    use isa_spec::{
        claim::Defined,
        evaluator::{evaluate, evaluate_with_endianness},
        instruction_semantics::{
            add, bool_const, constant, equal, read_register, sign_extend, unsigned_divide,
            unsigned_remainder,
        },
        machine::Endianness,
        semantic_matching::MachineState,
    };

    use super::*;
    use crate::context::mix;

    const NAMES: u16 = 40;

    fn register(number: u128) -> Expr {
        read_register(constant(number, 5), 32)
    }

    fn state(seed: u64) -> MachineState {
        let mut state = MachineState::default();
        for register in 0..4 {
            // Few values, so that some are equal and some are 0.
            let value = match mix(seed, register) {
                random if random >> 62 != 0 => random >> 30 & 1,
                random => random & 0xffff_ffff,
            };
            state
                .registers
                .insert(register.into(), BitWord::new(value.into(), 32));
        }
        state
    }

    #[test]
    fn narrow_products_have_the_same_value() {
        let factors = [sign_extend(register(0), 64), sign_extend(register(1), 64)];
        for high in [0, 7, 30, 31, 32, 63] {
            let [a, b] = factors.clone();
            let low = extract(mul(a, b), high, 0);
            let narrowed = narrow(low.clone());
            assert!(matches!(narrowed, Expr::Mul(..)));
            for seed in 0..100 {
                let state = state(seed);
                assert_eq!(evaluate(&narrowed, &state), evaluate(&low, &state));
            }
        }
        // Higher bits depend on more.
        let [a, b] = factors;
        let high = extract(mul(a, b), 63, 32);
        assert_eq!(narrow(high.clone()), high);
    }

    /// `are_equal` says exactly what is true in one state, so that everything that
    /// can be shared there is. The value must stay the same.
    #[test]
    fn sharing_keeps_the_value() {
        let [a, b, c] = [0, 1, 2].map(register);
        let is_a_zero = equal(a.clone(), constant(0, 32));
        let name = BitWord::new(100, NAMES);
        let product = mul(a.clone(), b.clone());
        let definitions = [Definition {
            name,
            // In one arm, `a` is 0, so these look equal there and nowhere else.
            value: select(
                is_a_zero,
                add(mul(constant(0, 32), c.clone()), product.clone()),
                add(
                    mul(b.clone(), a.clone()),
                    unsigned_divide(product, c.clone()),
                ),
            ),
        }];
        let conclusion = add(
            mul(Definition::read(name, 32), mul(a.clone(), c.clone())),
            add(
                unsigned_remainder(a.clone(), c.clone()),
                add(unsigned_divide(a.clone(), c.clone()), mul(a.clone(), b)),
            ),
        );
        // It shares some of its products with the claim.
        let fact = add(
            mul(c.clone(), a.clone()),
            unsigned_divide(Definition::read(name, 32), add(a, c)),
        );
        let mut counts = BTreeSet::new();
        for seed in 0..500 {
            let state = state(seed);
            let calculate = |definitions: &[Definition], expr: &Expr| {
                let order = Endianness::Little;
                let defined = Defined::new(&state, definitions, order).unwrap();
                evaluate_with_endianness(expr, &defined, order).ok()
            };
            let expected = [&conclusion, &fact].map(|expr| calculate(&definitions, expr).unwrap());
            // This state finds registers by number alone.
            let mut next = 100;
            let new_name = || {
                next += 1;
                BitWord::new(next, NAMES)
            };
            let are_equal = |known: &[Definition], path: &[Expr], a: &Expr, b: &Expr| {
                let holds = |expr: &Expr| calculate(known, expr) == Some(BitWord::bool(true));
                let [a, b] = [a, b].map(|expr| calculate(known, expr).unwrap());
                !path.iter().all(holds) || a == b
            };
            let shared = Shared::new(
                &definitions,
                &conclusion,
                slice::from_ref(&fact),
                new_name,
                are_equal,
            );
            let shared = shared.unwrap();
            let shared_exprs = [&shared.conclusion, &shared.facts[0]];
            let actual = shared_exprs.map(|expr| calculate(&shared.definitions, expr).unwrap());
            assert_eq!(actual, expected, "{seed}");
            counts.insert(shared.products.len());
            assert!(shared.without_products().len() == 1);
        }
        // How many can be shared depends on the state.
        assert!(counts.len() > 2, "{counts:?}");
        assert!(!is_there(&bool_const(true)));
    }
}
