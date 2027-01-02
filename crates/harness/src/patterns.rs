//! Which cycles of the programs are spent at places where a pattern fits. Agents use it to judge
//! a rule before they work on it. Nobody decides anything with these numbers.
//!
//! The compiler writes down the operations of the program just before it chooses instructions, and
//! which of them each instruction calculates ([`programs::measure::operations`]). [`Outline`]
//! alone says what fits.
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use model::TargetModel;
use programs::measure::{Ran, Share, Time, share};
use rules::{
    Node,
    number::Number,
    operation::{Binary, Operation},
    outline::Outline,
};

/// A pattern can have at most so many operations inside each other (Q586). The compiler reads
/// this many in each place, so no deeper one would be found everywhere.
pub const MOST_LEVELS: usize = 4;

/// The operations of all programs of the groups, as the last measurement found them.
pub struct Patterns {
    /// None is empty, and there is at least one.
    groups: Vec<Vec<Program>>,
}

struct Program {
    cycles: u64,
    functions: Vec<Function>,
}

/// The operations of one function and the cycles of its instructions.
pub struct Function {
    operations: BTreeMap<u32, Known>,
    ran: Arc<Ran>,
}

struct Known {
    /// As the compiler wrote it: `$3` is the result of operation 3.
    node: Node,
    is_shared: bool,
}

/// An operation of a program, or a part of it that has no number of its own.
#[derive(Clone, Copy)]
struct Part<'f> {
    node: &'f Node,
    /// Of the operation that it belongs to.
    number: u32,
    /// Something outside of the place needs it too, or only something like this needs it.
    is_elsewhere: bool,
}

/// What a pattern takes now.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PatternTime<T> {
    /// Of all instructions that calculate an operation of the pattern at a place where it fits.
    pub all: T,
    /// The part of those that only calculate operations whose result something else needs too.
    /// This includes what is below such an operation.
    pub elsewhere: T,
}

impl Patterns {
    /// `groups` is from [`programs::measure::in_groups`].
    pub fn new(model: &TargetModel, groups: &[Vec<&Time>]) -> Result<Self, String> {
        let program = |time: &&Time| {
            let functions = time.functions.values();
            let functions = functions.map(|ran| Function::new(model, Arc::clone(ran)));
            Ok(Program {
                cycles: time.cycles,
                functions: functions.collect::<Result<_, String>>()?,
            })
        };
        let groups = groups.iter();
        let groups = groups.map(|programs| programs.iter().map(program).collect());
        Ok(Self {
            groups: groups.collect::<Result<_, String>>()?,
        })
    }

    /// The shares, put together as those of the rules (Q430).
    pub fn time(&self, pattern: &Outline) -> PatternTime<Share> {
        let program = |program: &Program| {
            let mut sum = PatternTime::default();
            for function in &program.functions {
                let PatternTime { all, elsewhere } = function.cycles(pattern);
                sum.all += all;
                sum.elsewhere += elsewhere;
            }
            let part = |cycles: u64| cycles as f64 / program.cycles as f64;
            [part(sum.all), part(sum.elsewhere)]
        };
        let groups = self.groups.iter();
        let groups = groups.map(|programs| programs.iter().map(program).collect());
        let groups: Vec<Vec<[f64; 2]>> = groups.collect();
        PatternTime {
            all: share(&groups, |parts| parts[0]),
            elsewhere: share(&groups, |parts| parts[1]),
        }
    }
}

impl Function {
    /// Fails if the compiler wrote an operation that is none of the rules.
    pub fn new(model: &TargetModel, ran: Arc<Ran>) -> Result<Self, String> {
        let operations = ran.operations.iter().map(|(number, operation)| {
            let tree = &operation.tree;
            let wrong = |why: &str| format!("the operation {tree:?} of a program is wrong: {why}");
            let node = Node::parse(model, tree).map_err(|why| wrong(&why))?;
            if !matches!(node, Node::Operation(..)) {
                return Err(wrong("it is only a value"));
            }
            let mut is_known = true;
            node.visit(&mut |node| {
                is_known &= number_in(node).is_none_or(|n| ran.operations.contains_key(&n));
            });
            if !is_known {
                return Err(wrong("a part of it is missing"));
            }
            let is_shared = operation.is_shared;
            Ok((*number, Known { node, is_shared }))
        });
        Ok(Self {
            operations: operations.collect::<Result<_, _>>()?,
            ran,
        })
    }

    /// The cycles of the instructions at all places where the pattern fits. An instruction counts
    /// once, also if several places need it.
    pub fn cycles(&self, pattern: &Outline) -> PatternTime<u64> {
        let (mut all, mut own) = (BTreeSet::new(), BTreeSet::new());
        for (&number, Known { node, .. }) in &self.operations {
            // The pattern can also begin inside an operation with a number.
            node.visit(&mut |node| {
                if !matches!(node, Node::Operation(..)) {
                    return;
                }
                let place = Part {
                    node,
                    number,
                    is_elsewhere: false,
                };
                for part in self.parts(pattern, place) {
                    all.insert(part.number);
                    if !part.is_elsewhere {
                        own.insert(part.number);
                    }
                }
            });
        }
        let cycles = self.ran.cycles(&all);
        PatternTime {
            all: cycles,
            elsewhere: cycles - self.ran.cycles(&own),
        }
    }

    /// The operations of the pattern if it fits at this place, and otherwise none.
    fn parts<'f>(&'f self, pattern: &Outline, place: Part<'f>) -> Vec<Part<'f>> {
        let node = self.whole(place, pattern.depth());
        let mut ways = pattern.places(&node);
        if let Some(node) = with_offset(pattern, node) {
            for mut way in pattern.places(&node) {
                // The addition is the first operand, and the program does not have it.
                match way[..] {
                    [0] => continue,
                    [0, ..] => drop(way.remove(0)),
                    _ => {}
                }
                ways.insert(way);
            }
        }
        let part = |way: Vec<usize>| {
            let operand = |part: Part<'f>, index: usize| match part.node {
                Node::Operation(_, operands) => self.operand(part, &operands[index]),
                _ => unreachable!("a way goes only through operations"),
            };
            way.into_iter().fold(place, operand)
        };
        ways.into_iter().map(part).collect()
    }

    /// With the operations whose results it needs, down to so many levels. Deeper ones are `$_`.
    fn whole(&self, part: Part, levels: usize) -> Node {
        match part.node {
            Node::Operation(operation, operands) if levels > 0 => {
                let operands = operands.iter().map(|operand| {
                    let operand = self.operand(part, operand);
                    self.whole(operand, levels - 1)
                });
                Node::Operation(*operation, operands.collect())
            }
            Node::Operation(..) => Node::Register("_".into()),
            node => node.clone(),
        }
    }

    /// An operand of this part. If it is the result of another operation, that one.
    fn operand<'f>(&'f self, part: Part<'f>, operand: &'f Node) -> Part<'f> {
        match number_in(operand) {
            Some(number) => {
                let Known { node, is_shared } = &self.operations[&number];
                Part {
                    node,
                    number,
                    is_elsewhere: part.is_elsewhere || *is_shared,
                }
            }
            None => Part {
                node: operand,
                ..part
            },
        }
    }
}

/// The operation whose result this is.
fn number_in(node: &Node) -> Option<u32> {
    match node {
        Node::Register(name) => name.parse().ok(),
        _ => None,
    }
}

const ADD: Operation = Operation::Binary(Binary::Add);

/// The same load or store with an address that adds 0, because a rule for an address with an
/// offset also fits one without. Only for a pattern with such an address, and not if this
/// address is an addition already, as in the compiler.
///
/// The compiler also lets a constant of 0 stand for a missing addition everywhere else in a
/// pattern. This does not, so that `(xor (add _ #_) _)` does not have the cycles of every `xor`.
fn with_offset(pattern: &Outline, mut access: Node) -> Option<Node> {
    let Node::Operation(ADD, operands) = address(pattern.left_side())? else {
        return None;
    };
    let mut operands = operands.iter();
    if !operands.any(|operand| matches!(operand, Node::Constant(_))) {
        return None;
    }
    let old = address(&access)?.clone();
    if matches!(old, Node::Operation(ADD, _)) {
        return None;
    }
    if let Node::Operation(_, operands) = &mut access {
        operands[0] = Node::Operation(ADD, vec![old, Node::Number(Number::Literal(0))]);
    }
    Some(access)
}

/// Of a load or store.
fn address(node: &Node) -> Option<&Node> {
    match node {
        Node::Operation(Operation::Load { .. } | Operation::Store(_), operands) => operands.first(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use programs::measure::Operation as Recorded;

    use super::*;
    use crate::common::model;

    /// Each operation has its number, whether its result is needed at several places, and its
    /// tree. Each root has what it covers, and its cycles.
    fn function(
        operations: &[(u32, bool, &str)],
        roots: &[(u32, &[u32], u64)],
    ) -> Result<Function, String> {
        let operations = operations.iter().map(|(number, is_shared, tree)| {
            let (tree, is_shared) = (tree.to_string(), *is_shared);
            (*number, Recorded { tree, is_shared })
        });
        let roots = roots
            .iter()
            .map(|(root, covered, cycles)| (*root, (covered.iter().copied().collect(), *cycles)));
        let ran = Ran {
            operations: operations.collect(),
            roots: roots.collect(),
        };
        Function::new(model("toymin"), Arc::new(ran))
    }

    fn check(function: &Function, cases: &[(&str, u64, u64)]) {
        for (pattern, all, elsewhere) in cases {
            let (all, elsewhere) = (*all, *elsewhere);
            let outline = Outline::parse(model("toymin"), pattern).unwrap();
            let expected = PatternTime { all, elsewhere };
            assert_eq!(function.cycles(&outline), expected, "{pattern}");
        }
    }

    #[test]
    fn places_can_overlap() {
        // Each place for two additions needs two of the three instructions.
        let chain = function(
            &[
                (0, false, "(add $_ $_)"),
                (1, false, "(add $0 $_)"),
                (2, false, "(add $_ $1)"),
                (3, false, "(mul $_ 12)"),
            ],
            &[(0, &[0], 1), (1, &[1], 10), (2, &[2], 100), (3, &[3], 1000)],
        );
        check(
            &chain.unwrap(),
            &[
                ("(add _ _)", 111, 0),
                ("(add _ (add _ _))", 111, 0),
                ("(add (add (add _ _) _) _)", 111, 0),
                ("(add _ (add _ (add _ (add _ _))))", 0, 0),
                ("(mul _ #_)", 1000, 0),
                ("(add _ #_)", 0, 0),
                ("(sub _ _)", 0, 0),
            ],
        );
    }

    /// The shift is needed twice. What is below it is needed there too.
    #[test]
    fn says_what_is_needed_elsewhere() {
        let shared = function(
            &[
                (0, false, "(and $_ 3)"),
                (1, true, "(shl $0 2)"),
                (2, false, "(add $1 $_)"),
                (3, false, "(sub $2 $1)"),
            ],
            // The last one shifts again, together with its own operation.
            &[
                (0, &[0], 1),
                (1, &[1], 10),
                (2, &[2], 100),
                (3, &[1, 3], 1000),
            ],
        );
        check(
            &shared.unwrap(),
            &[
                ("(shl _ #_)", 1010, 0),
                ("(add _ (shl _ #_))", 1110, 1010),
                ("(add _ (shl (and _ _) _))", 1111, 1011),
                ("(sub _ (shl _ _))", 1010, 10),
                ("(sub (add _ _) _)", 1100, 0),
            ],
        );
    }

    /// An operation can have several without a number of their own, and several ways to fit.
    #[test]
    fn finds_every_part_of_an_operation() {
        let inside = function(
            &[
                (0, false, "(shrs (shl $_ 12) 12)"),
                (1, false, "(shl $_ 3)"),
                (2, false, "(add $0 $1)"),
                (3, false, "(branch (ne $2 0) @_)"),
                (4, false, "(branch (gtu $_ -7) @_)"),
            ],
            &[
                (0, &[0], 1),
                (1, &[1], 10),
                (2, &[2], 100),
                (3, &[3], 1000),
                (4, &[4], 10000),
            ],
        );
        check(
            &inside.unwrap(),
            &[
                ("(shl _ #_)", 11, 0),
                ("(shrs (shl _ #_) #_)", 1, 0),
                ("(add (shrs _ _) (shl _ _))", 111, 0),
                ("(add (shrs (shl _ _) _) _)", 101, 0),
                ("(ne (add _ _) #_)", 1100, 0),
                ("(branch _ _)", 11000, 0),
                ("(branch (ltu #_ _) _)", 10000, 0),
                ("(branch (ltu _ #_) _)", 0, 0),
            ],
        );
    }

    /// As in the compiler, see the test `operations_of_roots` of the crate `cli`.
    #[test]
    fn an_address_can_have_an_offset_of_0() {
        let accesses = function(
            &[
                (0, false, "(store32 $_ $_)"),
                (1, false, "(load32 (add $_ 4))"),
                (2, true, "(add $_ $_)"),
                (3, false, "(store32 $2 $_)"),
                (4, true, "(shl $_ 2)"),
                (5, false, "(load32 $4)"),
                (6, false, "(xor $4 $_)"),
                (7, false, "(store8 $_ $4)"),
            ],
            &[
                (0, &[0], 1),
                (1, &[1], 10),
                (2, &[2], 100),
                (3, &[3], 1000),
                (4, &[4], 10000),
                (5, &[5], 100_000),
                (6, &[6], 1_000_000),
                (7, &[7], 10_000_000),
            ],
        );
        check(
            &accesses.unwrap(),
            &[
                ("(store32 (add _ #_) _)", 1, 0),
                // Only a constant can be a missing 0.
                ("(store32 (add _ _) _)", 1100, 100),
                ("(load32 (add _ #_))", 100_010, 0),
                ("(load32 (add (shl _ #_) #_))", 110_000, 10000),
                ("(load32 (shl _ #_))", 110_000, 10000),
                // The last operand of a store is no address.
                ("(store8 (add _ #_) (shl _ _))", 10_010_000, 10000),
                ("(store8 _ (add _ #_))", 0, 0),
                ("(xor (add _ #_) _)", 0, 0),
            ],
        );
    }

    #[test]
    fn wrong_operations_are_errors() {
        for (tree, error) in [
            ("(plus $_ $_)", "unknown operation"),
            ("(add $_ $1)", "a part of it is missing"),
            ("(add $_ (shl $2 1))", "a part of it is missing"),
            ("$_", "only a value"),
        ] {
            let found = function(&[(0, false, tree)], &[]).map(drop).unwrap_err();
            assert!(found.contains(error), "{tree}: {found}");
        }
    }
}
