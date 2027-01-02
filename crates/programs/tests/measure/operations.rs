//! The operations of the program behind the marks. Here they are written by hand. Those of the
//! generated compiler are tested in crates/cli/tests/mc/marks.rs.
use std::collections::{BTreeMap, BTreeSet};

use programs::measure::{Function, Operation, Ran, Share, marks, operations, share};

use super::time::{CODE, TEXT, recording, squares, time_of, with_symbols};

/// The file with these symbols, at these distances from the start of its code.
fn with(symbols: &[(u32, &str)]) -> Vec<u8> {
    let symbols = symbols.iter().map(|(at, name)| (CODE + at, TEXT, *name));
    with_symbols(squares(), &symbols.collect::<Vec<_>>())
}

/// The cycles of each instruction of [`squares`] are in `each_mark_gets_the_cycles_of_its_instructions`.
#[test]
fn an_instruction_counts_once_for_several_operations() {
    let symbols = [
        (0, "$operation:0:many:(shl $_ 2)"),
        (0, "$operation:1:one:(mul $0 $0)"),
        (0, "$operation:2:one:(add $1 $0)"),
        (0, "$covers:0:0"),
        (0, "$covers:1:0,1"),
        (0, "$covers:2:2"),
        // It only copies.
        (0, "$covers:3:"),
        (0, "$rule:constant@0"),
        (4, "$rule:add@1"),
        (8, "$rule:mul@1"),
        (12, "$rule:branch@2"),
        (16, "$rule:constant@3"),
        (24, "$operation:0:one:(sub $_ $_)"),
        (24, "$covers:0:0"),
        (24, "$rule:never@0"),
    ];
    let time = time_of(&with(&symbols), recording()).unwrap();
    // The function where nothing ran is missing.
    assert!(time.functions.keys().eq(&[CODE]));
    let ran = &time.functions[&CODE];
    let all = |numbers: &[u32]| BTreeSet::from_iter(numbers.iter().copied());
    let roots = [
        (0, (all(&[0]), 1)),
        (1, (all(&[0, 1]), 3 + 9)),
        (2, (all(&[2]), 7)),
        (3, (all(&[]), 1)),
    ];
    assert_eq!(ran.roots, BTreeMap::from(roots));
    for (operations, cycles) in [
        (&[][..], 0),
        (&[0], 1 + 12),
        (&[1], 12),
        (&[0, 1], 1 + 12),
        (&[2], 7),
        (&[0, 1, 2], 1 + 12 + 7),
    ] {
        assert_eq!(ran.cycles(&all(operations)), cycles, "{operations:?}");
    }

    // A wrong form is an error here too, and not a part that is missing.
    let wrong = with(&[(0, "$operation:0:some:(shl $_ 2)")]);
    let error = time_of(&wrong, recording()).unwrap_err();
    assert!(error.contains("is wrong"), "{error}");
}

/// The cycles of the same operation in three programs. Two of them are one group.
#[test]
fn each_group_has_the_same_weight() {
    let program = |cycles| Ran {
        operations: BTreeMap::new(),
        roots: [(0, (BTreeSet::from([0]), cycles))].into(),
    };
    let groups = [vec![program(20), program(40)], vec![program(0)]];
    let part = |ran: &Ran| ran.cycles(&BTreeSet::from([0])) as f64 / 100.0;
    let Share { of_cycles, groups } = share(&groups, part);
    assert!((of_cycles - 0.15).abs() < 1e-9 && groups == 1);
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
