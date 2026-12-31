//! The patterns that the search looks for: one operation of the catalogue, with
//! registers and constants as its operands.
use std::fmt;

use rules::{
    Node,
    number::Number,
    operation::{Comparison, OPERATIONS, Operation},
};

/// Names of a pattern's registers, constants, symbol and label.
pub const REGISTERS: [&str; 4] = ["a", "b", "c", "d"];
pub const CONSTANTS: [&str; 3] = ["c", "d", "e"];
pub const SYMBOL: &str = "s";
pub const LABEL: &str = "l";

/// Numbers that a comparison or store can name itself, because instructions often
/// do these with an instruction that is not about numbers.
pub const NUMBERS: [i64; 3] = [0, 1, -1];

/// What an operation does besides calculating.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Value,
    Load,
    Store,
    Branch,
}

/// What an instruction needs to have, to do the same as a pattern.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Shape {
    pub kind: Kind,
    /// How many different ones the pattern has.
    pub registers: usize,
    pub constants: usize,
    pub has_symbol: bool,
}

/// Such as `Value 2 1`, for a value from two registers and one constant.
impl fmt::Display for Shape {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let symbol = if self.has_symbol { " symbol" } else { "" };
        write!(
            f,
            "{:?} {} {}{symbol}",
            self.kind, self.registers, self.constants
        )
    }
}

#[derive(Clone, Debug)]
pub struct Pattern {
    pub node: Node,
    pub shape: Shape,
    /// Whether its only constant is a distance: there is no result if it is 32 or
    /// more.
    pub has_distance: bool,
    /// Whether its only constant is the distance of a rotation, which does the same
    /// for 32 more.
    pub has_rotation: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Leaf {
    Register,
    Constant,
    Number(i64),
}

/// Every pattern, without those that only swap the operands of another one.
pub fn patterns() -> Vec<Pattern> {
    let operations = OPERATIONS.iter().map(|(_, operation, _)| *operation);
    operations.flat_map(of).collect()
}

/// The patterns of each shape, with their numbers. Every shape is there once.
pub fn by_shape(patterns: &[Pattern]) -> Vec<(Shape, Vec<(usize, &Pattern)>)> {
    let mut all: Vec<(Shape, Vec<_>)> = vec![];
    for (index, pattern) in patterns.iter().enumerate() {
        match all.iter_mut().find(|(shape, _)| *shape == pattern.shape) {
            Some((_, same)) => same.push((index, pattern)),
            None => all.push((pattern.shape, vec![(index, pattern)])),
        }
    }
    all
}

fn of(operation: Operation) -> Vec<Pattern> {
    match operation {
        Operation::Value => {
            let shape = |constants, has_symbol| Shape {
                kind: Kind::Value,
                registers: 0,
                constants,
                has_symbol,
            };
            let node = |leaf| Node::Operation(operation, vec![leaf]);
            vec![
                Pattern {
                    node: node(Node::Constant(CONSTANTS[0].into())),
                    shape: shape(1, false),
                    has_distance: false,
                    has_rotation: false,
                },
                Pattern {
                    node: node(Node::Symbol(SYMBOL.into())),
                    shape: shape(0, true),
                    has_distance: false,
                    has_rotation: false,
                },
            ]
        }
        // The first operand is a comparison.
        Operation::Select | Operation::Branch => {
            let comparisons = OPERATIONS.iter().map(|(_, operation, _)| *operation);
            let comparisons = comparisons.filter(|o| matches!(o, Operation::Compare(_)));
            let all = comparisons.flat_map(|comparison| {
                leaves(comparison).into_iter().map(move |leaves| {
                    let mut names = Names::default();
                    let compared = names.operation(comparison, &leaves);
                    let mut operands = vec![compared];
                    match operation {
                        Operation::Branch => operands.push(Node::Label(LABEL.into())),
                        _ => operands.extend([0, 1].map(|_| names.leaf(Leaf::Register))),
                    }
                    names.pattern(operation, operands)
                })
            });
            all.collect()
        }
        _ => {
            let all = leaves(operation).into_iter().map(|leaves| {
                let mut names = Names::default();
                let operands = leaves.iter().map(|leaf| names.leaf(*leaf)).collect();
                names.pattern(operation, operands)
            });
            all.collect()
        }
    }
}

/// Every choice of operands with at least one register.
fn leaves(operation: Operation) -> Vec<Vec<Leaf>> {
    let numbers = NUMBERS.map(Leaf::Number);
    let register = vec![Leaf::Register];
    let constant = vec![Leaf::Register, Leaf::Constant];
    let any = [&constant[..], &numbers].concat();
    let choices = match operation {
        Operation::Binary(_) => vec![constant; 2],
        Operation::Compare(_) => vec![any.clone(), any],
        Operation::Ternary(_) => vec![constant; 3],
        // LLVM first puts every address into a register.
        Operation::Store(_) => vec![register, any],
        _ => vec![register; operation.operands()],
    };
    let mut all = vec![vec![]];
    for choices in choices {
        let longer = all.iter().flat_map(|leaves: &Vec<Leaf>| {
            choices.iter().map(|leaf| {
                let mut leaves = leaves.clone();
                leaves.push(*leaf);
                leaves
            })
        });
        all = longer.collect();
    }
    // The compiler also tries a rule with the operands of a comparison swapped.
    let is_swapped = matches!(operation, Operation::Compare(_)) || operation.commutes();
    all.retain(|leaves| {
        let is_register = |leaf: &Leaf| *leaf == Leaf::Register;
        let is_useful = !matches!(
            (operation, leaves.get(1)),
            (Operation::Compare(c), Some(Leaf::Number(number))) if is_known(c, *number)
        );
        leaves.iter().any(is_register) && (!is_swapped || is_register(&leaves[0])) && is_useful
    });
    all
}

/// Whether an operation has no result if its second operand is 32 or more. Only
/// tried for some numbers, but every operation of the catalogue with this limit has
/// it for all of them.
pub fn is_shift(operation: Operation) -> bool {
    let has_result = |distance| {
        operation
            .calculate(&[1, distance])
            .is_ok_and(|r| r.is_some())
    };
    matches!(operation, Operation::Binary(_))
        && has_result(31)
        && ![32, 33, 64, 1 << 16, 1 << 31, u32::MAX]
            .into_iter()
            .any(has_result)
}

/// Whether an operation does the same if its second operand is 32 more, but not for
/// all others. Only tried for some numbers, like [`is_shift`].
pub fn is_rotation(operation: Operation) -> bool {
    let result = |distance| operation.calculate(&[0x8234_5678, distance]);
    let repeats = |distance: u32| {
        let more = [32, 64, 1 << 16, 1 << 31].map(|more| result(distance + more));
        more.iter().all(|more| *more == result(distance))
    };
    matches!(operation, Operation::Binary(_)) && result(1) != result(2) && (0..32).all(repeats)
}

/// Whether a comparison with this number as its second operand has the same result for every
/// number. LLVM leaves out such a comparison.
pub fn is_known(comparison: Comparison, number: i64) -> bool {
    match comparison {
        Comparison::LessUnsigned | Comparison::GreaterEqualUnsigned => number == 0,
        Comparison::GreaterUnsigned | Comparison::LessEqualUnsigned => number == -1,
        _ => false,
    }
}

/// Gives each operand the next free name.
#[derive(Default)]
struct Names {
    registers: usize,
    constants: usize,
}

impl Names {
    fn leaf(&mut self, leaf: Leaf) -> Node {
        let mut next = |names: &[&str], count: fn(&mut Self) -> &mut usize| {
            let count = count(self);
            *count += 1;
            names[*count - 1].to_owned()
        };
        match leaf {
            Leaf::Register => Node::Register(next(&REGISTERS, |names| &mut names.registers)),
            Leaf::Constant => Node::Constant(next(&CONSTANTS, |names| &mut names.constants)),
            Leaf::Number(number) => Node::Number(Number::Literal(number)),
        }
    }

    fn operation(&mut self, operation: Operation, leaves: &[Leaf]) -> Node {
        let leaves = leaves.iter().map(|leaf| self.leaf(*leaf));
        Node::Operation(operation, leaves.collect())
    }

    fn pattern(self, operation: Operation, operands: Vec<Node>) -> Pattern {
        let kind = match operation {
            Operation::Load { .. } => Kind::Load,
            Operation::Store(_) => Kind::Store,
            Operation::Branch => Kind::Branch,
            _ => Kind::Value,
        };
        let is_shift = is_shift(operation);
        let has_constant = matches!(operands.get(1), Some(Node::Constant(_)));
        Pattern {
            has_distance: is_shift && has_constant,
            has_rotation: is_rotation(operation) && has_constant,
            node: Node::Operation(operation, operands),
            shape: Shape {
                kind,
                registers: self.registers,
                constants: self.constants,
                has_symbol: false,
            },
        }
    }
}
