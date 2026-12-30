//! What a pattern or a replacement does, and when that is undefined.
//!
//! This is the only place that says how something undefined spreads from an
//! operation to those that use it. "Prover" in `docs/decisions.md` has the exact
//! definition. The random tester calculates with known numbers and the prover
//! with unknown ones. Both use [`describe`], so they agree about every case.
//!
//! Where LLVM's documentation leaves a case open, each [`Side`] of a rule takes
//! the answer that refuses more rules.
use isa_spec::instruction_semantics::{Expr, bool_const, constant, equal};
use model::conditions::{all, both, choose, either, negate};

use crate::{
    Node,
    operation::{Binary, Meaning, Operation, Undefined},
};

/// Which side of a rule a tree is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// Where its behavior is undefined, a rule may do anything. So this counts as
    /// undefined only what LLVM's documentation surely says.
    Pattern,
    /// Its behavior must be defined wherever the pattern's is. So this counts as
    /// undefined all that could be.
    Replacement,
}

/// Bytes that an operation reads or writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Access {
    /// 32 bits.
    pub address: Expr,
    pub bytes: u16,
}

/// What a tree of operations does. The conditions have one bit.
pub struct Tree {
    /// Of its root.
    pub meaning: Meaning,
    /// Whether the value of the root, or the one that it stores, means something.
    /// Always, if there is none.
    pub has_result: Expr,
    /// Whether the program may do this at all. If not, nothing else here means
    /// anything, and an instruction may trap.
    pub has_behavior: Expr,
    /// Every load, in the order of the text. A `select` loads both values.
    pub loads: Vec<Access>,
}

/// Where the parts of a tree come from.
pub trait Source {
    type Error;

    /// The 32 bits of a node that is not an operation.
    fn leaf(&mut self, leaf: &Node) -> Result<Expr, Self::Error>;

    /// Called for each access before its value is used.
    fn access(&mut self, access: &Access) -> Result<(), Self::Error>;

    /// Called for each operation with its operands, before its value is used.
    fn operation(&mut self, _: Operation, _operands: &[Expr]) {}

    /// The same value in a shorter form, which the tree then uses instead.
    fn shorten(&mut self, value: Expr) -> Result<Expr, Self::Error>;
}

/// `strict_alignment` is that of the machine.
pub fn describe<S: Source>(
    node: &Node,
    side: Side,
    strict_alignment: bool,
    source: &mut S,
) -> Result<Tree, S::Error> {
    let mut walk = Walk {
        side,
        strict_alignment,
        source,
        has_behavior: bool_const(true),
        loads: vec![],
    };
    let (meaning, has_result) = walk.visit(node)?;
    Ok(Tree {
        meaning,
        has_result,
        has_behavior: walk.has_behavior,
        loads: walk.loads,
    })
}

struct Walk<'s, S> {
    side: Side,
    strict_alignment: bool,
    source: &'s mut S,
    has_behavior: Expr,
    loads: Vec<Access>,
}

impl<S: Source> Walk<'_, S> {
    /// What a node does, and whether its result is defined.
    fn visit(&mut self, node: &Node) -> Result<(Meaning, Expr), S::Error> {
        let Node::Operation(operation, operands) = node else {
            let value = self.source.leaf(node)?;
            return Ok((Meaning::Value(value), bool_const(true)));
        };
        let (mut values, mut defined) = (vec![], vec![]);
        for operand in operands {
            let (meaning, is_defined) = self.visit(operand)?;
            let Meaning::Value(value) = meaning else {
                unreachable!("rules are checked before: only an operation with a value is one");
            };
            values.push(value);
            defined.push(is_defined);
        }

        let access = match operation {
            Operation::Load { bits, .. } | Operation::Store(bits) => Some(Access {
                address: values[0].clone(),
                bytes: u16::from(bits / 8),
            }),
            _ => None,
        };
        let mut has_result = match operation {
            // The value that is not chosen does not matter.
            Operation::Select => {
                let is_first = negate(equal(values[0].clone(), constant(0, 32)));
                let chosen = choose(is_first, defined[1].clone(), defined[2].clone());
                both(defined[0].clone(), chosen)
            }
            Operation::Store(_) => defined[1].clone(),
            Operation::Branch => bool_const(true),
            _ => all(defined.clone()),
        };
        let mut allowed = match operation {
            // An undefined value must never be an address or decide a branch
            // (LangRef, "Poison Values").
            Operation::Load { .. } | Operation::Store(_) | Operation::Branch => defined[0].clone(),
            _ => bool_const(true),
        };
        let inputs = match (worst_operands(*operation), self.side) {
            // The behavior must be defined for whatever an undefined operand is.
            (Some(worst), Side::Replacement) => {
                let inputs = values.iter().zip(&defined).zip(worst);
                let inputs = inputs.map(|((value, is_defined), worst)| {
                    choose(
                        is_defined.clone(),
                        value.clone(),
                        constant(worst.into(), 32),
                    )
                });
                inputs.collect()
            }
            _ => values.clone(),
        };
        match operation.definedness(&inputs, self.strict_alignment) {
            Some((is_defined, Undefined::Result)) => has_result = both(has_result, is_defined),
            Some((is_defined, Undefined::Behavior)) => {
                // LLVM does not say what a division by an undefined number does if
                // that number happens to be harmless.
                let is_harmless = match (worst_operands(*operation), self.side) {
                    (Some(_), Side::Pattern) => negate(all(defined)),
                    _ => bool_const(false),
                };
                allowed = both(allowed, either(is_harmless, is_defined));
            }
            None => {}
        }
        let has_behavior = both(self.has_behavior.clone(), allowed);
        self.has_behavior = self.source.shorten(has_behavior)?;
        let has_result = self.source.shorten(has_result)?;

        if let Some(access) = access {
            self.source.access(&access)?;
            if operation.has_value() {
                self.loads.push(access);
            }
        }
        self.source.operation(*operation, &values);
        let mut shorten = |value| self.source.shorten(value);
        let meaning = match operation.meaning(&values) {
            Meaning::Value(value) => Meaning::Value(shorten(value)?),
            Meaning::Branch(condition) => Meaning::Branch(shorten(condition)?),
            Meaning::Store { address, value } => Meaning::Store {
                address: shorten(address)?,
                value: shorten(value)?,
            },
        };
        Ok((meaning, has_result))
    }
}

/// For an operation whose operands can make its behavior undefined by their
/// values, the numbers that do so most easily: whenever some value of an
/// undefined operand does it, this one does.
fn worst_operands(operation: Operation) -> Option<[u32; 2]> {
    match operation {
        Operation::Binary(
            Binary::DivUnsigned | Binary::DivSigned | Binary::RemUnsigned | Binary::RemSigned,
        ) => Some([1 << 31, 0]),
        _ => None,
    }
}
