//! Checks the meanings of LLVM's special integer operations. The tests with
//! LLVM's tools compare most of them with LLVM's own code. Here are the results
//! that its documentation gives for special operands, and separate calculations
//! for the operations that LLVM has no code for.
use rand::{RngExt, SeedableRng, rngs::StdRng};
use rules::operation::{OPERATIONS, Operation};

const MIN: u32 = 1 << 31;
const MAX: u32 = MIN - 1;
/// -1 as a signed number.
const ONES: u32 = u32::MAX;

/// The result of the operation, if it is defined.
fn result(name: &str, operands: &[u32]) -> Option<u32> {
    let operation = Operation::named(name).expect("is an operation");
    assert_eq!(operation.operands(), operands.len(), "{name}");
    operation.calculate(operands).unwrap()
}

#[test]
fn special_operands() {
    let cases: &[(&str, &[u32], Option<u32>)] = &[
        // Distances count modulo 32.
        ("rotl", &[0x8000_0001, 0], Some(0x8000_0001)),
        ("rotl", &[0x8000_0001, 1], Some(3)),
        ("rotl", &[0x8000_0001, 32], Some(0x8000_0001)),
        ("rotl", &[0x8000_0001, 33], Some(3)),
        ("rotl", &[0x8000_0001, ONES], Some(0xc000_0000)),
        ("rotr", &[0x8000_0001, 0], Some(0x8000_0001)),
        ("rotr", &[0x8000_0001, 1], Some(0xc000_0000)),
        ("rotr", &[0x8000_0001, 32], Some(0x8000_0001)),
        ("rotr", &[0x8000_0001, 33], Some(0xc000_0000)),
        ("rotr", &[0x8000_0001, ONES], Some(3)),
        ("fshl", &[1, MIN, 0], Some(1)),
        ("fshl", &[1, MIN, 1], Some(3)),
        ("fshl", &[1, MIN, 31], Some(0xc000_0000)),
        ("fshl", &[1, MIN, 32], Some(1)),
        ("fshl", &[1, MIN, 33], Some(3)),
        ("fshr", &[1, MIN, 0], Some(MIN)),
        ("fshr", &[1, MIN, 1], Some(0xc000_0000)),
        ("fshr", &[1, MIN, 31], Some(3)),
        ("fshr", &[1, MIN, 32], Some(MIN)),
        ("fshr", &[1, MIN, 33], Some(0xc000_0000)),
        ("mins", &[ONES, 0], Some(ONES)),
        ("maxs", &[ONES, 0], Some(0)),
        ("minu", &[ONES, 0], Some(0)),
        ("maxu", &[ONES, 0], Some(ONES)),
        ("abs", &[MIN], Some(MIN)),
        ("abs", &[MIN + 1], Some(MAX)),
        ("abs", &[ONES], Some(1)),
        // The difference has 33 bits.
        ("abds", &[MIN, MAX], Some(ONES)),
        ("abds", &[1, ONES], Some(2)),
        ("abdu", &[1, ONES], Some(ONES - 1)),
        ("avgflooru", &[ONES, ONES], Some(ONES)),
        ("avgflooru", &[ONES, 0], Some(MAX)),
        ("avgceilu", &[ONES, ONES], Some(ONES)),
        ("avgceilu", &[ONES, 0], Some(MIN)),
        ("avgfloors", &[ONES, 0], Some(ONES)),
        ("avgfloors", &[MIN, MIN], Some(MIN)),
        ("avgfloors", &[MIN, MAX], Some(ONES)),
        ("avgceils", &[ONES, 0], Some(0)),
        ("avgceils", &[MAX, MAX], Some(MAX)),
        ("avgceils", &[MIN, MAX], Some(0)),
        ("addsatu", &[ONES, 1], Some(ONES)),
        ("addsats", &[MAX, 1], Some(MAX)),
        ("addsats", &[MIN, ONES], Some(MIN)),
        ("addsats", &[MIN, MAX], Some(ONES)),
        ("subsatu", &[0, 1], Some(0)),
        ("subsats", &[MIN, 1], Some(MIN)),
        ("subsats", &[0, MIN], Some(MAX)),
        ("shlsatu", &[1, 31], Some(MIN)),
        ("shlsatu", &[2, 31], Some(ONES)),
        ("shlsatu", &[0, 32], None),
        ("shlsats", &[1, 30], Some(1 << 30)),
        ("shlsats", &[1, 31], Some(MAX)),
        ("shlsats", &[ONES, 31], Some(MIN)),
        ("shlsats", &[ONES - 1, 31], Some(MIN)),
        ("shlsats", &[0, 32], None),
        ("ctlz", &[0], Some(32)),
        ("ctlz", &[1], Some(31)),
        ("ctlz", &[MIN], Some(0)),
        ("cttz", &[0], Some(32)),
        ("cttz", &[1], Some(0)),
        ("cttz", &[MIN], Some(31)),
        ("ctlznz", &[0], None),
        ("ctlznz", &[1], Some(31)),
        ("cttznz", &[0], None),
        ("cttznz", &[MIN], Some(31)),
        ("ctls", &[0], Some(31)),
        ("ctls", &[ONES], Some(31)),
        ("ctls", &[MIN], Some(0)),
        ("ctls", &[1], Some(30)),
        ("ctpop", &[0], Some(0)),
        ("ctpop", &[ONES], Some(32)),
        ("bswap", &[0x0102_0304], Some(0x0403_0201)),
        ("bitreverse", &[0x8000_0002], Some(0x4000_0001)),
        ("cmps", &[ONES, 0], Some(ONES)),
        ("cmps", &[0, 0], Some(0)),
        ("cmps", &[0, ONES], Some(1)),
        ("cmpu", &[ONES, 0], Some(1)),
        ("cmpu", &[MIN, MIN], Some(0)),
        ("cmpu", &[0, ONES], Some(ONES)),
        ("clmul", &[3, 3], Some(5)),
        ("clmul", &[ONES, MIN], Some(MIN)),
        ("bfxu", &[0x80, 7, 1], Some(1)),
        ("bfxs", &[0x80, 7, 1], Some(ONES)),
        ("bfxu", &[ONES, 0, 32], Some(ONES)),
        ("bfxs", &[MIN, 31, 1], Some(ONES)),
        ("bfxs", &[MIN, 31, 2], None),
        ("bfxu", &[MIN, 0, 0], None),
        ("bfxu", &[MIN, 32, 1], None),
        ("bfxu", &[MIN, ONES, 2], None),
    ];
    for (name, operands, expected) in cases {
        assert_eq!(result(name, operands), *expected, "{name} {operands:x?}");
    }
}

/// LLVM has no code for these, so the only comparison is this one.
fn separately(name: &str, a: u32, b: u32, c: u32) -> Option<u32> {
    let (sa, sb) = (i64::from(a as i32), i64::from(b as i32));
    let (ua, ub) = (i64::from(a), i64::from(b));
    // Euclidean division by 2 rounds down.
    let average = |sum: i64| Some(sum.div_euclid(2) as u32);
    let part = || {
        let end = b.checked_add(c).filter(|end| *end <= 32 && c > 0)?;
        let bits = (b..end).map(|bit| a >> bit & 1);
        Some(bits.rev().fold(0, |part, bit| part << 1 | bit))
    };
    match name {
        "avgflooru" => average(ua + ub),
        "avgceilu" => average(ua + ub + 1),
        "avgfloors" => average(sa + sb),
        "avgceils" => average(sa + sb + 1),
        "clmul" => Some((0..32).fold(0, |product, bit| {
            product ^ (b >> bit & 1) * a.wrapping_shl(bit)
        })),
        "bfxu" => part(),
        // The highest bit of the part counts as negative.
        "bfxs" => part().map(|part| {
            let sign = part >> (c - 1);
            part.wrapping_sub((u64::from(sign) << c) as u32)
        }),
        _ => unreachable!("{name}"),
    }
}

#[test]
fn operations_without_code_in_llvm() {
    let special = [
        0,
        1,
        2,
        3,
        7,
        16,
        31,
        32,
        33,
        MAX,
        MIN,
        MIN + 1,
        ONES - 1,
        ONES,
    ];
    let mut rng = StdRng::seed_from_u64(5);
    let mut triples = vec![];
    for a in special {
        for b in special {
            triples.extend(special.map(|c| [a, b, c]));
        }
    }
    for _ in 0..5000 {
        triples.push([rng.random(), rng.random(), rng.random()]);
        // Parts of a number that exist.
        triples.push([
            rng.random(),
            rng.random_range(0..32),
            rng.random_range(0..33),
        ]);
    }
    let names = [
        "avgflooru",
        "avgceilu",
        "avgfloors",
        "avgceils",
        "clmul",
        "bfxu",
        "bfxs",
    ];
    for name in names {
        let count = Operation::named(name).expect("is an operation").operands();
        for [a, b, c] in &triples {
            let found = result(name, &[*a, *b, *c][..count]);
            assert_eq!(
                found,
                separately(name, *a, *b, *c),
                "{name} {a:x} {b:x} {c:x}"
            );
        }
    }
}

/// The table in `docs/rules.md`, which rule writers get, has every operation once
/// and in order, with the same operands and the same name in LLVM. It says
/// "undefined" exactly for operations whose result can be undefined.
#[test]
fn documentation_agrees() {
    let text = include_str!("../../../docs/rules.md");
    let (_, rest) = text.split_once("\n### Operations\n").unwrap();
    let (section, _) = rest.split_once("\n### ").unwrap();
    let rows = section.lines().filter(|line| line.starts_with("| `"));
    let rows: Vec<Vec<&str>> = rows
        .map(|row| row.split('|').map(str::trim).collect())
        .collect();
    let names = |cell: &str| -> Vec<String> {
        let quoted = cell.split('`').skip(1).step_by(2);
        let generic = quoted.filter(|name| name.starts_with("G_"));
        generic.map(str::to_string).collect()
    };
    let singles: Vec<_> = OPERATIONS.iter().filter_map(|(_, _, llvm)| *llvm).collect();
    for (row, (name, operation, llvm)) in rows.iter().zip(OPERATIONS) {
        let ["", pattern, generic, result, undefined, ""] = row[..] else {
            panic!("{name}: a row has another number of cells: {row:?}");
        };
        let pattern = pattern.trim_matches(['`', '(', ')']);
        let words: Vec<_> = pattern.split(' ').collect();
        assert_eq!(words[0], name);
        assert_eq!(words.len() - 1, operation.operands(), "{name}");
        assert!(!result.is_empty(), "{name}");
        let generic_names = names(generic);
        match llvm {
            // Only `add` and `and` stand for more than one.
            Some(llvm) => {
                let expected = format!("`{llvm}`");
                let has_others = matches!(name, "add" | "and");
                assert!(generic.starts_with(&expected), "{name}: {generic}");
                assert_eq!(generic == expected, !has_others, "{name}: {generic}");
            }
            // The text says what it corresponds to.
            None => {
                let is_single = generic_names
                    .iter()
                    .any(|name| singles.contains(&name.as_str()));
                assert!(!generic.is_empty() && !is_single, "{name}: {generic}");
            }
        }

        let special = [0, 1, 2, 3, 31, 32, 33, MAX, MIN, ONES];
        let operands = special.iter().flat_map(|a| {
            let pairs = special.iter().flat_map(|b| special.map(|c| (*b, c)));
            pairs.map(|(b, c)| [*a, b, c])
        });
        let can_be_undefined = match name {
            "load16u" | "load16s" | "load32" | "store16" | "store32" => true,
            "load8u" | "load8s" | "store8" | "branch" => false,
            _ => operands.into_iter().any(|all| {
                operation
                    .calculate(&all[..operation.operands()])
                    .unwrap()
                    .is_none()
            }),
        };
        assert_eq!(!undefined.is_empty(), can_be_undefined, "{name}");
    }
    assert_eq!(rows.len(), OPERATIONS.len());
}
