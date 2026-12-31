//! Patterns with `_` for anything and `#_` for a constant, such as `(add _ (shl _ #_))`.
//! They describe groups of left sides, for example those that an agent may work on.
//!
//! They are read like the pattern of a rule, but a rule cannot contain one.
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
    (operation.commutes() || operation.swapped() != operation) && operation.swapped() == other
}

/// The compiler has a similar function, `match_node` in compiler.rs. That one compares a
/// rule with a program, not with the left side of another rule: for it, `(add $a #c)`
/// fits any address, with an offset of 0, and constants give conditions.
fn fits(outline: &Node, node: &Node) -> bool {
    match (outline, node) {
        (Node::Register(_), _)
        | (Node::Constant(_), Node::Constant(_) | Node::Number(Number::Literal(_))) => true,
        (Node::Operation(wanted, patterns), Node::Operation(operation, operands)) => {
            let all = |operands: &mut dyn Iterator<Item = &Node>| {
                patterns.iter().zip(operands).all(|(p, o)| fits(p, o))
            };
            (wanted == operation && all(&mut operands.iter()))
                || (fits_swapped(*wanted, *operation) && all(&mut operands.iter().rev()))
        }
        _ => false,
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
