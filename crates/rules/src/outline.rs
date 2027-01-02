//! Patterns with `_` for anything and `#_` for a constant, such as `(add _ (shl _ #_))`.
//! They describe groups of left sides, for example those that an agent may work on.
//!
//! They are read like the pattern of a rule, but a rule cannot contain one.
use std::collections::BTreeSet;

use model::TargetModel;

use crate::{
    Node,
    number::Number,
    operation::Operation,
    parse::{Token, lines, read},
};

/// The name of the value and of the constant in an outline. A rule can use it for a value or
/// constant of its own, which makes no difference: names do not matter here.
const BLANK: &str = "_";

const ALLOWED: &str = "A pattern for a group of rules has only operations, `_` for anything and \
                       `#_` for a constant, such as `(add _ (shl _ #_))`";

/// It is itself a left side, the most general one that fits it: `_` is the value `$_`,
/// and `#_` the constant `#_`.
#[derive(Clone, Debug)]
pub struct Outline(Node);

impl Outline {
    pub fn parse(model: &TargetModel, text: &str) -> Result<Self, String> {
        let explain = |error: String| format!("{error}. {ALLOWED}");
        let mut lines = lines(text).map_err(explain)?;
        let line = match &mut lines[..] {
            [line] => line,
            [] => return Err(explain("there is no pattern".into())),
            _ => return Err(explain("there is more than one pattern".into())),
        };
        let refused = |text: String| Err(explain(format!("`{text}` is not allowed")));
        let mut is_operation = false;
        for token in &mut line.1 {
            let follows = *token == Token::Symbol("(");
            match token {
                Token::Marked('#', name) if name == BLANK => {}
                Token::Marked(mark, name) => return refused(format!("{mark}{name}")),
                Token::Number(number) => return refused(number.to_string()),
                Token::Name(_) if is_operation => {}
                Token::Name(name) if name == BLANK => *token = Token::Marked('$', BLANK.into()),
                Token::Name(name) => return refused(name.clone()),
                // The parser refuses the others.
                Token::Text(_) | Token::Symbol(_) => {}
            }
            is_operation = follows;
        }
        let node = read(model, "pattern", line, |parser| parser.node(true)).map_err(explain)?;
        match node {
            Node::Operation(..) => Ok(Self(node)),
            _ => Err(explain("a pattern must be an operation".into())),
        }
    }

    /// Reading it gives the same outline.
    pub fn text(&self, model: &TargetModel) -> String {
        self.0.text(model).replace("$_", BLANK)
    }

    /// The most general left side that fits it. So `b.fits(a.left_side())` says whether
    /// `a` is at least as specific as `b`: whether everything that fits `a` fits `b`.
    pub fn left_side(&self) -> &Node {
        &self.0
    }

    /// How many operations are inside each other. `(add _ _)` has 1.
    pub fn depth(&self) -> usize {
        depth(&self.0)
    }

    /// Whether the left side of a rule belongs to it, also with swapped operands where
    /// their order does not matter. `(ltu _ _)` also fits `(gtu $b $a)`.
    pub fn fits(&self, left_side: &Node) -> bool {
        fits(&self.0, left_side)
    }

    /// Where the operations of this outline are in a left side that fits: for each, the indexes
    /// of the operands on the way to it, so the outermost one has none. If it fits in several
    /// ways, those of all ways. Empty if it does not fit.
    pub fn places(&self, left_side: &Node) -> BTreeSet<Vec<usize>> {
        let mut found = BTreeSet::new();
        places(&self.0, left_side, &mut vec![], &mut found);
        found
    }

    /// All most general outlines that fit both: a left side fits one of them exactly if
    /// it fits both. There can be several, and their number can grow exponentially with
    /// the size.
    pub fn common(&self, other: &Self) -> Vec<Self> {
        common(&self.0, &other.0).into_iter().map(Self).collect()
    }
}

fn depth(node: &Node) -> usize {
    match node {
        Node::Operation(_, operands) => 1 + operands.iter().map(depth).max().unwrap_or(0),
        _ => 0,
    }
}

/// Whether `other` with swapped operands is the same as `operation`.
fn fits_swapped(operation: Operation, other: Operation) -> bool {
    operation.can_swap() && operation.swapped() == other
}

/// The compiler has a similar function, `match_node` in compiler.rs. That one compares a
/// rule with a program, not with the left side of another rule: for it, `(add $a #c)`
/// fits any address, with an offset of 0, and constants give conditions.
fn fits(outline: &Node, node: &Node) -> bool {
    match (outline, node) {
        (Node::Register(_), _)
        | (Node::Constant(_), Node::Constant(_) | Node::Number(Number::Literal(_))) => true,
        (Node::Operation(..), Node::Operation(..)) => orders(outline, node).next().is_some(),
        _ => false,
    }
}

/// The orders in which all operands of two operations fit: for each, whether it is swapped.
fn orders(outline: &Node, node: &Node) -> impl Iterator<Item = bool> {
    [false, true].into_iter().filter(move |is_swapped| {
        let (Node::Operation(wanted, _), Node::Operation(operation, _)) = (outline, node) else {
            return false;
        };
        let is_it = match is_swapped {
            false => wanted == operation,
            true => fits_swapped(*wanted, *operation),
        };
        is_it
            && pairs(outline, node, *is_swapped).all(|(_, pattern, operand)| fits(pattern, operand))
    })
}

/// The operands of two operations that belong together, with the index of the second one.
fn pairs<'n>(
    outline: &'n Node,
    node: &'n Node,
    is_swapped: bool,
) -> impl Iterator<Item = (usize, &'n Node, &'n Node)> {
    let operands = |node: &'n Node| match node {
        Node::Operation(_, operands) => &operands[..],
        _ => &[],
    };
    let (patterns, operands) = (operands(outline), operands(node));
    patterns.iter().enumerate().map(move |(index, pattern)| {
        let index = match is_swapped {
            false => index,
            true => operands.len() - 1 - index,
        };
        (index, pattern, &operands[index])
    })
}

/// `way` leads to `node`, and is the same again at the end.
fn places(outline: &Node, node: &Node, way: &mut Vec<usize>, found: &mut BTreeSet<Vec<usize>>) {
    for is_swapped in orders(outline, node) {
        found.insert(way.clone());
        for (index, pattern, operand) in pairs(outline, node, is_swapped) {
            way.push(index);
            places(pattern, operand, way, found);
            way.pop();
        }
    }
}

fn common(a: &Node, b: &Node) -> Vec<Node> {
    match (a, b) {
        (Node::Register(_), other) | (other, Node::Register(_)) => vec![other.clone()],
        (Node::Constant(_), Node::Constant(_)) => vec![a.clone()],
        (Node::Operation(operation, of_a), Node::Operation(other, of_b)) => {
            // Swapping both sides gives the same left sides as swapping none. So it is
            // enough to swap one of them.
            let mut found = vec![];
            if operation == other {
                found.extend(common_operands(of_a, &mut of_b.iter()));
            }
            if fits_swapped(*operation, *other) {
                found.extend(common_operands(of_a, &mut of_b.iter().rev()));
            }
            let found = found.into_iter();
            most_general(found.map(|operands| Node::Operation(*operation, operands)))
        }
        _ => vec![],
    }
}

/// Each way to choose one common part for every pair of operands.
fn common_operands(a: &[Node], b: &mut dyn Iterator<Item = &Node>) -> Vec<Vec<Node>> {
    a.iter().zip(b).fold(vec![vec![]], |so_far, (a, b)| {
        let choices = common(a, b);
        let longer = so_far.iter().flat_map(|operands| {
            let add = |choice: &Node| [&operands[..], std::slice::from_ref(choice)].concat();
            choices.iter().map(add)
        });
        longer.collect()
    })
}

/// Without those that fit another one, and with one of those that are the same.
fn most_general(nodes: impl Iterator<Item = Node>) -> Vec<Node> {
    let mut kept: Vec<Node> = vec![];
    for node in nodes {
        if !kept.iter().any(|other| fits(other, &node)) {
            kept.retain(|other| !fits(&node, other));
            kept.push(node);
        }
    }
    kept
}
