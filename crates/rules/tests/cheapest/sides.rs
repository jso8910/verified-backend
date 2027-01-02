//! What both sides of a `combine` rule cost, and a selection rule beside the others.
use rules::{
    compiler::{Compiler, NoCosts, NotCompared, Side, Sides},
    cost::Cost,
    stack_pointer::StackPointer,
};

use super::*;

/// The multiplication costs 4, and shifts by 4 or more cost 9.
const COSTS: [(&str, u16); 2] = [("AND", 4), ("SRLI", 9)];
const SHORT_SHIFT: &str = "select short\n(shl $a #c)\nif c >= 0 && c < 4\n\
                           SLLI rd=$dst ra=$a shamt=c\n\n";
const SHIFTED: &str = "SRLI rd=$t ra=$a shamt=0";
const LONG_SHIFT: &str = "select long\n(shl $a #c)\nif c < 0 || c >= 4\n\
                          SRLI rd=$dst ra=$a shamt=c & 31\n\n";

/// Calls the test with the costs of the only `combine` rule in this text.
fn with_sides(text: &str, test: impl FnOnce(&Compiler, Result<Vec<Sides>, NotCompared>)) {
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
fn cycles_of(sides: Result<Vec<Sides>, NotCompared>) -> Vec<(Option<u32>, Option<u32>)> {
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
    for (pattern, replacement, wanted) in [
        (endless, "(shl $a $b)", Side::Before),
        ("(shl $a $a)", endless, Side::After),
    ] {
        let replacement = replacement.replace("$b", "$a");
        let combine = format!("combine far\n{pattern}\n{replacement}\n\n");
        let shift = "select shift\n(shl $a $b)\nOR rd=$dst ra=$a rb=$b\n\n";
        let dear = QUARTER.replace("XOR rd=$dst ra=$a rb=$a", "SRLI rd=$dst ra=$a shamt=1");
        with_sides(&[&dear, ADDITION, shift, &combine].concat(), |_, sides| {
            let NotCompared { side, why } = sides.unwrap_err();
            assert_eq!(side, Some(wanted));
            assert!(matches!(why, NoCosts::Undecided(_)), "{why:?}");
        });
    }
}

/// Cycles, then bytes, and nothing else.
#[test]
fn a_step_is_cheaper_by_its_cycles_and_then_its_bytes() {
    let cost = |[cycles, overwritten, registers, bytes, flags]: [u32; 5]| Cost {
        cycles,
        overwritten,
        registers,
        bytes,
        flags,
    };
    let before = cost([4; 5]);
    for (after, is_cheaper) in [
        ([3, 9, 9, 9, 9], true),
        ([4, 9, 9, 3, 9], true),
        ([4, 0, 4, 4, 4], false),
        ([4, 4, 0, 4, 4], false),
        ([4, 4, 4, 4, 0], false),
        ([4, 4, 4, 4, 4], false),
        ([4, 0, 0, 5, 0], false),
        ([5, 0, 0, 0, 0], false),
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
        let NotCompared { side: None, why } = answer.unwrap_err() else {
            panic!("neither side is the problem");
        };
        assert!(matches!(why, NoCosts::Failed(_)));
    });
}

/// A selection rule is never compared with itself.
#[test]
fn a_selection_rule_is_compared_with_the_others() {
    // Two instructions for what two smaller rules do, and one of them with fewer cycles.
    let slow = "select slow\n(add $a (shl $b #c))\nif c >= 0 && c < 32\n\
                AND rd=$t ra=$b rb=$b\nADD rd=$dst ra=$a rb=$t\n\n";
    // The cases of each comparison (Q650).
    type Wanted<'w> = &'w [&'w [(Option<u32>, u32, bool)]];
    let compared = |rules: &[&str], name: &str, wanted: Wanted| {
        with(&COSTS, &rules.concat(), |model, rules| {
            let compiler = Compiler::new(model, rules).unwrap();
            let cycles = |cost: Cost| cost.cycles;
            let found = compiler.compare_selection(name).into_iter().map(|sides| {
                let sides = sides.unwrap().into_iter().map(|side| {
                    let after = side.after.map(cycles).unwrap();
                    (side.before.map(cycles), after, side.is_dearer())
                });
                let mut sides: Vec<_> = sides.collect();
                sides.sort();
                sides
            });
            assert_eq!(found.collect::<Vec<_>>(), wanted, "{name}");
        });
    };
    // If all rules can be used wherever it can, there is only one.
    let sides = |rules: &[&str], name: &str, wanted: &[_]| compared(rules, name, &[wanted]);
    sides(
        &[slow, ADDITION, SHORT_SHIFT],
        "slow",
        &[(None, 5, false), (Some(2), 5, true)],
    );
    sides(
        &[slow, ADDITION, SHORT_SHIFT, LONG_SHIFT],
        "slow",
        &[(Some(2), 5, true), (Some(10), 5, false)],
    );
    sides(&[slow, ADDITION], "slow", &[(None, 5, false)]);
    // The same cost is not more.
    let again = ADDITION.replace("select add", "select again");
    sides(&[ADDITION, &again], "again", &[(Some(1), 1, false)]);
    // Only the bytes and the registers differ.
    let long = "select long\n(add $a $b)\nXOR rd=$t ra=$a rb=$a\nADD rd=$dst ra=$t rb=$b\n\n";
    let double = "select double\n(add $a $b)\nSRLI rd=$dst ra=$a shamt=0\n\n";
    sides(&[ADDITION, double], "double", &[(Some(1), 9, true)]);
    // The value in between is never in `sp`. So for a result there, `long` needs one more register
    // than `double`, and does not count for it there (Q649).
    let both: Wanted = &[&[(None, 9, false)], &[(Some(2), 9, true)]];
    compared(&[long, double], "double", both);
    sides(&[long, double], "long", &[(Some(9), 2, false)]);
    // It counts for rules with as many values in between, which can also write `sp` (Q637).
    let slower = long
        .replace("long", "slower")
        .replace("XOR rd=$t ra=$a rb=$a", SHIFTED);
    sides(&[long, &slower], "slower", &[(Some(2), 10, true)]);
    let again = long.replace("long", "again");
    sides(&[long, &again], "again", &[(Some(2), 2, false)]);
    // And for one whose result is never in `sp`.
    with(&COSTS, &[long, double].concat(), |model, rules| {
        let mut rules = rules.clone();
        rules.rules[1].moves_sp = Some(StackPointer::MustNot);
        let compiler = Compiler::new(model, &rules).unwrap();
        let [Ok(sides)] = &compiler.compare_selection("double")[..] else {
            panic!("one comparison is enough");
        };
        assert!(sides.iter().all(Sides::is_dearer), "{sides:?}");
    });
}

/// Q527: a rule that changes flags does not count for one that leaves them alone, because it
/// cannot be used while flags are in use. The warning that a rule is never used agrees.
#[test]
fn only_rules_that_can_be_used_as_widely_count() {
    common::toyshort().with(|model| {
        let text = fs::read_to_string("../../tests/unproved-rules/toyshort.rules").unwrap();
        let copy = "select copy\n  (copy $a)\n  MOV rd=$dst rs=$a\n";
        let slow = "select slow\n  (copy $a)\n  MOV rd=$t rs=$a\n  MOV rd=$u rs=$t\n  \
                    MOV rd=$dst rs=$u\n\n";
        let flags = [copy, "  CMP rs=$dst rb=$dst\n"].concat();
        let sum = "select add_constant\n  (add $a #c)\n  ADDI rd=$a -> $dst imm=c\n";
        assert!(text.contains(copy) && text.contains(sum));
        // If no rule for a copy applies, the compiler adds 0, which also leaves the flags alone.
        // `slow` would take the place of that, so it is used, but costs more.
        for (other, sum_or_none, is_dearer, is_never_used) in [
            (copy, "", true, true),
            (&flags, "", false, false),
            (&flags, sum, true, false),
        ] {
            let text = text.replace(copy, &[slow, other].concat());
            let rules = common::marked(model, &text.replace(sum, sum_or_none));
            let sides = Compiler::new(model, &rules).unwrap();
            let sides = sides.compare_selection("slow").remove(0).unwrap();
            assert!(!sides.is_empty());
            let found = sides.iter().all(Sides::is_dearer);
            assert_eq!(found, is_dearer, "{other}{sum_or_none}: {sides:?}");
            let warnings = WorkList::decided(model, &rules).unwrap().warnings;
            let is_hidden = warnings.iter().any(|warning| warning.rule == "slow");
            assert_eq!(is_hidden, is_never_used, "{other}{sum_or_none}");
        }
    });
}
