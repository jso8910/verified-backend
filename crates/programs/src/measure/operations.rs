//! Which operations of the program each instruction calculates.
//!
//! With its option for marks, the generated compiler writes these local symbols at the start of
//! each function. Every function has numbers of its own:
//!
//! - `$operation:NUMBER:USES:TREE`: an operation just before instructions are chosen. `USES` is
//!   `many` if its result is needed at more than one place, and otherwise `one`. `TREE` is
//!   written like the pattern of a rule, as the compiler compares it with rules, such as
//!   `(add $3 (shl $_ 2))`. `$3` is the result of operation 3, a number is a constant, and `$_`
//!   is any other value. `@_` is where a branch goes. An operation inside the tree belongs to
//!   this number.
//! - `$covers:ROOT:NUMBERS`: the operations that the instructions of this root calculate, in
//!   ascending order, such as `3,7`. These instructions have the number in their marks.
use std::collections::{BTreeMap, BTreeSet};

use super::time::{in_code, placed};

const PREFIX: &str = "$operation:";
const PREFIX_OF_COVERED: &str = "$covers:";

/// An operation of the program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Operation {
    pub tree: String,
    /// Whether the result is needed at more than one place, also twice by one operation.
    pub is_shared: bool,
}

/// The operations of one function, by their numbers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Function {
    pub operations: BTreeMap<u32, Operation>,
    /// For each root, the operations that its instructions calculate. An operation can have
    /// several roots, or none if nothing needed it in the end. A root covers nothing if it only
    /// copies a result.
    pub covered: BTreeMap<u32, BTreeSet<u32>>,
    /// The root of each instruction that has one, by the address of the instruction.
    pub roots: BTreeMap<u32, u32>,
}

/// What ran of one function.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ran {
    /// All of the function, because those that ran can need others.
    pub operations: BTreeMap<u32, Operation>,
    /// For each root whose instructions ran, the operations that they calculate, and the cycles
    /// of all of them together.
    pub roots: BTreeMap<u32, (BTreeSet<u32>, u64)>,
}

impl Function {
    /// `cycles` gives those of the instruction at an address. None if nothing with a root took
    /// any.
    pub fn ran(self, cycles: impl Fn(u32) -> u64) -> Option<Ran> {
        let mut sums: BTreeMap<u32, u64> = BTreeMap::new();
        for (address, root) in self.roots {
            *sums.entry(root).or_default() += cycles(address);
        }
        let mut covered = self.covered;
        let roots = sums.into_iter().filter(|(_, cycles)| *cycles > 0);
        let roots = roots.filter_map(|(root, cycles)| {
            let covered = covered.remove(&root)?;
            Some((root, (covered, cycles)))
        });
        let roots: BTreeMap<_, _> = roots.collect();
        (!roots.is_empty()).then_some(Ran {
            operations: self.operations,
            roots,
        })
    }
}

impl Ran {
    /// The cycles of the instructions that calculate at least one of these operations. Each
    /// instruction counts once, also if it calculates several of them.
    pub fn cycles(&self, operations: &BTreeSet<u32>) -> u64 {
        let roots = self.roots.values();
        let roots = roots.filter(|(covered, _)| !covered.is_disjoint(operations));
        roots.map(|(_, cycles)| cycles).sum()
    }
}

/// A number as the compiler writes it, in only one way.
pub(super) fn number(text: &str) -> Option<u32> {
    let number = text.parse::<u32>().ok()?;
    (number.to_string() == text).then_some(number)
}

/// The functions of a linked program by the addresses where they start, so two with the same
/// name are different. Those without an operation are missing.
///
/// Fails if a symbol has another form, if a number is there twice in one function, or if a root
/// or operation is missing.
pub fn operations(file: &[u8]) -> Result<BTreeMap<u32, Function>, String> {
    let mut functions: BTreeMap<u32, Function> = BTreeMap::new();
    for (address, text) in in_code(file, PREFIX)? {
        let wrong = || format!("the operation {text:?} at {address:#x} is wrong");
        let mut parts = text.splitn(3, ':');
        let found = parts.next().and_then(number);
        let is_shared = match parts.next() {
            Some("one") => false,
            Some("many") => true,
            _ => return Err(wrong()),
        };
        let tree = parts.next().filter(|tree| tree.starts_with('('));
        let (found, tree) = found.zip(tree).ok_or_else(wrong)?;
        let operation = Operation {
            tree: tree.to_owned(),
            is_shared,
        };
        let function = functions.entry(address).or_default();
        if function.operations.insert(found, operation).is_some() {
            return Err(twice("operation", found, address));
        }
    }
    for (address, text) in in_code(file, PREFIX_OF_COVERED)? {
        let wrong = || format!("the root {text:?} at {address:#x} is wrong");
        let (root, covered) = text.split_once(':').ok_or_else(wrong)?;
        let root = number(root).ok_or_else(wrong)?;
        let covered = covered.split(',').filter(|_| !covered.is_empty());
        let covered: Option<BTreeSet<u32>> = covered.map(number).collect();
        let covered = covered.ok_or_else(wrong)?;
        let function = functions.entry(address).or_default();
        if !covered.iter().all(|n| function.operations.contains_key(n)) {
            return Err(wrong());
        }
        if function.covered.insert(root, covered).is_some() {
            return Err(twice("root", root, address));
        }
    }
    for (address, (mark, root)) in placed(file)? {
        let Some(root) = root else { continue };
        let function = functions.range_mut(..=address).next_back();
        let function = function.map(|(_, function)| function);
        let function = function.filter(|function| function.covered.contains_key(&root));
        let function = function.ok_or_else(|| {
            format!("the mark {mark} at {address:#x} has the root {root}, which is not there")
        })?;
        function.roots.insert(address, root);
    }
    Ok(functions)
}

fn twice(what: &str, number: u32, address: u32) -> String {
    format!("the {what} {number} is twice in the function at {address:#x}")
}
