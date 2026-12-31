//! What both sides of a `combine` rule cost.
use rules::{
    compiler::{Compiler, NoCosts, Sides},
    cost::Cost,
};

use super::*;

/// The multiplication costs 4, and shifts by 4 or more cost 9.
const COSTS: [(&str, u16); 2] = [("AND", 4), ("SRLI", 9)];
const SHORT_SHIFT: &str = "select short\n(shl $a #c)\nif c >= 0 && c < 4\n\
                           SLLI rd=$dst ra=$a shamt=c\n\n";
const LONG_SHIFT: &str = "select long\n(shl $a #c)\nif c < 0 || c >= 4\n\
                          SRLI rd=$dst ra=$a shamt=c & 31\n\n";

/// Calls the test with the costs of the only `combine` rule in this text.
fn with_sides(text: &str, test: impl FnOnce(&Compiler, Result<Vec<Sides>, NoCosts>)) {
    with(&COSTS, text, |model, rules| {
        let (rules, combines) = rules.clone().split_combines();
        let compiler = Compiler::new(model, &rules).unwrap();
        let [combine] = &combines[..] else {
            panic!("{text}");
        };
        test(&compiler, compiler.compare_sides(combine));
    });
}

/// The cycles before and after, for each case.
fn cycles_of(sides: Result<Vec<Sides>, NoCosts>) -> Vec<(Option<u32>, Option<u32>)> {
    let cycles = |cost: Option<Cost>| cost.map(|cost| cost.cycles);
    let sides = sides.unwrap().into_iter();
    let mut found: Vec<_> = sides
        .map(|side| (cycles(side.before), cycles(side.after)))
        .collect();
    found.sort();
    found
}

/// The right side has more cases than the left one, and is worse in one of them.
#[test]
fn both_sides_are_compared_for_each_constant() {
    let combine = "combine shift\n(mul $a #c)\n(shl $a #c)\n\n";
    let rules = [
        PRODUCT,
        CONSTANT,
        SHORT_SHIFT,
        LONG_SHIFT,
        combine,
        &probes(),
    ]
    .concat();
    with_sides(&rules, |compiler, sides| {
        let sides = sides.unwrap();
        for (place, value) in PROBED.into_iter().enumerate() {
            let is_used = vec![true; compiler.rules().count()];
            let probe = [literal(place as i64), Tree::unknown(0)];
            let probe = Rc::new(Tree::operation(SRA, probe));
            let has_value = |side: &&Sides| {
                let path = side.path.clone();
                let probed = compiler.costs(&is_used, &probe, &[], None, path);
                probed.unwrap().iter().any(|case| case.cost.is_some())
            };
            let found: Vec<_> = sides.iter().filter(has_value).cloned().collect();
            assert_eq!(found.len(), 1, "{value}");
            let is_short = (0..4).contains(&value);
            assert_eq!(found[0].is_cheaper(), Some(is_short), "{value}");
            let after = if is_short { 1 } else { 9 };
            assert_eq!(cycles_of(Ok(found)), [(Some(5), Some(after))], "{value}");
        }
    });
}

/// Constants that the rule excludes do not count.
#[test]
fn only_the_constants_of_a_rule_count() {
    let rules = |condition: &str| {
        let combine = format!("combine shift\n(mul $a #c)\nif {condition}\n(shl $a #c)\n\n");
        [PRODUCT, CONSTANT, SHORT_SHIFT, LONG_SHIFT, &combine].concat()
    };
    for (condition, expected) in [
        ("c > 0 && c < 4", vec![(Some(5), Some(1))]),
        ("c > 3 && c < 32", vec![(Some(5), Some(9))]),
        (
            "c > 2 && c < 6",
            vec![(Some(5), Some(1)), (Some(5), Some(9))],
        ),
        ("c < 0 && c > 0", vec![]),
    ] {
        with_sides(&rules(condition), |_, sides| {
            assert_eq!(cycles_of(sides), expected, "{condition}");
        });
    }
}

/// Nothing to compare is not the same as cheaper, or not cheaper.
#[test]
fn a_side_that_no_rule_can_write_has_no_cost() {
    let combine = "combine turned\n(mul $a $b)\n(sub $b $a)\n\n";
    for (rules, expected) in [
        (PRODUCT, (Some(4), None)),
        (SUBTRACTION, (None, Some(1))),
        (ADDITION, (None, None)),
    ] {
        with_sides(&[rules, combine].concat(), |_, sides| {
            assert_eq!(sides.as_ref().unwrap()[0].is_cheaper(), None, "{rules}");
            assert_eq!(cycles_of(sides), [expected], "{rules}");
        });
    }
}

/// A side can be an operand, a number or a branch.
#[test]
fn every_kind_of_side_has_a_cost() {
    let branch = "combine turned\n(branch (geu $a $b) @l)\n(branch (ltu $b $a) @l)\n\n";
    for (rules, expected) in [
        ([PRODUCT, "combine one\n(mul $a $a)\n$a\n\n"], (4, 0)),
        (
            [
                &[SUBTRACTION, CONSTANT].concat(),
                "combine zero\n(sub $a $a)\n0\n\n",
            ],
            (1, 1),
        ),
        ([&[BRANCH, BRANCH_GREATER].concat(), branch], (1, 1)),
    ] {
        with_sides(&rules.concat(), |_, sides| {
            let (before, after) = expected;
            assert_eq!(cycles_of(sides), [(Some(before), Some(after))], "{rules:?}");
        });
    }
}

/// A search that ends at its limit, for each side.
#[test]
fn an_undecided_side_is_no_answer() {
    let endless = "(mul $a 0x40000000)";
    for (pattern, replacement) in [(endless, "(shl $a $b)"), ("(shl $a $a)", endless)] {
        let replacement = replacement.replace("$b", "$a");
        let combine = format!("combine far\n{pattern}\n{replacement}\n\n");
        let shift = "select shift\n(shl $a $b)\nOR rd=$dst ra=$a rb=$b\n\n";
        let dear = QUARTER.replace("XOR rd=$dst ra=$a rb=$a", "SRLI rd=$dst ra=$a shamt=1");
        with_sides(&[&dear, ADDITION, shift, &combine].concat(), |_, sides| {
            assert!(matches!(sides, Err(NoCosts::Undecided(_))), "{sides:?}");
        });
    }
}

/// Cycles, then bytes, and nothing else.
#[test]
fn a_step_is_cheaper_by_its_cycles_and_then_its_bytes() {
    let cost = |[cycles, registers, bytes, flags]: [u32; 4]| Cost {
        cycles,
        registers,
        bytes,
        flags,
    };
    let before = cost([4, 4, 4, 4]);
    for (after, is_cheaper) in [
        ([3, 9, 9, 9], true),
        ([4, 9, 3, 9], true),
        ([4, 0, 4, 4], false),
        ([4, 4, 4, 0], false),
        ([4, 4, 4, 4], false),
        ([4, 0, 5, 0], false),
        ([5, 0, 0, 0], false),
    ] {
        assert_eq!(cost(after).is_cheaper_step(before), is_cheaper, "{after:?}");
    }
}

/// Only a `combine` rule has two sides, so nothing else gets an answer.
#[test]
fn other_rules_have_no_sides() {
    with(&COSTS, PRODUCT, |model, rules| {
        let compiler = Compiler::new(model, rules).unwrap();
        let answer = compiler.compare_sides(&rules.rules[0]);
        assert!(matches!(answer, Err(NoCosts::Failed(_))));
    });
}
