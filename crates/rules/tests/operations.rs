//! Checks the meanings of LLVM's special integer operations. The tests with
//! LLVM's tools compare most of them with LLVM's own code. Here are the results
//! that its documentation gives for special operands, and separate calculations
//! for the operations that LLVM has no code for.
use isa_spec::instruction_semantics::{Expr, bool_const, constant, read_register};
use rand::{RngExt, SeedableRng, rngs::StdRng};
use rules::operation::{Binary, Comparison, Meaning, OPERATIONS, Operation, Ternary, Undefined};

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

/// The matcher in `Rules.cpp` swaps the operands of an operation that commutes, so
/// this must hold for all of them. The others must have an example against it.
#[test]
fn only_these_commute() {
    let special = [0, 1, 2, 5, 31, 32, MAX, MIN, MIN + 1, ONES];
    for (name, operation, _) in OPERATIONS {
        if !matches!(operation, Operation::Binary(_) | Operation::Compare(_)) {
            assert!(!operation.commutes(), "{name}");
            continue;
        }
        let mut pairs = special.iter().flat_map(|a| special.map(|b| (*a, b)));
        let same = pairs.all(|(a, b)| result(name, &[a, b]) == result(name, &[b, a]));
        assert_eq!(operation.commutes(), same, "{name}");
    }
}

/// How many bits of the operands each bit of `expr` multiplies at most, if bits are
/// numbers modulo 2. `None` for anything that is not such a polynomial.
fn degree(expr: &Expr) -> Option<u32> {
    let is_zero = |expr: &Expr| matches!(expr, Expr::Const { value: 0, .. });
    match expr {
        Expr::Const { .. } => Some(0),
        Expr::ReadRegister { .. } => Some(1),
        Expr::Xor(a, b) => Some(degree(a)?.max(degree(b)?)),
        Expr::Extract { value, .. } => degree(value),
        Expr::ShiftLeft(value, distance) if matches!(**distance, Expr::Const { .. }) => {
            degree(value)
        }
        // With one bit as the condition, this is its product with each bit.
        Expr::Select {
            condition,
            when_true,
            when_false,
        } if is_zero(when_false) => Some(degree(condition)? + degree(when_true)?),
        // One bit, or its opposite.
        Expr::Equal(a, b) if a.expr_width() == Some(1) => Some(degree(a)?.max(degree(b)?)),
        _ => None,
    }
}

/// No solver decides this in a minute. But if a polynomial modulo 2 with at most
/// two factors in each term is 0 for every input with at most two ones, all its
/// terms are 0. So these inputs prove that both orders are always equal.
#[test]
fn carryless_products_commute() {
    let product = Operation::named("clmul").unwrap();
    let operands = [0, 1].map(|number| read_register(constant(number, 5), 32));
    let Meaning::Value(meaning) = product.meaning(&operands) else {
        panic!("it has a value");
    };
    assert_eq!(degree(&meaning), Some(2));
    let is_defined = product.is_defined(&operands, true);
    assert_eq!(is_defined, bool_const(true));
    for first in 0..64 {
        for second in 0..64 {
            let both = (1_u64 << first) | (1 << second);
            for input in [0, both] {
                let [a, b] = [input as u32, (input >> 32) as u32];
                assert_eq!(result("clmul", &[a, b]), result("clmul", &[b, a]));
            }
        }
    }
}

/// What the table in `docs/rules.md` says about an operation's place in gMIR, or
/// how that starts, for those with more than one.
fn generic_name(operation: Operation, llvm: Option<&str>) -> (String, bool) {
    let exactly = |text: String| (text, true);
    match operation {
        Operation::Binary(Binary::Add | Binary::And) => {
            (format!("`{}`. Also `G_PTR", llvm.unwrap()), false)
        }
        Operation::Unary(_) | Operation::Binary(_) | Operation::Ternary(_) => {
            exactly(format!("`{}`", llvm.unwrap()))
        }
        Operation::SignExtend(bits) => exactly(format!("`G_SEXT_INREG` with {bits} bits")),
        Operation::Compare(comparison) => {
            let predicate = match comparison {
                Comparison::Eq => "eq",
                Comparison::Ne => "ne",
                Comparison::LessUnsigned => "ult",
                Comparison::LessEqualUnsigned => "ule",
                Comparison::GreaterUnsigned => "ugt",
                Comparison::GreaterEqualUnsigned => "uge",
                Comparison::LessSigned => "slt",
                Comparison::LessEqualSigned => "sle",
                Comparison::GreaterSigned => "sgt",
                Comparison::GreaterEqualSigned => "sge",
            };
            exactly(format!("`G_ICMP` with `{predicate}`"))
        }
        Operation::Load { bits: 32, .. } => exactly("`G_LOAD` of 32 bits".into()),
        Operation::Load { bits, signed: true } => exactly(format!("`G_SEXTLOAD` of {bits} bits")),
        Operation::Load { bits, .. } => exactly(format!("`G_ZEXTLOAD` or `G_LOAD` of {bits} bits")),
        Operation::Store(bits) => exactly(format!("`G_STORE` of {bits} bits")),
        Operation::Select => ("`G_SELECT`. ".into(), false),
        Operation::Branch => ("`G_BRCOND`. ".into(), false),
        Operation::Value => ("`G_CONSTANT` for a number, ".into(), false),
        Operation::Copy => ("None. ".into(), false),
    }
}

/// The table in `docs/rules.md`, which rule writers get, has every operation once
/// and in order, with its operands and its name in LLVM. It says when something
/// is undefined, and whether that is only the result, exactly for operations
/// where this can happen. It also says which operations LLVM never makes.
#[test]
fn documentation_agrees() {
    let text = include_str!("../../../docs/rules.md");
    let (_, rest) = text.split_once("\n### Operations\n").unwrap();
    let (section, _) = rest.split_once("\n### ").unwrap();
    let rows = section.lines().filter(|line| line.starts_with("| `"));
    let rows: Vec<Vec<&str>> = rows
        .map(|row| row.split('|').map(str::trim).collect())
        .collect();
    for (row, (name, operation, llvm)) in rows.iter().zip(OPERATIONS) {
        let ["", pattern, generic, result, undefined, ""] = row[..] else {
            panic!("{name}: a row has another number of cells: {row:?}");
        };
        let operands = match operation {
            Operation::Select => "$c $a $b",
            Operation::Branch => "$c @l",
            Operation::Ternary(Ternary::ExtractUnsigned | Ternary::ExtractSigned) => "$a $l $w",
            _ => &"$a $b $c"[..3 * operation.operands() - 1],
        };
        let expected = match operation {
            // Agents do not see LLVM's names, so this column has both kinds of values.
            Operation::Value => "`(value #c)`, `(value @s)`".into(),
            _ => format!("`({name} {operands})`"),
        };
        assert_eq!(pattern, expected);
        let (expected, is_all) = generic_name(operation, llvm);
        assert!(generic.starts_with(&expected), "{name}: {generic}");
        assert!(!is_all || generic == expected, "{name}: {generic}");
        assert!(!result.is_empty(), "{name}");
        let is_unused = result.contains("LLVM never makes this operation");
        assert_eq!(is_unused, !operation.is_made_by_llvm(), "{name}");

        let any = vec![constant(0, 32); operation.operands()];
        let start = match operation.definedness(&any, true) {
            None => "",
            Some((_, Undefined::Result)) => "Result, ",
            Some((_, Undefined::Behavior)) => "Behavior, ",
        };
        assert!(undefined.starts_with(start), "{name}: {undefined}");
        assert_eq!(undefined.is_empty(), start.is_empty(), "{name}");
        // Only alignment depends on the machine.
        let is_lenient = operation.definedness(&any, false).is_none();
        let says_so = undefined.ends_with("if the ISA has `strict_alignment`");
        assert_eq!(is_lenient && !start.is_empty(), says_so, "{name}");
    }
    assert_eq!(rows.len(), OPERATIONS.len());
}
