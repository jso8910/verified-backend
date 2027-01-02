//! The last resorts of a comparison, a `select` and a copy compete with the rules by their cost
//! (Q651). The choice must not depend on the order of the rules or of the questions.
use std::rc::Rc;

use model::TargetModel;
use rules::{
    RuleSet,
    compiler::{Compiler, Free, Tree, everything},
    operation::{Binary, Comparison, Operation},
    stack_pointer::StackPointer,
};

use super::{
    ADD, ADDITION, BRANCH, BRANCH_GREATER, BRANCH_NOT_ZERO, CIRCLES, CONSTANT, COPY, EXCLUSIVE,
    GREATER, LESS, SUB, SUBTRACTION, assert_like_known, choice, chosen_with, costs, found, less,
    literal, node, probes, register, used_by, used_names, with, with_toy,
};

const OR: Operation = Operation::Binary(Binary::Or);
const GEU: Operation = Operation::Compare(Comparison::GreaterEqualUnsigned);

const CHOOSE: &str = "select choose\n(select (ltu $a $b) $x $y)\nSUB rd=$t ra=$a rb=$b\n\
                      SUB rd=$u ra=$x rb=$y\nSUB rd=$dst ra=$t rb=$u\n\n";
const CHOOSE_GREATER: &str = "select choose_geu\n(select (geu $a $b) $x $y)\nOR rd=$t ra=$a rb=$b\n\
                              OR rd=$u ra=$x rb=$y\nOR rd=$dst ra=$t rb=$u\n\n";

fn registers() -> [Rc<Tree>; 3] {
    [0, 1, 2].map(|number| Rc::new(register(number)))
}

/// Calls the test with the rules in both orders.
fn with_both_orders(
    costs: &[(&str, u16)],
    rules: &[&str],
    mut test: impl FnMut(&TargetModel, &RuleSet),
) {
    let turned: Vec<_> = rules.iter().rev().copied().collect();
    for rules in [rules.concat(), turned.concat()] {
        with(costs, &rules, &mut test);
    }
}

/// Each kind of last resort wins against a rule that costs more, and loses against one that costs
/// less. Around it is an addition, which costs 1 more.
#[test]
fn a_last_resort_wins_exactly_if_it_is_cheaper() {
    let [x, y, z] = registers();
    let comparison = less(&x, &y);
    let choice = choice(&comparison, &y, &z);
    let by_opposite = [LESS, GREATER, EXCLUSIVE, CONSTANT, ADDITION];
    let by_opposite_select = [CHOOSE, CHOOSE_GREATER, ADDITION];
    let by_branch = [CHOOSE, BRANCH, COPY, ADDITION];
    let by_opposite_branch = [CHOOSE, BRANCH, BRANCH_GREATER, COPY, ADDITION];
    for (tree, rules, rule, [dear, cheap], other, cycles) in [
        (
            &comparison,
            &by_opposite[..],
            ("less", "AND"),
            [(4, 4), (2, 2)],
            &["greater", "constant", "xor"][..],
            3,
        ),
        (
            &choice,
            &by_opposite_select,
            ("choose", "SUB"),
            [(2, 6), (0, 0)],
            &["choose_geu"],
            3,
        ),
        // The branch and the copy.
        (
            &choice,
            &by_branch,
            ("choose", "SUB"),
            [(1, 3), (0, 0)],
            &["-"],
            2,
        ),
        // The branch for `ltu` is dear below, so this is the one for `geu`.
        (
            &choice,
            &by_opposite_branch,
            ("choose", "SUB"),
            [(1, 3), (0, 0)],
            &["-"],
            2,
        ),
    ] {
        let (name, instruction) = rule;
        for ((cost, own), is_dear) in [(dear, true), (cheap, false)] {
            let for_branch = if rules.contains(&BRANCH_GREATER) {
                9
            } else {
                1
            };
            let costs = [(instruction, cost), ("BLTU", for_branch)];
            let names = if is_dear { other } else { &[name] };
            let least = if is_dear { cycles } else { own };
            with_both_orders(&costs, rules, |model, rules| {
                let alone = chosen_with(model, rules, tree, &[]);
                assert_eq!(alone, found(names, least), "{name} costs {cost}");
                let inside = chosen_with(model, rules, &node(ADD, &[tree, &z]), &[]);
                let names = [names, &["add"]].concat();
                assert_eq!(inside, found(&names, least + 1), "{name} costs {cost}");
            });
        }
    }
}

/// If all numbers of the cost are the same, the rule wins, wherever it is in the file.
#[test]
fn a_rule_wins_if_all_costs_are_equal() {
    let [x, y, z] = registers();
    // The same instructions as the last resorts, but for the whole operation.
    let greater = "select greater\n(geu $a $b)\nOR rd=$t ra=$a rb=$b\nOR rd=$u ra=$a rb=$b\n\
                   OR rd=$dst ra=$t rb=$u\n\n";
    let same_less = "select same\n(ltu $a $b)\nOR rd=$t ra=$a rb=$b\nOR rd=$u ra=$a rb=$b\n\
                     OR rd=$v ra=$t rb=$u\nLUI rd=$w imm=0\nXOR rd=$dst ra=$v rb=$w\n\n";
    let same_choice = CHOOSE_GREATER.replace("choose_geu", "same");
    let same_choice = same_choice.replace("geu", "ltu");
    let comparison = less(&x, &y);
    let choice = choice(&comparison, &y, &z);
    for (tree, others, own) in [
        (
            &comparison,
            [greater, EXCLUSIVE, CONSTANT].concat(),
            same_less,
        ),
        (&choice, CHOOSE_GREATER.into(), &*same_choice),
    ] {
        let cost = |rules: &[&str]| {
            let mut cost = None;
            with_both_orders(&[], rules, |model, rules| {
                let case = costs(&Compiler::new(model, rules).unwrap(), tree, &[]);
                let (names, _) = chosen_with(model, rules, tree, &[]).unwrap();
                assert_eq!(
                    names == ["same"],
                    rules.rules.iter().any(|r| r.name == "same")
                );
                assert!(cost.replace(case.cost).is_none_or(|old| old == case.cost));
            });
            cost.unwrap()
        };
        assert_eq!(cost(&[&others]), cost(&[own]), "{own}");
        assert_eq!(cost(&[&others, own]), cost(&[own]), "{own}");
    }
}

/// A last resort can be the cheapest way for some constants only.
#[test]
fn a_last_resort_wins_for_some_constants() {
    let [x, y, z] = registers();
    let small = "select small\n(ltu $a #c)\nif c > 0 && c < 4\nADDI rd=$dst ra=$a imm=c\n\n";
    let small_choice = "select small_choice\n(select (ltu $a #c) $x $y)\nif c == 2\n\
                        XORI rd=$t ra=$a imm=c\nXORI rd=$dst ra=$t imm=c\n\n";
    let unknown = Rc::new(Tree::unknown(0));
    let comparison = less(&x, &unknown);
    let rules = [
        &probes(),
        small,
        LESS,
        small_choice,
        CHOOSE,
        GREATER,
        EXCLUSIVE,
        CONSTANT,
        COPY,
        BRANCH,
    ];
    let trees = [choice(&comparison, &y, &z), comparison];
    for dear in [0, 2, 9] {
        let costs = [("AND", dear), ("SUB", dear), ("ADDI", 5), ("XORI", 1)];
        with_both_orders(&costs, &rules, |model, rules| {
            let compiler = Compiler::new(model, rules).unwrap();
            for tree in &trees {
                assert_like_known(&compiler, tree, &format!("{costs:?}"));
            }
        });
    }
}

/// The rule has one case for all constants, and the last resort has two: it is cheaper for one
/// constant, and dearer for the others.
#[test]
fn a_last_resort_wins_for_one_of_its_cases() {
    let [x, _, _] = registers();
    let one = "select one\n(geu $a #c)\nif c == 9\nXORI rd=$dst ra=$a imm=c\n\n";
    let rules = [&probes(), LESS, one, GREATER, EXCLUSIVE, CONSTANT];
    let tree = less(&x, &Rc::new(Tree::unknown(0)));
    for by_rule in [1, 6, 20] {
        let costs = [("AND", by_rule), ("OR", 9), ("XORI", 1)];
        with_both_orders(&costs, &rules, |model, rules| {
            let compiler = Compiler::new(model, rules).unwrap();
            assert_like_known(&compiler, &tree, &format!("{costs:?}"));
        });
    }
}

const ODD: &str = "rewrite odd\n(geu $a $b)\n(or (geu $a $b) 0)\n\n";
const EITHER: &str = "select or\n(or $a $b)\nOR rd=$dst ra=$a rb=$b\n\n";
const SET_GREATER: &str = "select set_geu\n(select (geu $a $b) 1 0)\nAND rd=$dst ra=$a rb=$b\n\n";

/// The only rule for `geu` needs the same operation again, now with its last resort. While `ltu`
/// looks for its opposite, only rules count for `geu`, but inside of these rules, everything
/// counts again. So it costs the same, whichever is looked for first.
#[test]
fn a_cost_does_not_depend_on_what_was_asked_first() {
    let rules = [
        ODD,
        EITHER,
        SET_GREATER,
        EXCLUSIVE,
        CONSTANT,
        COPY,
        BRANCH,
        SUBTRACTION,
    ];
    let [x, y, _] = registers();
    let greater = node(GEU, &[&x, &y]);
    let either = node(OR, &[&greater, &Rc::new(literal(0))]);
    let trees = [(less(&x, &y), 5), (either, 3), (greater, 1)];
    with_both_orders(&[("BLTU", 30)], &rules, |model, rules| {
        let cycles = |tree: &Rc<Tree>| chosen_with(model, rules, tree, &[]).unwrap().1;
        for (a, first) in &trees {
            assert_eq!(cycles(a), *first, "{a:?}");
            for (b, second) in &trees {
                let both = cycles(&node(SUB, &[a, b]));
                assert_eq!(both, first + second + 1, "{a:?}\n{b:?}");
            }
        }
    });
}

/// More rewrites that lead from an operation back to itself, with something around it.
#[test]
fn circles_around_an_operation_change_nothing() {
    let around = [
        ODD,
        "rewrite odd_less\n(ltu $a $b)\n(or (ltu $a $b) 0)\n\n",
        "rewrite odd_choice\n(select (geu $a $b) $x $y)\n(or (select (geu $a $b) $x $y) 0)\n\n",
        "rewrite odd_mul\n(mul (ltu $a $b) $x)\n(or (mul (ltu $a $b) $x) 0)\n\n",
        SET_GREATER,
        "select set_ltu\n(select (ltu $a $b) 1 0)\nXOR rd=$dst ra=$a rb=$b\n\n",
    ];
    let all = [&CIRCLES[..], &around].concat();
    assert!(super::place_changes_nothing(&all, &[EITHER]) > 1000);
}

/// If a last resort cannot be written, the rule stays, whatever it costs.
#[test]
fn a_last_resort_without_a_way_changes_nothing() {
    let [x, y, z] = registers();
    let comparison = less(&x, &y);
    let trees = [choice(&comparison, &y, &z), comparison];
    for others in [&[][..], &[GREATER], &[BRANCH], &[COPY], &[CONSTANT, COPY]] {
        let rules = [&[LESS, CHOOSE], others].concat();
        with_both_orders(&[("AND", 90), ("SUB", 30)], &rules, |model, rules| {
            for (tree, name) in trees.iter().zip(["choose", "less"]) {
                let chosen = chosen_with(model, rules, tree, &[]);
                assert_eq!(chosen, found(&[name], 90), "{others:?}");
            }
        });
    }
}

/// The way to write something into the stack pointer. Only the rules in `for_sp` may do that.
fn into_sp(
    model: &TargetModel,
    rules: &RuleSet,
    tree: &Rc<Tree>,
    for_sp: &[&str],
) -> Option<(Vec<String>, u32)> {
    let mut rules = rules.clone();
    for rule in &mut rules.rules {
        rule.moves_sp = Some(match for_sp.contains(&&*rule.name) {
            true => StackPointer::May,
            false => StackPointer::MustNot,
        });
    }
    let compiler = Compiler::new(model, &rules).unwrap();
    let is_used = vec![true; rules.rules.len()];
    let sp = model.abi.registers.stack_pointer;
    let cases = compiler.costs(&is_used, tree, &[], Some(sp), everything(0));
    let [case] = &cases.unwrap()[..] else {
        panic!("no constant is unknown");
    };
    used_by(&compiler, case)
}

/// A rule that may write the stack pointer competes with one that may not and a copy, and a copy
/// with an addition of 0.
#[test]
fn a_way_through_another_register_wins_if_it_is_cheaper() {
    let [x, y, _] = registers();
    let direct = "select direct\n(add $a $b)\nSUB rd=$dst ra=$a rb=$b\n\n";
    let zero = "select add_zero\n(add $a 0)\nADDI rd=$dst ra=$a imm=0\n\n";
    let sum = node(ADD, &[&x, &y]);
    let copied = node(Operation::Copy, &[&x]);
    for (direct_cost, names, cycles) in [
        (1, &["direct"][..], 1),
        // The bytes are fewer too.
        (2, &["direct"], 2),
        (3, &["add", "copy"], 2),
    ] {
        with_both_orders(
            &[("SUB", direct_cost)],
            &[ADDITION, direct, COPY],
            |model, rules| {
                let way = into_sp(model, rules, &sum, &["direct", "copy"]);
                assert_eq!(way, found(names, cycles));
            },
        );
    }
    for (copy, name) in [(1, "copy"), (2, "copy"), (3, "add_zero")] {
        with_both_orders(
            &[("MOV", copy), ("ADDI", 2)],
            &[COPY, zero],
            |model, rules| {
                let way = into_sp(model, rules, &copied, &["copy", "add_zero"]);
                assert_eq!(way, found(&[name], copy.min(2).into()));
            },
        );
    }
}

/// LLVM joins the two values of a branch in a new register. So for a certain one, there is a copy
/// more. `cheap` cannot write the stack pointer, and must not make this look cheaper.
#[test]
fn a_branch_writes_no_certain_register() {
    let [x, y, z] = registers();
    let cheap = COPY
        .replace("copy\n", "cheap\n")
        .replace("MOV rd=$dst ra=$a", "ADDI rd=$dst ra=$a imm=0");
    let tree = choice(&less(&x, &y), &y, &z);
    with_both_orders(&[("MOV", 7)], &[COPY, &cheap, BRANCH], |model, rules| {
        let way = into_sp(model, rules, &tree, &["copy"]);
        assert_eq!(way, found(&["-", "copy"], 9));
        assert_eq!(into_sp(model, rules, &tree, &[]), None);
    });
}

/// The work list counts a `select` by branch as done without rules for the branch. Nobody knows
/// what it costs then, so it does not win against a rule in the same expression.
#[test]
fn a_branch_without_a_rule_wins_against_no_rule() {
    let [x, y, z] = registers();
    // Nothing can write the other comparison.
    let other = Rc::new(Tree::operation(
        Operation::Compare(Comparison::Eq),
        [register(0), register(1)],
    ));
    let chosen = choice(&less(&x, &y), &y, &z);
    let other = choice(&other, &y, &z);
    let tree = node(ADD, &[&chosen, &other]);
    with(
        &[("SUB", 50)],
        &[CHOOSE, COPY, ADDITION].concat(),
        |model, rules| {
            let compiler = Compiler::new(model, rules).unwrap();
            let free = Free::New {
                is_allocated: false,
            };
            let is_used = vec![true; rules.rules.len()];
            let select = |tree: &Rc<Tree>| {
                let answer = compiler.select(&is_used, (**tree).clone(), 0, None, None, &free);
                let answer = answer.unwrap();
                assert!(
                    answer.failed.is_empty() && answer.undecided.is_empty(),
                    "{answer:?}"
                );
                (
                    used_names(&compiler, answer.used.iter().copied()),
                    answer.uses_branch,
                )
            };
            assert_eq!(select(&chosen), (vec!["choose".into()], false));
            let names = ["choose", "-", "add"].map(String::from);
            assert_eq!(select(&tree), (names.to_vec(), true));
        },
    );
}

/// A comparison can take a branch also if there is a rule for the opposite one, but nothing that
/// turns its result around. So the work list calls it open, and not broken.
#[test]
fn a_comparison_without_a_negation_takes_a_branch() {
    let [x, y, _] = registers();
    let tree = less(&x, &y);
    let rules = [GREATER, CONSTANT, COPY, BRANCH];
    with_both_orders(&[], &rules, |model, rules| {
        let chosen = chosen_with(model, rules, &tree, &[]);
        assert_eq!(chosen, found(&["constant", "constant", "-"], 4));
    });
    let uses_branch = |rules: &[&str]| {
        let mut answers = vec![];
        with_both_orders(&[], rules, |model, rules| {
            let compiler = Compiler::new(model, rules).unwrap();
            let free = Free::New {
                is_allocated: false,
            };
            let is_used = vec![true; rules.rules.len()];
            let answer = compiler.select(&is_used, (*tree).clone(), 0, None, None, &free);
            let answer = answer.unwrap();
            answers.push(answer.failed.is_empty().then_some(answer.uses_branch));
        });
        assert_eq!(answers[0], answers[1]);
        answers[0]
    };
    assert_eq!(uses_branch(&rules), Some(true));
    assert_eq!(
        uses_branch(&[&rules[..], &[EXCLUSIVE]].concat()),
        Some(false)
    );
    // No way at all.
    assert_eq!(uses_branch(&[GREATER, COPY, BRANCH]), None);
}

/// The branch for a value can need another value that a branch selects. Both count. `mc` tests
/// that the compiler writes both.
#[test]
fn a_branch_for_a_branch_counts() {
    let [x, y, z] = registers();
    let equal = node(Operation::Compare(Comparison::Eq), &[&x, &y]);
    let tree = choice(&equal, &y, &z);
    let through = "rewrite branch_eq\n(branch (eq $a $b) @l)\n\
                   (branch (ne (ltu (xor $a $b) 1) 0) @l)\n\n";
    let rules = [
        through,
        BRANCH_NOT_ZERO,
        BRANCH,
        LESS,
        EXCLUSIVE,
        CONSTANT,
        COPY,
    ];
    // The branch on the result and a copy cost 4, and `xor` and the constant 1 cost 11. The
    // comparison costs 5 for the branch, 2 for the copy, and 2 for the constants 1 and 0.
    let parts = [("XOR", 10), ("BLTU", 5), ("BNE", 2), ("MOV", 2)];
    for (by_rule, cycles) in [(8, 15 + 8), (20, 15 + 9)] {
        let costs = [&parts[..], &[("AND", by_rule)]].concat();
        with_both_orders(&costs, &rules, |model, rules| {
            assert_eq!(chosen_with(model, rules, &tree, &[]), found(&["-"], cycles));
        });
    }
}

/// Q653: if rules alone can write something, no branch is needed, also if it is cheaper.
#[test]
fn a_cheaper_branch_is_not_needed() {
    let [x, y, z] = registers();
    let unknown = Rc::new(Tree::unknown(0));
    let some = CHOOSE.replace("$b)", "#c)").replace("rb=$b", "rb=$a");
    let some = some.replace("$y)\n", "$y)\nif c < 5\n");
    let known = choice(&less(&x, &y), &y, &z);
    let constant = choice(&less(&x, &unknown), &y, &z);
    for (rules, tree, constants, needs_branch) in [
        ([CHOOSE, COPY, BRANCH, CONSTANT], &known, 0, false),
        ([CHOOSE, COPY, BRANCH, CONSTANT], &constant, 1, false),
        (["", COPY, BRANCH, CONSTANT], &known, 0, true),
        // For the other constants.
        ([&some, COPY, BRANCH, CONSTANT], &constant, 1, true),
    ] {
        with(&[("SUB", 50)], &rules.concat(), |model, rules| {
            let compiler = Compiler::new(model, rules).unwrap();
            let free = Free::New {
                is_allocated: false,
            };
            let is_used = vec![true; rules.rules.len()];
            let answer = compiler.select(&is_used, (**tree).clone(), constants, None, None, &free);
            let answer = answer.unwrap();
            assert!(answer.failed.is_empty(), "{answer:?}");
            assert_eq!(answer.uses_branch, needs_branch, "{rules:?}");
            if constants == 0 {
                assert!(
                    answer.used.contains(&None),
                    "the branch is the cheapest: {answer:?}"
                );
            }
        });
    }
}

/// A rule is replaced by one that is cheaper and takes more constants. The opposite condition has
/// a better rule for one of the new constants, and still wins there.
#[test]
fn a_rule_for_more_constants_makes_no_constant_dearer() {
    let old = "select old\n(select (ne $a #c) $b $c)\nSFEQI ra=$a imm=c\n\
               CMOV rd=$t ra=$c rb=$b\nORI rd=$u ra=$t imm=0\nORI rd=$v ra=$u imm=0\n\
               ORI rd=$dst ra=$v imm=0\n\n";
    let new = "select new\n(select (ne $a #c) $b $c)\nMOVHI rd=$t imm=zext(c + 32768 >> 16, 16)\n\
               XORI rd=$u ra=$t imm=sext(c, 16)\nSFEQ ra=$a rb=$u\nCMOV rd=$dst ra=$c rb=$b\n\n";
    let far = "select far\n(select (eq $a 0x10000) $b $c)\nMOVHI rd=$t imm=1\n\
               SFNE ra=$a rb=$t\nCMOV rd=$dst ra=$c rb=$b\n\n";
    for (rule, name, cycles) in [(old, "old", 5), (new, "new", 4)] {
        for rules in [[rule, far].concat(), [far, rule].concat()] {
            let or1k = (isa_or1k::machine(), isa_or1k::abi::abi());
            with_toy(or1k, &[], &rules, |model, rules| {
                // `scripts/compare-costs.sh` has no compiler for this ISA, so `costs` is no help.
                let compiler = Compiler::new(model, rules).unwrap();
                let [a, b, c] = registers();
                let chosen = |constant| {
                    let differs = Operation::Compare(Comparison::Ne);
                    let differs = node(differs, &[&a, &Rc::new(literal(constant))]);
                    let tree = choice(&differs, &b, &c);
                    let cases = compiler.costs(&[true; 2], &tree, &[], None, everything(0));
                    used_by(&compiler, &cases.unwrap()[0])
                };
                assert_eq!(chosen(5), found(&[name], cycles));
                assert_eq!(chosen(0x10000), found(&["far"], 3));
            });
        }
    }
}
