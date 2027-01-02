//! The operations of the program behind the marks. Here they are written by hand. Those of the
//! generated compiler are tested in crates/cli/tests/mc/marks.rs.
use std::collections::{BTreeMap, BTreeSet};

use programs::measure::{Function, Operation, marks, operations};

use super::time::{CODE, TEXT, squares, with_symbols};

/// The file with these symbols, at these distances from the start of its code.
fn with(symbols: &[(u32, &str)]) -> Vec<u8> {
    let symbols = symbols.iter().map(|(at, name)| (CODE + at, TEXT, *name));
    with_symbols(squares(), &symbols.collect::<Vec<_>>())
}

/// Two functions have the same numbers, as for the same `static` function in two files.
#[test]
fn each_function_has_its_own_operations() {
    let symbols = [
        (0, "$operation:0:many:(shl $_ 2)"),
        (0, "$operation:3:one:(add $0 $_)"),
        (0, "$covers:0:0"),
        (0, "$covers:3:0,3"),
        (0, "$covers:4:"),
        (0, "$rule:add:copy@3"),
        (4, "$rule:shl@0"),
        (8, "$operation:3:one:(mul $_ $_)"),
        (8, "$covers:3:3"),
        (12, "$rule:mul@3"),
        (16, "$rule:add:copy"),
    ];
    let file = with(&symbols);
    let operation = |tree: &str, is_shared| Operation {
        tree: tree.into(),
        is_shared,
    };
    let first = Function {
        operations: [
            (0, operation("(shl $_ 2)", true)),
            (3, operation("(add $0 $_)", false)),
        ]
        .into(),
        covered: [
            (0, BTreeSet::from([0])),
            (3, BTreeSet::from([0, 3])),
            (4, BTreeSet::new()),
        ]
        .into(),
        roots: [(CODE, 3), (CODE + 4, 0)].into(),
    };
    let second = Function {
        operations: [(3, operation("(mul $_ $_)", false))].into(),
        covered: [(3, BTreeSet::from([3]))].into(),
        roots: [(CODE + 12, 3)].into(),
    };
    let expected = BTreeMap::from([(CODE, first), (CODE + 8, second)]);
    assert_eq!(operations(&file), Ok(expected));

    // A mark is the same with and without a root.
    let marks = marks(&file).unwrap();
    assert_eq!(marks[&CODE], marks[&(CODE + 16)]);
}

#[test]
fn wrong_operations_are_errors() {
    let (operation, root) = ("$operation:0:one:(shl $_ 2)", "$covers:0:0");
    for (symbols, error) in [
        (vec!["$operation:0:(shl $_ 2)"], "is wrong"),
        (vec!["$operation:00:one:(shl $_ 2)"], "is wrong"),
        (vec!["$operation:0:one:"], "is wrong"),
        (vec![operation, operation], "the operation 0 is twice"),
        (vec![operation, root, root], "the root 0 is twice"),
        (vec![operation, "$covers:0"], "is wrong"),
        (vec![operation, "$covers:0:0,"], "is wrong"),
        (vec![operation, "$covers:0:1"], "is wrong"),
        (vec![operation, "$rule:shl@0"], "which is not there"),
        (vec![operation, root, "$rule:shl@"], "has a wrong number"),
        (vec![operation, root, "$rule:shl@-1"], "has a wrong number"),
        (vec![operation, root, "$rule:shl@0@0"], "has more than"),
    ] {
        let symbols: Vec<_> = symbols.into_iter().map(|name| (0, name)).collect();
        let found = operations(&with(&symbols)).unwrap_err();
        assert!(found.contains(error), "{symbols:?}: {found}");
    }
}
