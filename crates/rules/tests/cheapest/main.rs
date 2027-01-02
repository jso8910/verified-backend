//! The cheapest way to write a whole expression.
//!
//! The rules here are never proved, and most are wrong: only their patterns and the costs of
//! their instructions count. Each rule has an instruction of its own, so that a test can
//! choose what it costs.
mod circles;
mod scratch;
#[path = "../common/mod.rs"]
mod common;
mod every_way;
#[path = "../../../../tests/expressions.rs"]
mod expressions;
mod last_resort;
mod overwritten;
mod sides;

use std::{collections::BTreeSet, env, fs, io::Write, path::Path, rc::Rc};

use isa_spec::machine::Machine;
use model::TargetModel;
use rand::{RngExt, SeedableRng, rngs::StdRng, seq::IteratorRandom};
use rules::{
    Node, RuleSet,
    compiler::{
        Case, Compiler, FEW_REWRITES, NoCosts, Register, Tree, everything, with_enough_stack,
    },
    cost::Cost,
    number::{Constants, Number},
    operation::{Binary, Comparison, Operation},
    work_list::{State, WorkList},
};

use common::Target;
use every_way::EveryWay;

const SUB: Operation = Operation::Binary(Binary::Sub);
const ADD: Operation = Operation::Binary(Binary::Add);
const SHL: Operation = Operation::Binary(Binary::ShiftLeft);
const MUL: Operation = Operation::Binary(Binary::Mul);
const SRA: Operation = Operation::Binary(Binary::ShiftRightArithmetic);

/// A machine whose instructions cost 1, except for these.
fn with_costs(mut machine: Machine, costs: &[(&str, u16)]) -> Machine {
    let costs = costs.iter().map(|(name, cost)| {
        let mut all = machine.isa.instructions.iter();
        let known = all.find(|known| known.name.eq_ignore_ascii_case(name));
        let known = known.unwrap_or_else(|| panic!("no instruction {name}"));
        (known.name.clone(), *cost)
    });
    let costs = costs.collect();
    expressions::set_costs(&mut machine, &costs);
    machine
}

/// Calls the test with a model of the toy ISA with these costs, and these rules.
fn with(costs: &[(&str, u16)], text: &str, test: impl FnOnce(&TargetModel, &RuleSet)) {
    with_toy(common::toymin(), costs, text, test);
}

/// The same for another ISA.
fn with_toy(
    (machine, abi): common::Toy,
    costs: &[(&str, u16)],
    text: &str,
    test: impl FnOnce(&TargetModel, &RuleSet),
) {
    let machine = with_costs(machine, costs);
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let rules = RuleSet::parse(&model, text).unwrap_or_else(|error| panic!("{error}\n{text}"));
    test(&model, &rules);
}

fn register(number: u32) -> Tree {
    Tree::Value(Register::Virtual(number))
}

fn literal(number: i64) -> Tree {
    Tree::Constant(Number::Literal(number))
}

fn costs(compiler: &Compiler, tree: &Rc<Tree>, shared: &[Rc<Tree>]) -> Case {
    let is_used = vec![true; compiler.rules().count()];
    let mut cases = compiler
        .costs(&is_used, tree, shared, None, everything(0))
        .unwrap();
    assert_eq!(cases.len(), 1);
    let case = cases.remove(0);
    if let Some(file) = env::var_os("VB_ASKED") {
        write_question(Path::new(&file), compiler, tree, shared, &case);
    }
    case
}

/// Adds a question and its answer to the file for `scripts/compare-costs.sh`, which asks the
/// finished compiler the same.
fn write_question(
    file: &Path,
    compiler: &Compiler,
    tree: &Rc<Tree>,
    shared: &[Rc<Tree>],
    case: &Case,
) {
    // The compiler selects a deeper one in several parts, and would write out all instructions.
    let is_huge = case.used.iter().nth(1000).is_some();
    // It selects nothing for a value that is in a register already.
    let is_there = matches!(**tree, Tree::Value(_));
    // In a program, a value with several uses can always be in a register already.
    let is_only_here = |part: &Rc<Tree>| {
        matches!(**part, Tree::Operation(..)) && !shared.iter().any(|other| Rc::ptr_eq(part, other))
    };
    let is_new = expressions::reused(tree).iter().any(is_only_here);
    if is_huge || is_there || is_new || !expressions::is_seen(tree) {
        return;
    }
    let expected = expressions::all_expected(compiler, tree, shared);
    write_expected(file, compiler, tree, shared, expected);
}

/// The same with another answer than that of the work list.
fn write_expected(
    file: &Path,
    compiler: &Compiler,
    tree: &Rc<Tree>,
    shared: &[Rc<Tree>],
    expected: expressions::Expected,
) {
    let model = compiler.model;
    let rules = compiler.rules_of_file().into_iter();
    let rules: Vec<_> = rules.map(|rule| rule.text(model)).collect();
    let asked: expressions::Asked = (
        model.machine.name.clone(),
        expressions::instruction_costs(&model.machine),
        rules.join("\n"),
        expressions::function(tree, shared),
        expected,
    );
    let line = serde_json::to_string(&asked).unwrap() + "\n";
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(file)
        .unwrap();
    // In one piece, because several tests write at the same time.
    file.write_all(line.as_bytes()).unwrap();
}

/// The names of the rules that write an expression without unknown constants, and its
/// cycles. A branch around a copy has no name.
fn chosen(model: &TargetModel, rules: &RuleSet, tree: Tree) -> Option<(Vec<String>, u32)> {
    chosen_with(model, rules, &Rc::new(tree), &[])
}

fn chosen_with(
    model: &TargetModel,
    rules: &RuleSet,
    tree: &Rc<Tree>,
    shared: &[Rc<Tree>],
) -> Option<(Vec<String>, u32)> {
    let compiler = Compiler::new(model, rules).unwrap();
    let case = costs(&compiler, tree, shared);
    used_by(&compiler, &case)
}

/// The same for an operation of two registers at a limit. This is only an estimate for the
/// compiler, so `scripts/compare-costs.sh` does not ask for it.
fn chosen_at_limit(
    model: &TargetModel,
    rules: &RuleSet,
    operation: Operation,
) -> Option<(Vec<String>, u32)> {
    with_enough_stack(|| {
        let compiler = Compiler::new(model, rules).unwrap();
        let is_used = vec![true; rules.rules.len()];
        let tree = Rc::new(Tree::operation(operation, [register(0), register(1)]));
        let cases = compiler.costs(&is_used, &tree, &[], None, everything(0));
        used_by(&compiler, &cases.unwrap()[0])
    })
}

fn used_by(compiler: &Compiler, case: &Case) -> Option<(Vec<String>, u32)> {
    Some((used_names(compiler, case.used.iter()), case.cost?.cycles))
}

/// A branch around a copy is "-".
fn used_names(compiler: &Compiler, used: impl Iterator<Item = Option<usize>>) -> Vec<String> {
    let names: Vec<_> = compiler.rules().map(|rule| rule.name.clone()).collect();
    used.map(|rule| rule.map_or("-".into(), |rule| names[rule].clone()))
        .collect()
}

fn found(names: &[&str], cycles: u32) -> Option<(Vec<String>, u32)> {
    Some((names.iter().map(|name| (*name).into()).collect(), cycles))
}

fn node(operation: Operation, operands: &[&Rc<Tree>]) -> Rc<Tree> {
    let operands = operands.iter().map(|operand| (*operand).clone());
    Rc::new(Tree::Operation(operation, operands.collect()))
}

const ADDITION: &str = "select add\n(add $a $b)\nADD rd=$dst ra=$a rb=$b\n\n";
const SHIFT: &str = "select shift\n(shl $a #c)\nSLLI rd=$dst ra=$a shamt=c\n\n";
const SHIFT_AND_ADD: &str = "select shift_add\n(add $a (shl $b #c))\nXORI rd=$dst ra=$b imm=c\n\n";
const CONSTANT: &str = "select constant\n(value #c)\nLUI rd=$dst imm=0\n\n";
const COPY: &str = "select copy\n(copy $a)\nMOV rd=$dst ra=$a\n\n";
const BRANCH: &str = "select branch\n(branch (ltu $a $b) @l)\nBLTU ra=$a rb=$b target=@l\n\n";
const ADD_THREE: &str = "select add_three\n(add $a (add $b $c))\nSUB rd=$dst ra=$b rb=$c\n\n";

/// The examples of "Costs" in docs/harnesses.md.
#[test]
fn a_larger_pattern_wins_only_if_it_is_cheaper() {
    let [x, y, z] = [0, 1, 2].map(register);
    let shifted = |value: &Tree| Tree::operation(SHL, [value.clone(), literal(2)]);
    let add = |a: &Tree, b: &Tree| Tree::operation(ADD, [a.clone(), b.clone()]);

    let rules = [ADDITION, SHIFT, SHIFT_AND_ADD].concat();
    for (cost, names, cycles) in [
        (3, &["shift", "add"][..], 2),
        (2, &["shift_add"], 2),
        (1, &["shift_add"], 1),
    ] {
        with(&[("XORI", cost)], &rules, |model, rules| {
            let chosen = chosen(model, rules, add(&x, &shifted(&y)));
            assert_eq!(chosen, found(names, cycles), "shift_add costs {cost}");
        });
    }

    let rules = [ADDITION, SHIFT, SHIFT_AND_ADD, ADD_THREE].concat();
    let sum = add(&x, &add(&y, &z));
    let with_shift = add(&x, &add(&y, &shifted(&z)));
    with(&[("SLLI", 2)], &rules, |model, rules| {
        let sum = chosen(model, rules, sum.clone());
        assert_eq!(sum, found(&["add_three"], 1));
        let with_shift = chosen(model, rules, with_shift.clone());
        assert_eq!(with_shift, found(&["shift_add", "add"], 2));
    });
    // The other way wins if the shift alone costs nothing.
    with(&[("SLLI", 0)], &rules, |model, rules| {
        let with_shift = chosen(model, rules, with_shift);
        assert_eq!(with_shift, found(&["shift", "add_three"], 1));
    });
    with(&[("SUB", 3)], &rules, |model, rules| {
        let sum = chosen(model, rules, sum);
        assert_eq!(sum, found(&["add", "add"], 2));
    });
}

const DOUBLE_TO_SHIFT: &str = "rewrite to_shift\n(add $a $a)\n(shl $a 1)\n\n";
const SHIFT_TO_DOUBLE: &str = "rewrite to_add\n(shl $a 1)\n(add $a $a)\n\n";

/// Two rewrites lead to each other. Each side takes whatever is cheaper, in both orders of
/// the file.
#[test]
fn rewrites_in_a_circle_end() {
    let double = Tree::operation(ADD, [register(0), register(0)]);
    let shift = Tree::operation(SHL, [register(0), literal(1)]);
    for order in [
        [DOUBLE_TO_SHIFT, SHIFT_TO_DOUBLE, ADDITION, SHIFT],
        [SHIFT_TO_DOUBLE, SHIFT, ADDITION, DOUBLE_TO_SHIFT],
    ] {
        for (add, shift_cost, name) in [(1, 2, "add"), (2, 1, "shift")] {
            let costs = [("ADD", add), ("SLLI", shift_cost)];
            with(&costs, &order.concat(), |model, rules| {
                for tree in [&double, &shift] {
                    let chosen = chosen(model, rules, tree.clone());
                    assert_eq!(chosen, found(&[name], 1), "{tree:?}");
                }
            });
        }
        // Only the shift can be written.
        let without_add: String = order.into_iter().filter(|rule| *rule != ADDITION).collect();
        with(&[], &without_add, |model, rules| {
            for tree in [&double, &shift] {
                let chosen = chosen(model, rules, tree.clone());
                assert_eq!(chosen, found(&["shift"], 1));
            }
        });
    }
}

/// No other way is left, so there is none.
#[test]
fn rewrites_that_only_lead_to_each_other_write_nothing() {
    with(
        &[],
        &[DOUBLE_TO_SHIFT, SHIFT_TO_DOUBLE].concat(),
        |model, rules| {
            let double = Tree::operation(ADD, [register(0), register(0)]);
            assert_eq!(chosen(model, rules, double), None);
        },
    );
}

/// Each criterion decides although all later ones say the opposite.
#[test]
fn each_criterion_of_a_whole_expression_goes_before_the_next_one() {
    let sub = |a: Tree, b: Tree| Tree::operation(SUB, [a, b]);
    let tree = || Tree::operation(ADD, [register(0), sub(register(1), register(2))]);
    let inner = "select inner\n(sub $a $b)\nSUB rd=$dst ra=$a rb=$b\n\n";
    let covers =
        |name: &str, code: &str| format!("select {name}\n(add $a (sub $b $c))\n{code}\n\n");
    let plain = |code: &str| format!("select plain\n(add $a $b)\n{code}\n\n");
    for (criterion, costs, plain, all, expected) in [
        // 3 or 2 cycles, although one rule covers everything.
        (
            "cycles",
            &[("XOR", 3)][..],
            plain("ADD rd=$dst ra=$a rb=$b"),
            covers("all", "XOR rd=$dst ra=$b rb=$c"),
            &["inner", "plain"][..],
        ),
        // The same cycles. The large one needs an additional register, and has fewer bytes.
        (
            "registers",
            &[("SUB", 2), ("MOV", 0)],
            plain("ADD rd=$t ra=$a rb=$b\nMOV rd=$t2 ra=$t\nMOV rd=$dst ra=$t2"),
            covers(
                "all",
                "XOR rd=$t ra=$b rb=$c\nXOR rd=$u ra=$a rb=$a\nXOR rd=$dst ra=$t rb=$u",
            ),
            &["inner", "plain"],
        ),
        // The same cycles and no additional register: 12 or 8 bytes.
        (
            "bytes",
            &[("XOR", 1), ("MOV", 0)],
            plain("ADD rd=$dst ra=$a rb=$b"),
            covers(
                "all",
                "XOR rd=$t ra=$b rb=$c\nXOR rd=$u ra=$t rb=$a\nMOV rd=$dst ra=$u",
            ),
            &["inner", "plain"],
        ),
        // Everything is the same, so the outermost rule that covers more wins.
        (
            "covered",
            &[],
            plain("ADD rd=$dst ra=$a rb=$b"),
            covers("all", "XOR rd=$t ra=$b rb=$c\nXOR rd=$dst ra=$t rb=$a"),
            &["all"],
        ),
    ] {
        for text in [
            format!("{plain}{all}{inner}"),
            format!("{all}{inner}{plain}"),
        ] {
            with(costs, &text, |model, rules| {
                let chosen = chosen(model, rules, tree());
                let (names, _) = chosen.unwrap();
                assert_eq!(names, expected, "{criterion}\n{text}");
            });
        }
    }
    // Then the one with more fixed values, and then the first one of the file. The rewrite
    // is no worse than instructions, because it costs what its result costs.
    let same = |name: &str| format!("select {name}\n(add $a $b)\nXOR rd=$dst ra=$a rb=$b\n\n");
    let twice = "rewrite twice\n(add $a $a)\n(sub $a $a)\n\n";
    let double = Tree::operation(ADD, [register(0), register(0)]);
    let sum = Tree::operation(ADD, [register(0), register(1)]);
    for text in [
        [&same("first"), &same("second"), twice, inner].concat(),
        [twice, inner, &same("first"), &same("second")].concat(),
    ] {
        with(&[], &text, |model, rules| {
            let double = chosen(model, rules, double.clone());
            assert_eq!(double, found(&["inner"], 1));
            let sum = chosen(model, rules, sum.clone());
            assert_eq!(sum, found(&["first"], 1));
        });
    }
}

/// `a + (b << 2)` and `c + (b << 2)`, from docs/decisions.md.
#[test]
fn a_value_with_several_uses_costs_nothing() {
    let rules = [ADDITION, SHIFT, SHIFT_AND_ADD].concat();
    let shifted = Rc::new(Tree::operation(SHL, [register(1), literal(2)]));
    let sum = Rc::new(Tree::Operation(
        ADD,
        vec![Rc::new(register(0)), shifted.clone()],
    ));
    for (cost, once, several) in [
        // It costs as much as the addition alone, so the rule that covers more wins.
        (1, found(&["shift_add"], 1), found(&["shift_add"], 1)),
        (2, found(&["shift_add"], 2), found(&["add"], 1)),
        (3, found(&["shift", "add"], 2), found(&["add"], 1)),
    ] {
        with(&[("XORI", cost)], &rules, |model, rules| {
            assert_eq!(chosen_with(model, rules, &sum, &[]), once);
            let shared = [shifted.clone()];
            assert_eq!(chosen_with(model, rules, &sum, &shared), several);
            // The value itself still has to be calculated once.
            let itself = chosen_with(model, rules, &shifted, &shared);
            assert_eq!(itself, found(&["shift"], 1));
        });
    }
}

/// A value that a rule names twice is calculated once.
#[test]
fn an_operand_with_two_uses_counts_once() {
    let square = "rewrite triple\n(mul $a 3)\n(add $a (add $a $a))\n\n";
    let value = Tree::operation(SHL, [register(0), literal(5)]);
    let tree = Tree::operation(MUL, [value, literal(3)]);
    with(&[], &[ADDITION, SHIFT, square].concat(), |model, rules| {
        let chosen = chosen(model, rules, tree);
        assert_eq!(chosen, found(&["shift", "add", "add"], 3));
    });
}

/// Without a rule of its own, a `select` costs its values, the branch and a copy. A rule that
/// costs more does not win against that (Q651).
#[test]
fn a_select_by_branch_is_the_last_resort() {
    let parts = "select parts\n(select (ltu $a $b) $x $y)\nXOR rd=$t ra=$a rb=$b\n\
                 XOR rd=$u ra=$x rb=$y\nXOR rd=$dst ra=$t rb=$u\n\n";
    let less = Operation::Compare(Comparison::LessUnsigned);
    let condition = Tree::operation(less, [register(0), register(1)]);
    let sum = Tree::operation(ADD, [register(2), register(3)]);
    let tree = Tree::operation(Operation::Select, [condition, sum, register(2)]);
    let costs = [("BLTU", 5), ("MOV", 7), ("XOR", 100)];
    with(
        &costs,
        &[ADDITION, COPY, BRANCH].concat(),
        |model, rules| {
            assert_eq!(chosen(model, rules, tree.clone()), found(&["add", "-"], 13));
        },
    );
    with(
        &costs,
        &[ADDITION, COPY, BRANCH, parts].concat(),
        |model, rules| {
            let chosen = chosen(model, rules, tree.clone());
            assert_eq!(chosen, found(&["add", "-"], 13));
        },
    );
}

const GREATER: &str = "select greater\n(geu $a $b)\nOR rd=$dst ra=$a rb=$b\n\n";
const LESS: &str = "select less\n(ltu $a $b)\nAND rd=$dst ra=$a rb=$b\n\n";
const TO_SELECT: &str = "rewrite set\n(ltu $a $b)\n(select (ltu $a $b) 1 0)\n\n";
const FROM_SELECT: &str = "rewrite unset\n(select (ltu $a $b) 1 0)\n(ltu $a $b)\n\n";
const TURN: &str = "rewrite turn\n(select (ltu $a $b) $x $y)\n(select (geu $a $b) $y $x)\n\n";
const TURN_BACK: &str =
    "rewrite turn_back\n(select (geu $a $b) $x $y)\n(select (ltu $a $b) $y $x)\n\n";
const TO_PRODUCT: &str = "rewrite both\n(select (ltu $a $b) $x 0)\n(mul (ltu $a $b) $x)\n\n";
const EXCLUSIVE: &str = "select xor\n(xor $a $b)\nXOR rd=$dst ra=$a rb=$b\n\n";
const BRANCH_GREATER: &str =
    "select branch_geu\n(branch (geu $a $b) @l)\nBGEU ra=$a rb=$b target=@l\n\n";
const BRANCH_NOT_ZERO: &str =
    "select branch_ne\n(branch (ne $a 0) @l)\nBNE ra=$a rb=$a target=@l\n\n";
const LESS_NOT_ZERO: &str =
    "rewrite less_ne\n(branch (ltu $a $b) @l)\n(branch (ne (ltu $a $b) 0) @l)\n\n";
const GREATER_NOT_ZERO: &str =
    "rewrite greater_ne\n(branch (geu $a $b) @l)\n(branch (ne (geu $a $b) 0) @l)\n\n";

fn less(a: &Rc<Tree>, b: &Rc<Tree>) -> Rc<Tree> {
    node(Operation::Compare(Comparison::LessUnsigned), &[a, b])
}

fn choice(condition: &Rc<Tree>, a: &Rc<Tree>, b: &Rc<Tree>) -> Rc<Tree> {
    node(Operation::Select, &[condition, a, b])
}

/// A comparison and a `select` lead to each other. The branch is cheaper than the rule for the
/// comparison, so it wins for both, wherever the search starts.
#[test]
fn a_circle_does_not_change_a_last_resort() {
    let [x, y] = [0, 1].map(|number| Rc::new(register(number)));
    let [zero, one] = [0, 1].map(|number| Rc::new(literal(number)));
    let circle = [TO_SELECT, FROM_SELECT, CONSTANT, COPY, BRANCH, SUBTRACTION].concat();
    // One operand can also be something that has no rule and nothing to do with the circle.
    let other = choice(&less(&y, &x), &x, &y);
    for (operand, others) in [(&y, 0), (&other, 2)] {
        let comparison = || less(&x, operand);
        let select = || choice(&comparison(), &one, &zero);
        for (rules, cost) in [
            // Two values, the branch and the copy.
            ([&circle, LESS].concat(), 4),
            ([LESS, &circle].concat(), 4),
            (circle.clone(), 4),
        ] {
            with(&[("AND", 10)], &rules, |model, rules| {
                let cost = cost + others;
                let cycles = |tree: &Rc<Tree>| chosen_with(model, rules, tree, &[]).unwrap().1;
                assert_eq!(cycles(&comparison()), cost);
                assert_eq!(cycles(&select()), cost);
                for (a, b) in [
                    (comparison(), select()),
                    (select(), comparison()),
                    (select(), select()),
                ] {
                    assert_eq!(cycles(&node(SUB, &[&a, &b])), 2 * cost + 1, "{a:?} {b:?}");
                }
            });
        }
    }
}

/// Each of two operations that only lead to each other takes the cheapest last resort of both.
/// So one more rewrite does not take away the only way, or make it dearer (Q412).
#[test]
fn a_circle_takes_its_cheapest_last_resort() {
    let [x, y] = [0, 1].map(|number| Rc::new(register(number)));
    let [zero, one] = [0, 1].map(|number| Rc::new(literal(number)));
    let comparison = less(&x, &y);
    let select = choice(&comparison, &one, &zero);
    let from_select = [FROM_SELECT, GREATER, EXCLUSIVE, CONSTANT, COPY].concat();
    for (branch, costs, cost) in [
        // Only the comparison has a last resort: the opposite one, a constant and `xor`.
        ("", [("OR", 1), ("BLTU", 1)], 3),
        // The `select` has a branch too, but with its two values and the copy, it costs 4.
        (BRANCH, [("OR", 1), ("BLTU", 1)], 3),
        // Now its branch is the cheapest.
        (BRANCH, [("OR", 9), ("BLTU", 1)], 4),
    ] {
        for rules in [
            [&from_select, TO_SELECT, branch].concat(),
            [TO_SELECT, branch, &from_select].concat(),
        ] {
            with(&costs, &rules, |model, rules| {
                for tree in [&comparison, &select] {
                    let (names, cycles) = chosen_with(model, rules, tree, &[]).unwrap();
                    assert_eq!(cycles, cost, "{tree:?}: {names:?}");
                    let double = node(Operation::Binary(Binary::Xor), &[tree, &x]);
                    let cycles = chosen_with(model, rules, &double, &[]).unwrap().1;
                    assert_eq!(cycles, cost + 1, "{tree:?}");
                }
            });
        }
    }
}

/// The opposite `select` only leads back to this one, so a branch is left as its last resort.
#[test]
fn a_last_resort_that_leads_back_is_skipped() {
    let geu = Operation::Compare(Comparison::GreaterEqualUnsigned);
    let [x, y] = [0, 1].map(|number| Rc::new(register(number)));
    let tree = choice(&node(geu, &[&x, &y]), &x, &y);
    let mut found = vec![];
    for rule in [TURN, ""] {
        with(
            &[],
            &[rule, CONSTANT, COPY, BRANCH].concat(),
            |model, rules| {
                let compiler = Compiler::new(model, rules).unwrap();
                found.push(costs(&compiler, &tree, &[]).cost.unwrap());
            },
        );
    }
    assert_eq!(found[0], found[1]);
}

/// Rules that lead in circles, and some others for the same operations.
const CIRCLES: [&str; 15] = [
    LESS,
    TO_SELECT,
    FROM_SELECT,
    GREATER,
    "select choose\n(select (ltu $a $b) $x $y)\nXOR rd=$t ra=$a rb=$b\n\
         XOR rd=$u ra=$x rb=$y\nXOR rd=$dst ra=$t rb=$u\n\n",
    TURN,
    TURN_BACK,
    "rewrite negate\n(ltu $a $b)\n(xor (geu $a $b) 1)\n\n",
    "rewrite negate_back\n(geu $a $b)\n(xor (ltu $a $b) 1)\n\n",
    "rewrite small\n(ltu $a #c)\nif c < 4 && c > 0\n(select (ltu $a #c) 1 0)\n\n",
    TO_PRODUCT,
    "rewrite mul_back\n(mul (ltu $a $b) $x)\n(select (ltu $a $b) $x 0)\n\n",
    LESS_NOT_ZERO,
    GREATER_NOT_ZERO,
    BRANCH_NOT_ZERO,
];

/// Operations that [`CIRCLES`] are about, of the register 0 and this operand.
fn in_circles(b: &Rc<Tree>) -> [Rc<Tree>; 5] {
    let geu = Operation::Compare(Comparison::GreaterEqualUnsigned);
    let [x, y] = [0, 1].map(|number| Rc::new(register(number)));
    let [zero, one] = [0, 1].map(|number| Rc::new(literal(number)));
    [
        less(&x, b),
        node(geu, &[&x, b]),
        choice(&less(&x, b), &one, &zero),
        choice(&node(geu, &[&x, b]), &x, &zero),
        node(MUL, &[&less(&x, b), &y]),
    ]
}

/// One more correct rewrite never takes away the only way to write something (Q412).
#[test]
fn a_rewrite_takes_no_way_away() {
    let always = [EXCLUSIVE, CONSTANT, COPY];
    let y = Rc::new(register(1));
    let has_way = |rules: &[&str]| {
        let mut found = vec![];
        with(&[], &[rules, &always].concat().concat(), |model, rules| {
            let compiler = Compiler::new(model, rules).unwrap();
            let trees = in_circles(&y).into_iter();
            found.extend(trees.map(|tree| costs(&compiler, &tree, &[]).cost.is_some()));
        });
        found
    };
    let (mut kept, mut lost) = (0, 0);
    for seed in 0..60 {
        let mut rng = StdRng::seed_from_u64(seed);
        let mut some = CIRCLES.to_vec();
        some.retain(|_| rng.random_bool(0.4));
        let with_all = has_way(&some);
        for (place, rule) in some.iter().enumerate() {
            if rule.starts_with("rewrite") {
                let mut others = some.clone();
                others.remove(place);
                for (before, after) in has_way(&others).into_iter().zip(&with_all) {
                    assert!(*after || !before, "{rule}\n{}", others.concat());
                    kept += usize::from(before);
                    lost += usize::from(*after && !before);
                }
            }
        }
    }
    // The rules for branches are missing, so some operations need the rewrite.
    assert!(kept > 100 && lost > 10, "{kept} {lost}");
}

/// What an operation costs does not depend on what is searched around it or before it, also if
/// the rules lead in circles and some operations have no instructions.
#[test]
fn the_place_of_an_operation_changes_nothing() {
    assert!(place_changes_nothing(&CIRCLES, &[]) > 1000);
}

/// Checks this with some of the `rules` and all `others`. Returns how many expressions it asked for.
fn place_changes_nothing(rules: &[&str], others: &[&str]) -> usize {
    let probes = probes();
    let always = [&*probes, EXCLUSIVE, CONSTANT, COPY, BRANCH, SUBTRACTION];
    let always = [&always, others].concat();
    let mut circles = 0;
    for seed in 0..60 {
        let mut rng = StdRng::seed_from_u64(seed);
        let costs = ["AND", "OR", "XOR", "MOV", "BLTU", "LUI", "SUB"]
            .map(|name| (name, rng.random_range(0..9)));
        let some = rules.iter().filter(|_| rng.random_bool(0.5));
        let rules = some.chain(&always).copied().collect::<String>();
        let text = &rules;
        with(&costs, text, |model, rules| {
            let compiler = Compiler::new(model, rules).unwrap();
            let subtraction = u32::from(costs[6].1);
            let cost = |tree: &Rc<Tree>| Some(self::costs(&compiler, tree, &[]).cost?.cycles);
            let y = Rc::new(register(1));
            let zero = Rc::new(literal(0));
            let nested = less(&y, &zero);
            for operand in [&y, &nested] {
                let operations = in_circles(operand);
                // Everything but the product has at least a last resort.
                for operation in &operations[..4] {
                    assert!(
                        cost(operation).is_some(),
                        "{costs:?}\n{operation:?}\n{text}"
                    );
                }
                for a in &operations {
                    for b in &operations {
                        let sum = |(a, b)| a + b + subtraction;
                        let both = cost(a).zip(cost(b)).map(sum);
                        let about = format!("{costs:?}\n{a:?}\n{b:?}\n{text}");
                        assert_eq!(cost(&node(SUB, &[a, b])), both, "{about}");
                        circles += 1;
                    }
                }
            }
            // The same for unknown constants, one of which has another way.
            for tree in in_circles(&Rc::new(Tree::unknown(0))) {
                assert_like_known(&compiler, &tree, &format!("{costs:?}\n{text}"));
            }
        });
    }
    circles
}

/// Rules only for [`assert_like_known`]: each one has a way for one constant.
const PROBED: [i64; 6] = [-1, 0, 1, 2, 3, 9];

fn probes() -> String {
    let places = PROBED.iter().enumerate();
    let rules = places.map(|(place, value)| {
        format!("select probe_{place}\n(shrs {place} #c)\nif c == {value}\nLUI rd=$dst imm=0\n\n")
    });
    rules.collect()
}

/// Each constant is in exactly one case, and costs there what it costs if it is known.
fn assert_like_known(compiler: &Compiler, tree: &Rc<Tree>, about: &str) {
    let known_cost = |known: &Rc<Tree>| costs(compiler, known, &[]).cost;
    assert_costs_like(compiler, tree, about, known_cost);
}

/// The same with the costs of known constants from `known_cost`.
fn assert_costs_like(
    compiler: &Compiler,
    tree: &Rc<Tree>,
    about: &str,
    known_cost: impl Fn(&Rc<Tree>) -> Option<Cost>,
) {
    let is_used = vec![true; compiler.rules().count()];
    let costs_from =
        |tree: &Rc<Tree>, path| compiler.costs(&is_used, tree, &[], None, path).unwrap();
    let cases = costs_from(tree, everything(1));
    for (place, value) in PROBED.into_iter().enumerate() {
        let probe = [literal(place as i64), Tree::unknown(0)];
        let probe = Rc::new(Tree::operation(SRA, probe));
        let has_value = |case: &&Case| {
            let probed = costs_from(&probe, case.path.clone());
            probed.iter().any(|case| case.cost.is_some())
        };
        let found = cases.iter().filter(has_value).map(|case| case.cost);
        let constants = [("c0".to_string(), value)].into_iter().collect();
        let known = known(tree, &constants, &mut []);
        let alone = known_cost(&known);
        assert_eq!(found.collect::<Vec<_>>(), [alone], "{known:?}\n{about}");
    }
}

/// The comparison and the `select` inside the product lead to each other. Alone, the comparison
/// has a last resort, but the `select` has none. So rules cannot write the product, and `$a == 1`
/// takes its own last resort, although the comparison is written first.
#[test]
fn a_last_resort_does_not_depend_on_what_was_written_before() {
    let inside = "rewrite inside\n(eq $a #c)\nif c == 1\n\
                  (mul (ltu $a $a) (select (ltu $a $a) #c 0))\n\n";
    let branch = "select branch_eq\n(branch (eq $a #c) @l)\n\
                  BNE ra=$a rb=$a target=@l\n\n";
    let rules = [inside, branch, TO_SELECT, FROM_SELECT, GREATER, EXCLUSIVE];
    let rules = [&rules.concat(), PRODUCT, CONSTANT, COPY, &probes()].concat();
    with(&[], &rules, |model, rules| {
        let equal =
            |constant| Tree::operation(Operation::Compare(Comparison::Eq), [register(0), constant]);
        // Two constants, the branch and the copy.
        let (_, cycles) = chosen(model, rules, equal(literal(1))).unwrap();
        assert_eq!(cycles, 4);
        let compiler = Compiler::new(model, rules).unwrap();
        assert_like_known(&compiler, &Rc::new(equal(Tree::unknown(0))), "the same");
    });
}

/// These all have a last resort in a circle, and it depends on the constant whether they are in
/// it.
#[test]
fn unknown_constants_cost_the_same_as_known_ones() {
    let [x, y] = [0, 1].map(|number| Rc::new(register(number)));
    let [zero, one] = [0, 1].map(|number| Rc::new(literal(number)));
    let unknown = Rc::new(Tree::unknown(0));
    let geu = Operation::Compare(Comparison::GreaterEqualUnsigned);
    let shifted = "rewrite shifted\n(select (ltu $a $b) $x #c)\nif c > 2\n\
                   (add (select (ltu $a $b) $x 0) #c)\n\n";
    let small = "rewrite small\n(ltu $a #c)\nif c < 4 && c > 0\n(select (ltu $a #c) 1 0)\n\n";
    let any = "rewrite any\n(select (ltu $a $b) #c 0)\n(ltu $a $b)\n\n";
    let nested = less(&y, &unknown);
    for (what, costs, rules, tree) in [
        (
            "only the `select` around the branch has the constant",
            &[][..],
            &[TURN_BACK, TO_PRODUCT, GREATER_NOT_ZERO, BRANCH_NOT_ZERO][..],
            choice(&less(&x, &zero), &zero, &unknown),
        ),
        (
            "the same with a way that is only there for some constants",
            &[],
            &[
                small,
                EXCLUSIVE,
                GREATER,
                LESS_NOT_ZERO,
                FROM_SELECT,
                BRANCH_NOT_ZERO,
            ],
            choice(&less(&x, &one), &unknown, &zero),
        ),
        (
            "the comparison leads back only if the constant is 1",
            &[],
            &[
                TO_SELECT,
                FROM_SELECT,
                TO_PRODUCT,
                GREATER,
                EXCLUSIVE,
                PRODUCT,
            ],
            choice(&node(geu, &[&x, &y]), &zero, &unknown),
        ),
        (
            "the same without another operation between them",
            &[],
            &[FROM_SELECT, any, TO_SELECT, GREATER, EXCLUSIVE],
            choice(&node(geu, &[&x, &y]), &zero, &unknown),
        ),
        (
            "the same with another comparison inside",
            &[],
            &[TO_SELECT, TURN, TO_PRODUCT, GREATER, EXCLUSIVE, PRODUCT],
            choice(&less(&x, &nested), &unknown, &zero),
        ),
        (
            "a branch that is cheaper than the opposite one",
            &[("BLTU", 8), ("LUI", 3)],
            &[FROM_SELECT, TURN, shifted, ADDITION, BRANCH, BRANCH_GREATER],
            choice(&less(&x, &zero), &one, &unknown),
        ),
    ] {
        for more in ["", COPY] {
            let rules = [&rules.concat(), more, CONSTANT, &probes()].concat();
            with(costs, &rules, |model, rules| {
                let compiler = Compiler::new(model, rules).unwrap();
                assert_like_known(&compiler, &tree, what);
            });
        }
    }
}

/// Each rewrite makes the constant smaller by one, and the last operation has instructions.
const CHAIN: &str = "rewrite less\n(shl $a #c)\nif c > 1\n(shl $a #(c - 1))\n\n\
                     select one\n(shl $a 1)\nADD rd=$dst ra=$a rb=$a\n\n";

/// More than 20 rewrites inside each other do not count.
#[test]
fn long_chains_of_rewrites_end_at_the_limit() {
    with(&[], CHAIN, |model, rules| {
        for (distance, expected) in [(1, true), (21, true), (22, false), (31, false)] {
            let tree = Tree::operation(SHL, [register(0), literal(distance)]);
            let expected = expected.then(|| found(&["one"], 1)).flatten();
            assert_eq!(chosen(model, rules, tree), expected, "{distance}");
        }
    });
}

const SUBTRACTION: &str = "select sub\n(sub $a $b)\nSUB rd=$dst ra=$a rb=$b\n\n";
const PRODUCT: &str = "select mul\n(mul $a $b)\nAND rd=$dst ra=$a rb=$b\n\n";

/// The search remembers its results. Two operations that look alike need not cost the same.
#[test]
fn almost_equal_operations_are_not_mixed_up() {
    let [x, y] = [0, 1].map(|number| Rc::new(register(number)));
    let rules = [ADDITION, SHIFT, SUBTRACTION, PRODUCT].concat();
    // Only one of the two shifts has another use.
    with(&[], &rules, |model, rules| {
        let two = Rc::new(literal(2));
        let shifts = [(); 2].map(|()| node(SHL, &[&x, &two]));
        let [first, second] = [0, 1].map(|index| node(ADD, &[&y, &shifts[index]]));
        for (a, b, names) in [
            (&first, &second, ["add", "shift", "add", "mul"]),
            (&second, &first, ["shift", "add", "add", "mul"]),
        ] {
            let chosen = chosen_with(model, rules, &node(MUL, &[a, b]), &shifts[..1]);
            assert_eq!(chosen, found(&names, 4));
        }
    });
    // Only an offset of 0 that is the second operand is left out, and only in an addition that
    // the compiler has made.
    let made = "rewrite first\n(xor $a $b)\n(sub (add $a 0) $b)\n\n\
                rewrite second\n(or $a $b)\n(sub (add 0 $a) $b)\n\n";
    with(&[], &[&rules, CONSTANT, made].concat(), |model, rules| {
        let xor = node(Operation::Binary(Binary::Xor), &[&x, &y]);
        let or = node(Operation::Binary(Binary::Or), &[&x, &y]);
        let zero = Rc::new(literal(0));
        let program = node(SUB, &[&node(ADD, &[&x, &zero]), &y]);
        let with_zero = ["constant", "add", "sub"];
        for (a, b, names) in [
            (&xor, &or, [&["sub"][..], &with_zero].concat()),
            (&or, &xor, [&with_zero, &["sub"][..]].concat()),
            (&xor, &program, [&["sub"][..], &with_zero].concat()),
            (&program, &xor, [&with_zero, &["sub"][..]].concat()),
        ] {
            let chosen = chosen_with(model, rules, &node(MUL, &[a, b]), &[]);
            assert_eq!(chosen, found(&[&names[..], &["mul"]].concat(), 5));
        }
    });
}

/// A rewrite swaps two operands that look alike. Only one of them has another use, so this is
/// another operation, and it costs less.
#[test]
fn operands_with_other_uses_can_change_places() {
    let rules = "select shift_sub\n(sub $a (shl $b #c))\nXORI rd=$dst ra=$b imm=c\n\n\
                 select negate\n(mul $a -1)\nXOR rd=$dst ra=$a rb=$a\n\n\
                 rewrite swap\n(sub $a $b)\n(mul (sub $b $a) -1)\n\n";
    let rules = [SUBTRACTION, SHIFT, rules].concat();
    let shift = |a| Rc::new(Tree::operation(SHL, [register(a), literal(2)]));
    let (first, second) = (shift(0), shift(1));
    let tree = node(SUB, &[&first, &second]);
    with(&[("SLLI", 5)], &rules, |model, rules| {
        let alone = chosen_with(model, rules, &tree, &[]);
        assert_eq!(alone, found(&["shift", "shift_sub"], 6));
        let shared = chosen_with(model, rules, &tree, &[second]);
        assert_eq!(shared, found(&["shift_sub", "negate"], 2));
    });
}

/// The same with one node that is there twice, and an equal one: a rule can name a value twice
/// only if it is the same node.
#[test]
fn a_node_that_is_there_twice_is_not_two_equal_ones() {
    let rules = "rewrite turn\n(sub (add $a $b) $c)\n(sub (add $b $c) $a)\n\n\
                 select twice\n(sub (add $a $a) $b)\nXOR rd=$dst ra=$a rb=$b\n\n";
    let rules = [ADDITION, SUBTRACTION, SHIFT, rules].concat();
    let shift = || Rc::new(Tree::operation(SHL, [register(0), literal(2)]));
    let (one, other) = (shift(), shift());
    // Only after two turns, the addition has the same node twice.
    let tree = node(SUB, &[&node(ADD, &[&one, &other]), &one]);
    with(&[("SUB", 9), ("SLLI", 0)], &rules, |model, rules| {
        let chosen = chosen_with(model, rules, &tree, &[]);
        assert_eq!(chosen, found(&["shift", "shift", "twice"], 1));
    });
}

/// `shifted` and `turn` lead back to a comparison with the constant 0. In the program, this
/// constant is in a register, and in the result of the rewrites it is not. Both are the same
/// operation. The compiler took them for two once, and found another cost. So this test needs
/// `scripts/compare-costs.sh`, which asks the compiler too.
#[test]
fn a_rewrite_leads_back_to_a_constant_in_a_register() {
    let shifted = "rewrite shifted\n(select (ltu $a $b) $x #c)\nif c > 2\n\
                   (add (select (ltu $a $b) $x 0) #c)\n\n";
    let rules = [FROM_SELECT, TURN, shifted, ADDITION, BRANCH, BRANCH_GREATER];
    let rules = [&rules.concat(), COPY, CONSTANT].concat();
    let [zero, one, three] = [0, 1, 3].map(|number| Rc::new(literal(number)));
    let tree = choice(&less(&Rc::new(register(0)), &zero), &one, &three);
    with(&[("LUI", 3), ("BLTU", 8)], &rules, |model, rules| {
        let chosen = chosen_with(model, rules, &tree, &[]);
        // The branch without `shifted`. The search still looks at all rewrites before it.
        assert_eq!(chosen, found(&["constant", "constant", "-"], 11));
    });
    // Here the best way goes through `shifted`, because 3 is dear.
    let small = CONSTANT.replace("constant\n", "small\n");
    let small = small.replace("#c)\n", "#c)\nif c >= 0 && c < 2\n");
    let large = CONSTANT.replace("rd=$dst imm=0", "rd=$t imm=0\nADDI rd=$dst ra=$t imm=0");
    let sum = "select add_constant\n(add $a #c)\nXORI rd=$dst ra=$a imm=c\n\n";
    let circle = [FROM_SELECT, TURN, shifted, BRANCH, BRANCH_GREATER].concat();
    let rules = [&circle, COPY, &small, &large, sum].concat();
    with(&[("ADDI", 9), ("BLTU", 8)], &rules, |model, rules| {
        let chosen = chosen_with(model, rules, &tree, &[]);
        assert_eq!(chosen, found(&["small", "small", "-", "add_constant"], 6));
    });
}

/// A rule can name two constants the same if they are equal. So `(add 5 5)` is one operation,
/// whether it has one constant twice, as after `to_add`, or two, as after `to_sub` and `back`.
/// The compiler took these for two once, and chose `add`, which costs the same. This needs
/// `scripts/compare-costs.sh` too.
#[test]
fn equal_constants_are_the_same_operand() {
    let there = "rewrite to_sub\n(add $a #c)\n(sub $a #(-c))\n\n";
    let back = "rewrite back\n(sub $a #c)\n(add $a #(-c))\n\n";
    let rules = [
        CONSTANT,
        ADDITION,
        there,
        SUBTRACTION,
        back,
        SHIFT_TO_DOUBLE,
    ]
    .concat();
    let shifted = node(SHL, &[&Rc::new(literal(5)), &Rc::new(literal(1))]);
    let tree = node(ADD, &[&Rc::new(register(0)), &shifted]);
    with(&[], &rules, |model, rules| {
        let chosen = chosen_with(model, rules, &tree, &[]);
        assert_eq!(chosen, found(&["constant", "constant", "sub", "add"], 4));
    });
}

/// Asks only the compiler, about an expression with more operations inside each other than it
/// reads. `way` is the right answer with any limit of rewrites, see `expressions::costs`.
///
/// The work list always sees the whole expression. So `cargo test` only checks that the rules
/// can be read, and `scripts/compare-costs.sh` checks the answer.
fn ask_compiler(
    costs: &[(&str, u16)],
    rules: &str,
    tree: &Rc<Tree>,
    shared: &[Rc<Tree>],
    way: &str,
) {
    assert!(!expressions::is_seen(tree));
    with(costs, rules, |model, rules| {
        let compiler = Compiler::new(model, rules).unwrap();
        if let Some(file) = env::var_os("VB_ASKED") {
            let expected = expressions::Expected::default().map(|_| way.to_owned());
            write_expected(Path::new(&file), &compiler, tree, shared, expected);
        }
    });
}

const XOR: Operation = Operation::Binary(Binary::Xor);
const AND: Operation = Operation::Binary(Binary::And);
const AVERAGE: &str =
    "select average\n(avgflooru $a $b)\nOR rd=$x ra=$a rb=$b\nOR rd=$dst ra=$x rb=$b\n\n";

/// Subtracts three registers from an operation. The compiler reads four operations inside each
/// other, so in an operand of the root, `first` has only registers and constants as operands.
fn far_inside(first: &Rc<Tree>) -> Rc<Tree> {
    let registers = [1, 2, 3].map(|number| Rc::new(register(number)));
    let all = registers.iter();
    all.fold(first.clone(), |tree, register| {
        node(SUB, &[&tree, register])
    })
}

/// After `spread`, there are two averages. In one, the second operand is $b, and in the other one
/// $c. Both are the same constant, but in two registers, and `twice` fits both averages. When the
/// compiler still read only the register of a constant so far inside, `twice` fitted one of them,
/// and it once took them for the same operation.
#[test]
fn two_equal_constants_are_in_different_registers() {
    let twice = "select twice\n(avgflooru (xor #a (sub $b $c)) $c)\nORI rd=$dst ra=$b imm=a\n\n";
    let [first, second] = [
        "(avgflooru (xor #a (sub $b $c)) $u)",
        "(avgflooru (xor $p (sub $b $c)) $v)",
    ];
    let numbers = [5, 5, 7, 7].map(|number| Rc::new(literal(number)));
    let [five, other_five, seven, other_seven] = &numbers;
    let difference = || node(SUB, &[five, other_five]);
    let near = node(SUB, &[&node(SUB, &[seven, other_seven]), &difference()]);
    let tree = node(XOR, &[&near, &far_inside(&difference())]);
    for (a, b) in [(first, second), (second, first)] {
        let spread = format!(
            "rewrite spread\n(xor (sub (sub $p #a) (sub $b $c)) \
             (sub (sub (sub (sub $v $u) $x) $y) $z))\n(xor {a} {b})\n\n"
        );
        let rules = [CONSTANT, SUBTRACTION, EXCLUSIVE, AVERAGE, twice, &spread].concat();
        with(&[("SUB", 9)], &rules, |model, rules| {
            let chosen = chosen_with(model, rules, &tree, &numbers[..2]);
            assert_eq!(chosen, found(&["twice", "twice", "xor"], 3));
        });
    }
}

/// After `spread`, there are two averages with the same difference `b - c`. It is read with `b`
/// and `c` as operations that are already calculated. The other operand of the average comes from
/// far inside, and is only a register: that of `c` in the first average, which `twice` needs, and
/// that of `b` in the second one.
///
/// A mark says which calculated operation is in this register. It once counted only operations
/// with a register, but the `and` that `spread` makes has none yet, and $p has one. So `c` in one
/// average and `b` in the other one had the same mark. The compiler took the answer for one
/// average for the other one, and stopped because `twice` did not fit any more. Constants cannot
/// show this, because the compiler always reads them.
#[test]
fn two_operations_are_in_different_registers() {
    let both = "select both\n(and $a $b)\nAND rd=$dst ra=$a rb=$b\n\n";
    let twice = "select twice\n(avgflooru (xor $a (sub $b $c)) $c)\nOR rd=$dst ra=$a rb=$b\n\n";
    let [first, second] = [
        "(avgflooru (xor (and $x $y) (sub $d $e)) $u)",
        "(avgflooru (xor $p (sub $b $c)) $v)",
    ];
    let and = |a, b| node(AND, &[&Rc::new(register(a)), &Rc::new(register(b))]);
    let shared = [and(0, 2), and(1, 3)];
    let difference = || node(SUB, &[&shared[0], &shared[1]]);
    let near = node(
        SUB,
        &[&node(SUB, &[&and(1, 2), &difference()]), &difference()],
    );
    let tree = node(XOR, &[&near, &far_inside(&difference())]);
    for (a, b, way) in [
        (
            first,
            second,
            "16 0 0 32 0 both twice both sub xor average xor",
        ),
        (
            second,
            first,
            "16 0 0 32 0 both sub xor average both twice xor",
        ),
    ] {
        let spread = format!(
            "rewrite spread\n(xor (sub (sub $p (sub $d $e)) (sub $b $c)) \
             (sub (sub (sub (sub $v $u) $x) $y) $z))\n(xor {a} {b})\n\n"
        );
        let rules = [SUBTRACTION, EXCLUSIVE, AVERAGE, both, twice, &spread].concat();
        ask_compiler(&[("SUB", 9)], &rules, &tree, &shared, way);
    }
}

/// `spread` names $c twice, so it is calculated first, or is already in a register. After it, the
/// `xor` is this register at one place, and is still inside $p at the other one. `twice` names
/// both the same. The work list gave $c a new register once, and did not find `twice`.
#[test]
fn a_value_that_a_rewrite_names_twice_keeps_its_register() {
    let twice = "select twice\n(avgflooru (and $a $b) $a)\nOR rd=$dst ra=$a rb=$b\n\n";
    let both = "select both\n(and $a $b)\nAND rd=$dst ra=$a rb=$b\n\n";
    let spread = "rewrite spread\n(sub (sub $p $c) (sub $q $c))\n\
                  (xor (avgflooru $p $c) (avgflooru $q $c))\n\n";
    let rules = [SUBTRACTION, EXCLUSIVE, AVERAGE, both, twice, spread].concat();
    let [r0, r1, r2, r3] = [0, 1, 2, 3].map(|number| Rc::new(register(number)));
    let shared = node(XOR, &[&r2, &r3]);
    let term = |first| node(SUB, &[&node(AND, &[first, &r1]), &shared]);
    let terms = [term(&shared), term(&r0)];
    for [left, right] in [[0, 1], [1, 0]] {
        let tree = node(SUB, &[&terms[left], &terms[right]]);
        with(&[("SUB", 9)], &rules, |model, rules| {
            let chosen = chosen_with(model, rules, &tree, &[shared.clone()]);
            let mut names = vec!["both", "average"];
            names.insert(if left == 0 { 0 } else { 2 }, "twice");
            names.push("xor");
            assert_eq!(chosen, found(&names, 5));
        });
    }
}

/// The compiler reads the same `and` at three places, and at the last one, $v, with registers as
/// operands. So after `spread`, `inner` fits the second operand of one average and only the first
/// one of the other. The compiler took both averages for the same operation once, and stopped
/// because `inner` did not fit any more.
#[test]
fn an_operation_is_read_with_fewer_operands_further_inside() {
    let inner = "select inner\n(avgflooru $x (and $b (xor $c $d)))\nAND rd=$m ra=$b rb=$c\n\
                 OR rd=$dst ra=$x rb=$d\n\n";
    let [first, second] = ["(avgflooru $s $t)", "(avgflooru $u $v)"];
    let [r0, r1, r2] = [0, 1, 2].map(|number| Rc::new(register(number)));
    let and = node(AND, &[&r0, &node(XOR, &[&r1, &r2])]);
    let near = node(SUB, &[&node(SUB, &[&and, &and]), &and]);
    let tree = node(XOR, &[&near, &far_inside(&and)]);
    for (a, b) in [(first, second), (second, first)] {
        let spread = format!(
            "rewrite spread\n(xor (sub (sub $s $t) $u) (sub (sub (sub $v $x) $y) $z))\n\
             (xor {a} {b})\n\n"
        );
        let rules = [CONSTANT, SUBTRACTION, EXCLUSIVE, AVERAGE, inner, &spread].concat();
        let shared = std::slice::from_ref(&and);
        ask_compiler(
            &[("SUB", 9)],
            &rules,
            &tree,
            shared,
            "5 0 0 20 0 inner inner xor",
        );
    }
}

/// Constants do not count for the four operations. The rule for shifts needs one.
#[test]
fn constants_are_read_below_the_last_operation() {
    let [r0, r1] = [0, 1].map(|number| Rc::new(register(number)));
    let shift = node(SHL, &[&r0, &Rc::new(literal(2))]);
    let tree = node(XOR, &[&r1, &far_inside(&shift)]);
    let rules = [SHIFT, SUBTRACTION, EXCLUSIVE].concat();
    with(&[], &rules, |model, rules| {
        let chosen = chosen_with(model, rules, &tree, &[]);
        assert_eq!(chosen, found(&["shift", "sub", "sub", "sub", "xor"], 5));
    });
}

/// A constant can have other uses too, and an equal one can have none.
#[test]
fn equal_constants_are_not_mixed_up() {
    let [shared, alone] = [(); 2].map(|()| Rc::new(literal(5)));
    let sum = |a, b: &Rc<Tree>| node(ADD, &[&Rc::new(register(a)), b]);
    let rules = [ADDITION, PRODUCT, CONSTANT].concat();
    with(&[], &rules, |model, rules| {
        for (a, b, names) in [
            (&shared, &alone, ["add", "constant", "add", "mul"]),
            (&alone, &shared, ["constant", "add", "add", "mul"]),
        ] {
            let tree = node(MUL, &[&sum(0, a), &sum(1, b)]);
            let chosen = chosen_with(model, rules, &tree, std::slice::from_ref(&shared));
            assert_eq!(chosen, found(&names, 4));
        }
    });
}

/// The rules are in the order in which the compiler inserts their instructions, also if an
/// equal operation with swapped operands comes first.
#[test]
fn the_order_of_operands_stays() {
    let [x, y] = [0, 1].map(|number| Rc::new(register(number)));
    let shift = node(SHL, &[&x, &Rc::new(literal(2))]);
    let difference = node(SUB, &[&x, &y]);
    let one = node(ADD, &[&shift, &difference]);
    let other = node(ADD, &[&difference, &shift]);
    let rules = [ADDITION, SHIFT, SUBTRACTION, PRODUCT].concat();
    with(&[], &rules, |model, rules| {
        let names = [["shift", "sub", "add"], ["sub", "shift", "add"]];
        for (a, b, [first, second]) in [(&one, &other, names), (&other, &one, [names[1], names[0]])]
        {
            let chosen = chosen_with(model, rules, &node(MUL, &[a, b]), &[]);
            let names = [&first[..], &second, &["mul"]].concat();
            assert_eq!(chosen, found(&names, 7));
        }
    });
}

/// An addition of the program is calculated, also with an offset of 0. If something else uses
/// it, it costs nothing.
#[test]
fn an_offset_of_zero_in_the_program_is_not_left_out() {
    let [x, y] = [0, 1].map(|number| Rc::new(register(number)));
    let shift = node(SHL, &[&x, &Rc::new(literal(2))]);
    let sum = node(ADD, &[&shift, &Rc::new(literal(0))]);
    let tree = node(SUB, &[&sum, &y]);
    let add_constant = "select add_constant\n(add $a #c)\nADDI rd=$dst ra=$a imm=c\n\n";
    let rules = [add_constant, SHIFT, SUBTRACTION].concat();
    with(&[], &rules, |model, rules| {
        let chosen = |shared| chosen_with(model, rules, &tree, shared);
        assert_eq!(chosen(&[]), found(&["shift", "add_constant", "sub"], 3));
        assert_eq!(chosen(&[sum.clone()]), found(&["sub"], 1));
    });
}

/// A value in a register costs nothing, also after a rewrite, unless the result must be in a
/// certain register.
#[test]
fn a_value_in_a_register_costs_nothing() {
    let nothing = "rewrite nothing\n(sub $a 0)\n$a\n\n";
    let rules = [nothing, COPY, SHIFT, SUBTRACTION].concat();
    let tree = Rc::new(Tree::operation(SUB, [register(0), literal(0)]));
    let value = Rc::new(register(0));
    with(&[], &rules, |model, rules| {
        assert_eq!(chosen_with(model, rules, &tree, &[]), found(&[], 0));
        assert_eq!(chosen_with(model, rules, &value, &[]), found(&[], 0));
        // The rewrite can also lead to a part of the program that something else uses.
        let shift = Rc::new(Tree::operation(SHL, [register(0), literal(2)]));
        let tree = node(SUB, &[&shift, &Rc::new(literal(0))]);
        assert_eq!(chosen_with(model, rules, &tree, &[]), found(&["shift"], 1));
        assert_eq!(
            chosen_with(model, rules, &tree, std::slice::from_ref(&shift)),
            found(&[], 0)
        );

        let compiler = Compiler::new(model, rules).unwrap();
        let certain = Some(compiler.representatives()[0]);
        for (tree, shared) in [(&value, None), (&tree, Some(&shift))] {
            let shared: Vec<_> = shared.into_iter().cloned().collect();
            let is_used = vec![true; rules.rules.len()];
            let cases = compiler.costs(&is_used, tree, &shared, certain, everything(0));
            let [case] = &cases.unwrap()[..] else {
                panic!("nothing differs");
            };
            assert_eq!(case.cost.unwrap().cycles, 1, "a copy");
        }
    });
}

/// The same operation can have a way that needs too many rewrites only inside of others.
#[test]
fn the_limit_for_rewrites_counts_those_around_an_operation() {
    let around = "rewrite around\n(sub $a (add $b $c))\n(xor $a $b)\n\n\
                  select xor\n(xor $a $b)\nXOR rd=$dst ra=$a rb=$b\n\n";
    let rules = [CHAIN, around, ADDITION, SUBTRACTION, PRODUCT].concat();
    with(&[("SUB", 5)], &rules, |model, rules| {
        let sum = Tree::operation(ADD, [register(1), register(2)]);
        for (distance, inner, cycles) in [
            (20, &["one", "xor"][..], 2),
            (21, &["one", "add", "sub"], 7),
        ] {
            let long = Tree::operation(SHL, [register(0), literal(distance)]);
            let inside = Tree::operation(SUB, [long.clone(), sum.clone()]);
            assert_eq!(chosen(model, rules, inside.clone()), found(inner, cycles));
            for (product, names) in [
                (
                    [inside.clone(), long.clone()],
                    [inner, &["one", "mul"]].concat(),
                ),
                ([long, inside], [&["one"], inner, &["mul"]].concat()),
            ] {
                let chosen = chosen(model, rules, Tree::operation(MUL, product));
                assert_eq!(chosen, found(&names, cycles + 2), "{distance}");
            }
        }
    });
}

/// Here the rule for the `select` leads to a comparison that needs one rewrite too many. So the
/// comparison has no way there, and the `select` takes its last resort. Alone, the comparison
/// has a way, so its own last resort does not count.
#[test]
fn the_limit_for_rewrites_leaves_the_last_resort() {
    let chain = "rewrite less\n(ltu $a #c)\nif c > 1\n(ltu $a #(c - 1))\n\n\
                 select one\n(ltu $a 1)\nAND rd=$dst ra=$a rb=$a\n\n";
    let masked = "rewrite masked\n(select (ltu $a $b) $x $y)\n(xor (ltu $a $b) $x)\n\n";
    let rules = [chain, masked, EXCLUSIVE, CONSTANT, COPY, BRANCH].concat();
    let [x, y] = [0, 1].map(|number| Rc::new(register(number)));
    with(&[], &rules, |model, rules| {
        // The constant, the branch and the copy.
        for (limit, cycles) in [(20, 2), (21, 3)] {
            let comparison = less(&x, &Rc::new(literal(limit)));
            assert_eq!(
                chosen_with(model, rules, &comparison, &[]),
                found(&["one"], 1)
            );
            let tree = choice(&comparison, &x, &y);
            let (_, found) = chosen_with(model, rules, &tree, &[]).expect("there is a branch");
            assert_eq!(found, cycles, "{limit}");
        }
    });
}

/// Every rewrite makes the expression larger, and could go on forever.
#[test]
fn growing_expressions_end() {
    for growing in [
        "(sub (add $a $b) 0)",
        "(sub (shl $a 1) (shl $b 2))",
        "(add (sub (sub $a $b) 1) (sub 2 (sub $a $b)))",
    ] {
        let grow = format!("rewrite grow\n(sub $a $b)\n{growing}\n\n");
        let others = [ADDITION, SHIFT, CONSTANT].concat();
        let tree = Tree::operation(SUB, [register(0), register(1)]);
        for text in [
            format!("{grow}{SUBTRACTION}{others}"),
            format!("{SUBTRACTION}{others}{grow}"),
        ] {
            with(&[("SUB", 9)], &text, |model, rules| {
                let chosen = chosen(model, rules, tree.clone());
                assert_eq!(chosen, found(&["sub"], 9), "{growing}");
            });
        }
        with(&[], &format!("{grow}{others}"), |model, rules| {
            assert_eq!(chosen(model, rules, tree.clone()), None, "{growing}");
        });
    }
}

/// Two rewrites make the same operation larger in different ways, so there are far too many
/// expressions, although no rewrite is more than 20 deep. The work list then has no answer.
/// Only [`Compiler::costs`] searches again with few rewrites inside each other.
#[test]
fn a_search_with_too_many_steps_uses_few_rewrites() {
    let grow = "rewrite shift_both\n(sub $a $b)\n(sub (shl $a 1) (shl $b 2))\n\n\
                rewrite add_one\n(sub $a $b)\n(sub (add $a 1) (add $b 1))\n\n";
    let rules = [grow, SUBTRACTION, ADDITION, SHIFT, CONSTANT].concat();
    with(&[("SUB", 9)], &rules, |model, rules| {
        assert_eq!(chosen_at_limit(model, rules, SUB), found(&["sub"], 9));
        assert_only_open(
            model,
            rules,
            "`sub`",
            "`add`",
            "took more than 1000000 steps",
        );
    });
}

/// The same if the first operand gets deeper with each rewrite.
#[test]
fn a_search_that_is_too_deep_uses_few_rewrites() {
    let deeper = format!("{}$a{}", "(add ".repeat(20), " 1)".repeat(20));
    let deeper = format!("rewrite deeper\n(sub $a $b)\n(sub {deeper} $b)\n\n");
    let rules = [&*deeper, SUBTRACTION, ADDITION, CONSTANT].concat();
    with(&[("SUB", 9)], &rules, |model, rules| {
        assert_eq!(chosen_at_limit(model, rules, SUB), found(&["sub"], 9));
        assert_only_open(model, rules, "`sub`", "`add`", "inside each other");
    });
}

/// These two follow each other in too many orders.
const ADD_AND_SUB: &str = "rewrite sub_add\n(sub $a $b)\n(add (add $a (xor $b -1)) 1)\n\n\
                           rewrite add_sub\n(add $a $b)\n(sub $a (sub 0 $b))\n\n";

/// After a limit, the cases still have each constant exactly once, also if one search splits
/// them further than the one before it.
#[test]
fn few_rewrites_keep_the_cases_of_constants() {
    let add_large = "select add_large\n(add $a #c)\nif c > 1\nADDI rd=$dst ra=$a imm=c\n\n";
    let to_xor = "rewrite to_xor\n(add $a #c)\nif c == 9\n(xor $a 3)\n\n";
    let xor_three = "select xor_three\n(xor $a 3)\nXORI rd=$dst ra=$a imm=3\n\n";
    let rules = [ADD_AND_SUB, to_xor, ADDITION, add_large, xor_three];
    let rules = [&rules.concat(), EXCLUSIVE, CONSTANT, &probes()].concat();
    with(&[("ADDI", 2), ("ADD", 3)], &rules, |model, rules| {
        let compiler = Compiler::new(model, rules).unwrap();
        let is_used = vec![true; rules.rules.len()];
        let known_cost = |known: &Rc<Tree>| {
            let cases = compiler.costs(&is_used, known, &[], None, everything(0));
            cases.unwrap()[0].cost
        };
        let add = |constant| Rc::new(Tree::operation(ADD, [register(0), constant]));
        // The least cost for each of the three kinds of constants.
        for (constant, cycles) in [(9, 1), (2, 2), (1, 4)] {
            let cost = known_cost(&add(literal(constant))).unwrap();
            assert_eq!(cost.cycles, cycles, "{constant}");
        }
        assert_costs_like(
            &compiler,
            &add(Tree::unknown(0)),
            "at the limit",
            known_cost,
        );
    });
}

/// Each search with few rewrites finds the one instruction.
#[test]
fn few_rewrites_need_few_steps() {
    let add_constant = "select add_constant\n(add $a #c)\nADDI rd=$dst ra=$a imm=c\n\n";
    let rules = [ADD_AND_SUB, ADDITION, add_constant, EXCLUSIVE, CONSTANT].concat();
    with(&[], &rules, |model, rules| {
        assert_eq!(chosen_at_limit(model, rules, ADD), found(&["add"], 1));
        let compiler = Compiler::new(model, rules).unwrap();
        let tree = Rc::new(Tree::operation(ADD, [register(0), register(1)]));
        let is_used = vec![true; rules.rules.len()];
        for most in FEW_REWRITES {
            compiler.set_limits(1000, most);
            let cases = compiler.costs(&is_used, &tree, &[], None, everything(0));
            let case = cases.unwrap().remove(0);
            let expected = expressions::expected_costs(&compiler, &case);
            assert!(expected.ends_with(" add"), "{most}: {expected}");
            assert_eq!(case.cost.unwrap().cycles, 1, "{most}: {expected}");
        }
    });
}

/// The search calls itself for each operation inside another one. Before its stack is full, it
/// gives up (Q418), in all ways that it can go deeper. These are too deep without any rewrite,
/// so there is no answer.
#[test]
fn deep_expressions_have_no_answer() {
    type Wrap = fn(&Rc<Tree>) -> Rc<Tree>;
    fn x() -> Rc<Tree> {
        Rc::new(register(0))
    }
    let branches = [CONSTANT, COPY, BRANCH].concat();
    let opposite = [CONSTANT, COPY, GREATER, EXCLUSIVE].concat();
    let circle = [BRANCH, TO_SELECT, FROM_SELECT, TURN, TURN_BACK, &*opposite].concat();
    let cases: [(&str, Wrap); 6] = [
        (ADDITION, |tree| node(ADD, &[tree, &x()])),
        (&[ADDITION, SHIFT].concat(), |tree| {
            let shift = [register(1), Tree::unknown(0)];
            node(ADD, &[tree, &Rc::new(Tree::operation(SHL, shift))])
        }),
        (&branches, |tree| choice(&less(&x(), &x()), tree, &x())),
        (&branches, |tree| less(&x(), tree)),
        (&opposite, |tree| less(&x(), tree)),
        (&circle, |tree| less(&x(), tree)),
    ];
    for (rules, wrap) in cases {
        let has_answer = |count: usize| {
            with_enough_stack(|| {
                let mut found = false;
                with(&[], rules, |model, rules| {
                    let compiler = Compiler::new(model, rules).unwrap();
                    let is_used = vec![true; rules.rules.len()];
                    let tree = (0..count).fold(x(), |tree, _| wrap(&tree));
                    let answer = compiler.costs(&is_used, &tree, &[], None, everything(1));
                    match answer {
                        Ok(cases) => found = cases.iter().any(|case| case.cost.is_some()),
                        Err(NoCosts::Undecided(why)) => {
                            assert!(why.contains("inside each other"), "{why}");
                        }
                        Err(NoCosts::Failed(why)) => panic!("{why}"),
                    }
                });
                found
            })
        };
        assert!(has_answer(60), "{rules}");
        assert!(!has_answer(250), "{rules}");
    }
}

/// The operations of a constant that rewrites make are steps too (Q413). So the search for a
/// rule that is never used gives up, and there is no warning (Q423). The search has few steps
/// apart from these.
#[test]
fn growing_constants_are_steps() {
    let hidden =
        "select hidden\n(mul $a #c)\nif c == 3\nXOR rd=$t ra=$a rb=$a\nXOR rd=$dst ra=$t rb=$a\n\n";
    let times = "select times\n(mul $a #c)\nXOR rd=$dst ra=$a rb=$a\n\n";
    let longer = "(".repeat(20) + "c" + &*" * 3)".repeat(20);
    for (constant, is_found) in [("c * 3", true), (&*longer, false)] {
        let grow = format!("rewrite grow\n(mul $a #c)\n(mul $a #({constant}))\n\n");
        with(&[], &[hidden, times, &grow].concat(), |model, rules| {
            let compiler = Compiler::new(model, rules).unwrap();
            let index = compiler.rules().position(|rule| rule.name == "hidden");
            let why = compiler.why_hidden(index.unwrap()).unwrap();
            assert_eq!(why.is_some(), is_found, "{constant}: {why:?}");
        });
    }
}

/// A rewrite that names its constant twice doubles the expression of it each time. So the
/// size of one constant has a limit too (Q503).
#[test]
fn a_constant_that_is_too_large_has_no_answer() {
    for (constant, has_answer) in [("c * 3", true), ("c + c", false)] {
        let rules = format!(
            "rewrite grow\n(mul $a #c)\n(mul $a #({constant}))\n\n\
             select times\n(mul $a #c)\nXOR rd=$dst ra=$a rb=$a\n\n"
        );
        with(&[], &rules, |model, rules| {
            let compiler = Compiler::new(model, rules).unwrap();
            let tree = Rc::new(Tree::operation(MUL, [register(0), Tree::unknown(0)]));
            let answer = compiler.costs(&[true; 2], &tree, &[], None, everything(1));
            if has_answer {
                assert!(answer.unwrap().iter().all(|case| case.cost.is_some()));
            } else {
                assert_only_undecided(&compiler, answer, "a constant with more than 1000");
            }
        });
    }
}

/// Every product becomes two others, until the constant is large enough. For each
/// one, this looks at five operations and tries four rules. Both count as steps.
#[test]
fn a_rule_that_is_tried_is_a_step() {
    for (end, has_answer) in [(100_000, true), (150_000, false)] {
        let rules = format!(
            "rewrite two\n(mul $a #c)\nif c < {end}\n\
             (add (mul $a #(c * 2)) (mul $a #(c * 2 + 1)))\n\n\
             select one\n(mul $a #c)\nif c >= {end}\nXOR rd=$dst ra=$a rb=$a\n\n{ADDITION}"
        );
        with(&[], &rules, |model, rules| {
            let compiler = Compiler::new(model, rules).unwrap();
            let is_used = vec![true; rules.rules.len()];
            let tree = Rc::new(Tree::operation(MUL, [register(0), literal(1)]));
            let answer = compiler.costs(&is_used, &tree, &[], None, everything(0));
            assert_eq!(answer.is_ok(), has_answer, "{end}");
        });
    }
}

/// Both orders of the operands have the same registers here, but each one fits for other
/// constants.
#[test]
fn an_order_for_other_constants_is_tried() {
    let rules = "rewrite shifts\n(xor (shl $a 3) (shl $a 5))\n(sub $a $a)\n\n\
                 select probe\n(shrs #c #d)\nif c == 3 && d == 5 || c == 5 && d == 3\n\
                 LUI rd=$dst imm=0\n\n";
    with(&[], &[rules, SUBTRACTION].concat(), |model, rules| {
        let compiler = Compiler::new(model, rules).unwrap();
        let is_used = vec![true; rules.rules.len()];
        let [c, d] = [0, 1].map(|number| Rc::new(Tree::unknown(number)));
        let probe = node(SRA, &[&c, &d]);
        let cases = compiler.costs(&is_used, &probe, &[], None, everything(2));
        let mut both = cases.unwrap();
        both.retain(|case| case.cost.is_some());
        assert_eq!(both.len(), 1);
        let x = Rc::new(register(0));
        let [a, b] = [c, d].map(|distance| node(SHL, &[&x, &distance]));
        let tree = node(Operation::Binary(Binary::Xor), &[&a, &b]);
        let cases = compiler.costs(&is_used, &tree, &[], None, both.remove(0).path);
        for case in cases.unwrap() {
            assert_ne!(case.cost, None, "{:?}", case.path.example());
        }
    });
}

/// The rewrite matches its own result, in both orders each time. So there would be twice as many
/// expressions after each of the 20 rewrites.
#[test]
fn an_order_that_changes_nothing_takes_no_steps() {
    let rules = "rewrite eq\n(eq $a $b)\n(eq (xor $a $b) 0)\n\n\
                 select eq_zero\n(eq $a 0)\nAND rd=$dst ra=$a rb=$a\n\n\
                 select xor\n(xor $a $b)\nXOR rd=$dst ra=$a rb=$b\n\n\
                 select sub\n(sub $a $b)\nSUB rd=$dst ra=$a rb=$b\n\n";
    with(
        &[],
        &[rules, ADDITION, CONSTANT].concat(),
        |model, rules| {
            let compiler = Compiler::new(model, rules).unwrap();
            let [x, y] = [0, 1].map(|number| Rc::new(register(number)));
            let [sum, difference] = [ADD, SUB].map(|operation| node(operation, &[&x, &y]));
            // The first order wins, so the values are calculated in the order of the program.
            for (a, b, first) in [
                (&sum, &difference, ["add", "sub"]),
                (&difference, &sum, ["sub", "add"]),
            ] {
                let tree = node(Operation::Compare(Comparison::Eq), &[a, b]);
                let names: Vec<_> = compiler.rules().map(|rule| &*rule.name).collect();
                let used = costs(&compiler, &tree, &[]).used;
                let used: Vec<_> = used.iter().map(|rule| names[rule.unwrap()]).collect();
                assert_eq!(used, [first[0], first[1], "xor", "eq_zero"]);
            }
        },
    );
}

/// The compiler leaves out `$a + 0`, but not `0 + $a`, so here the order decides.
#[test]
fn an_order_that_changes_an_offset_is_tried() {
    let rules = "rewrite to_sum\n(xor $a $b)\n(and (add $a $b) 7)\n\n\
                 select and\n(and $a #c)\nif c == 7\nAND rd=$dst ra=$a rb=$a\n\n";
    with(&[], rules, |model, rules| {
        let [x, zero] = [Rc::new(register(0)), Rc::new(literal(0))];
        for operands in [[&x, &zero], [&zero, &x]] {
            let tree = node(Operation::Binary(Binary::Xor), &operands);
            let chosen = chosen(model, rules, (*tree).clone());
            assert_eq!(chosen, found(&["and"], 1), "{tree:?}");
        }
    });
}

/// The value of `$a` is calculated once, and the one of `$b` and `$c` twice. So the order
/// decides, although the results look the same.
#[test]
fn an_order_that_changes_what_is_calculated_twice_is_tried() {
    let rules = "rewrite products\n(xor (sub $a $a) (sub $b $c))\n\
                 (add (mul $a $a) (mul $b $c))\n\n\
                 select mul\n(mul $a $b)\nAND rd=$dst ra=$a rb=$b\n\n\
                 select or\n(or $a $b)\nOR rd=$dst ra=$a rb=$b\n\n\
                 select and\n(and $a $b)\nXOR rd=$dst ra=$a rb=$b\n\n";
    with(&[("OR", 9)], &[rules, ADDITION].concat(), |model, rules| {
        let compiler = Compiler::new(model, rules).unwrap();
        let [x, y] = [0, 1].map(|number| Rc::new(register(number)));
        let [cheap, expensive] = [Binary::And, Binary::Or]
            .map(|operation| node(Operation::Binary(operation), &[&x, &y]))
            .map(|value| node(SUB, &[&value, &value]));
        for operands in [[&cheap, &expensive], [&expensive, &cheap]] {
            let tree = node(Operation::Binary(Binary::Xor), &operands);
            let cost = costs(&compiler, &tree, &[]).cost.unwrap();
            assert_eq!(cost.cycles, 9 + 2 + 3, "{tree:?}");
        }
    });
}

/// Real rules never reach the limit of steps for the expressions that they are for, and always
/// have a way for them.
#[test]
fn hand_written_rules_have_costs_for_their_patterns() {
    for isa in common::all() {
        isa.with(|model| {
            let name = &model.machine.name;
            let text = fs::read_to_string(common::hand_written::rule_file(name)).unwrap();
            let rules = RuleSet::parse(model, &text).unwrap();
            let compiler = Compiler::new(model, &rules).unwrap();
            let is_used = vec![true; rules.rules.len()];
            let mut compared = 0;
            for rule in &rules.rules {
                let mut names = Names::default();
                let Some(tree) = names.tree(&rule.pattern) else {
                    continue;
                };
                let path = everything(names.constants.len());
                let cases = compiler.costs(&is_used, &tree, &[], None, path);
                let cases = cases.unwrap_or_else(|error| panic!("{name} {}: {error:?}", rule.name));
                let has_way = |case: &Case| case.cost.is_some();
                assert!(cases.iter().all(has_way), "{name} {}", rule.name);
                compared += 1;
            }
            assert!(compared > 40, "{name}: {compared}");
        });
    }
}

/// The names of a pattern, by the number of their register or of their unknown constant.
#[derive(Default)]
struct Names {
    registers: Vec<String>,
    constants: Vec<String>,
}

impl Names {
    /// An expression that the pattern matches. None for symbols, labels and certain registers.
    fn tree(&mut self, pattern: &Node) -> Option<Rc<Tree>> {
        let number = |names: &mut Vec<String>, name: &String| {
            let known = names.iter().position(|known| known == name);
            known.unwrap_or_else(|| {
                names.push(name.clone());
                names.len() - 1
            })
        };
        Some(Rc::new(match pattern {
            Node::Operation(operation, operands) => {
                let operands = operands.iter().map(|operand| self.tree(operand));
                Tree::Operation(*operation, operands.collect::<Option<_>>()?)
            }
            Node::Register(name) => register(number(&mut self.registers, name) as u32),
            Node::Constant(name) => Tree::unknown(number(&mut self.constants, name)),
            Node::Number(number) => literal(number.evaluate(&Constants::new()).unwrap()),
            _ => return None,
        }))
    }
}

/// Four products with a quarter of the constant, so one operation can become millions.
const QUARTER: &str = "rewrite quarter\n(mul $a #c)\nif c > 3 && (c & 3) == 0\n\
                       (add (add (mul $a #(c >> 2)) (mul $a #(c >> 2)))\
                        (add (mul $a #(c >> 2)) (mul $a #(c >> 2))))\n\n\
                       select one\n(mul $a 1)\nXOR rd=$dst ra=$a rb=$a\n\n";

/// The instructions for this are too many to list, and still easy to count.
#[test]
fn huge_results_need_little_memory() {
    with(&[], &[ADDITION, QUARTER].concat(), |model, rules| {
        let compiler = Compiler::new(model, rules).unwrap();
        for (bits, cycles) in [(4, 31), (28, (1 << 29) - 1)] {
            let tree = Rc::new(Tree::operation(MUL, [register(0), literal(1 << bits)]));
            let case = costs(&compiler, &tree, &[]);
            assert_eq!(case.cost.unwrap().cycles, cycles);
            let names: Vec<_> = compiler.rules().map(|rule| &*rule.name).collect();
            let first = case.used.iter().take(4).map(|rule| names[rule.unwrap()]);
            assert_eq!(first.collect::<Vec<_>>(), ["one", "one", "add", "one"]);
        }
    });
}

/// There is no answer for this reason, and that says nothing about anything else.
fn assert_only_undecided(
    compiler: &Compiler,
    answer: Result<Vec<Case>, NoCosts>,
    reason: &str,
) -> String {
    let NoCosts::Undecided(error) = answer.unwrap_err() else {
        panic!("another entry can still have an answer");
    };
    assert!(error.contains(reason), "{error}");
    // The list has no answer for any entry if this is one.
    assert_eq!(compiler.failure(), None);
    error
}

/// A cost that is too large is an error, and never a small number.
#[test]
fn a_cost_that_is_too_large_has_no_answer() {
    let huge = "rewrite huge\n(sub $a $b)\n(mul (xor $a $b) 268435456)\n\n";
    let exclusive = "select xor\n(xor $a $b)\nXOR rd=$dst ra=$a rb=$b\n\n";
    let rules = [ADDITION, QUARTER, exclusive, huge].concat();
    with(&[("XOR", 100)], &rules, |model, rules| {
        let compiler = Compiler::new(model, rules).unwrap();
        let tree = Rc::new(Tree::operation(SUB, [register(0), register(1)]));
        let is_used = vec![true; rules.rules.len()];
        let answer = compiler.costs(&is_used, &tree, &[], None, everything(0));
        let error = assert_only_undecided(&compiler, answer, "cost too much to count");
        assert_only_open(model, rules, "`sub`", "`xor`", &error);
    });
}

/// Only the first entry has no answer, for this reason. The second one is covered.
fn assert_only_open(model: &TargetModel, rules: &RuleSet, open: &str, covered: &str, reason: &str) {
    let list = WorkList::new(model, rules).unwrap();
    let entry = |name| list.entries.iter().find(|entry| entry.name == name);
    assert_eq!(entry(covered).unwrap().state, State::Covered);
    let entry = entry(open).unwrap();
    assert_eq!(entry.state, State::Open);
    assert!(entry.problem.as_ref().unwrap().contains(reason));
}

const LARGE: &str = "
select constant
(value #c)
LUI rd=$t imm=zext(c >> 16, 16)
ORI rd=$dst ra=$t imm=c & 0xffff
";

/// Rules for [`the_least_cost_is_that_of_all_ways`], with many ways for each operation, also
/// in circles and with conditions on constants.
const MANY: &str = "
select constant_small
(value #c)
if c >= -4 && c < 5
LUI rd=$zero imm=0
ADDI rd=$dst ra=$zero imm=c

select add
(add $a $b)
ADD rd=$dst ra=$a rb=$b

select add_constant
(add $a #c)
if c >= -8 && c < 8
ADDI rd=$dst ra=$a imm=c

rewrite constant_last
(add $a #c)
(sub $a #(-c))

select sub
(sub $a $b)
SUB rd=$dst ra=$a rb=$b

rewrite sub_constant
(sub $a #c)
(add $a #(-c))

select add_sub
(add $a (sub $b $c))
XOR rd=$t ra=$a rb=$b
SUB rd=$dst ra=$t rb=$c

select shl
(shl $a #c)
SLLI rd=$dst ra=$a shamt=c

rewrite double
(add $a $a)
(shl $a 1)

rewrite nothing
(sub $a 0)
$a

rewrite not_double
(shl $a 1)
(add $a $a)

select shift_add
(add $a (shl $b #c))
if c < 4
SLLI rd=$t ra=$b shamt=c
OR rd=$dst ra=$t rb=$a

rewrite triple
(mul $a 3)
(add (shl $a 1) $a)

select mul
(mul $a $b)
AND rd=$dst ra=$a rb=$b
";

struct Random {
    rng: StdRng,
    /// How many unknown constants there are so far, and at most.
    unknown: usize,
    most_unknown: usize,
}

impl Random {
    fn operand(&mut self, depth: usize) -> Tree {
        match self.rng.random_range(0..10) {
            0..3 if self.unknown == self.most_unknown => {
                let numbers = [-70_000, -9, -8, -4, -1, 0, 0, 1, 1, 3, 4, 5, 7, 8, 65_536];
                literal(numbers.into_iter().choose(&mut self.rng).unwrap())
            }
            0..3 => {
                self.unknown += 1;
                Tree::unknown(self.unknown - 1)
            }
            3..7 if depth > 0 => self.operation(depth - 1),
            _ => register(self.rng.random_range(0..2)),
        }
    }

    fn operation(&mut self, depth: usize) -> Tree {
        let operations = [ADD, ADD, SUB, SHL, MUL];
        let operation = operations.into_iter().choose(&mut self.rng).unwrap();
        let first = self.operand(depth);
        let second = match operation {
            // Only shifts by constants have rules.
            SHL => literal(self.rng.random_range(0..6)),
            _ => self.operand(depth),
        };
        Tree::operation(operation, [first, second])
    }

    /// Some of the operations and constants inside.
    fn shared(&mut self, tree: &Rc<Tree>, found: &mut Vec<Rc<Tree>>) {
        let Tree::Operation(_, operands) = &**tree else {
            return;
        };
        for operand in operands {
            if !matches!(**operand, Tree::Value(_)) && self.rng.random_bool(0.3) {
                found.push(operand.clone());
            }
            self.shared(operand, found);
        }
    }
}

/// The tree with these numbers instead of the unknown constants, and the same nodes of it.
fn known(tree: &Rc<Tree>, constants: &Constants, shared: &mut [Rc<Tree>]) -> Rc<Tree> {
    let new = match &**tree {
        Tree::Operation(operation, operands) => {
            let operands = operands.iter();
            let operands = operands.map(|operand| known(operand, constants, shared));
            Rc::new(Tree::Operation(*operation, operands.collect()))
        }
        Tree::Constant(number) => Rc::new(literal(number.evaluate(constants).unwrap())),
        _ => tree.clone(),
    };
    for part in shared {
        if Rc::ptr_eq(part, tree) {
            *part = new.clone();
        }
    }
    new
}

/// The least cost of all ways, one by one, is the cost that the search finds, for unknown
/// constants and for known ones.
#[test]
fn the_least_cost_is_that_of_all_ways() {
    let instructions = [
        "LUI", "ORI", "ADD", "ADDI", "SUB", "XOR", "SLLI", "OR", "AND",
    ];
    let (mut compared, mut cases_in_all, mut partial) = (0, 0, 0);
    for seed in 0..SEEDS {
        let mut rng = StdRng::seed_from_u64(seed);
        let costs = instructions.map(|name| (name, rng.random_range(0..5)));
        // Without the first rule, some expressions have a way only for some constants.
        let large = if seed % 3 == 0 { "" } else { LARGE };
        with(&costs, &[large, MANY].concat(), |model, rules| {
            let compiler = Compiler::new(model, rules).unwrap();
            let is_used = vec![true; rules.rules.len()];
            let every = EveryWay::new(model, rules);
            for index in 0..TREES {
                let mut random = Random {
                    rng: StdRng::seed_from_u64(rng.random()),
                    unknown: 0,
                    // They need the solver, which takes nearly all of the time.
                    most_unknown: if index % 8 == 0 { 2 } else { 0 },
                };
                let tree = Rc::new(random.operation(3));
                let mut shared = vec![];
                random.shared(&tree, &mut shared);
                let path = everything(random.unknown);
                let cases = compiler
                    .costs(&is_used, &tree, &shared, None, path)
                    .unwrap();
                cases_in_all += cases.len();
                let is_none = |case: &Case| case.cost.is_none();
                partial += usize::from(cases.iter().any(is_none) && !cases.iter().all(is_none));
                let mut seen = BTreeSet::new();
                for case in cases {
                    let mut examples: BTreeSet<_> = case.path.examples().cloned().collect();
                    assert!(examples.is_disjoint(&seen), "some are in two cases");
                    seen.append(&mut examples);
                    for example in case.path.examples().take(EXAMPLES) {
                        let mut shared = shared.clone();
                        let tree = known(&tree, example, &mut shared);
                        let all = every.costs(&tree, &shared, REWRITES);
                        let about = || format!("{tree:?}\n{costs:?}\n{shared:?}");
                        assert_eq!(case.cost, all.first().copied(), "{}", about());
                        let alone = self::costs(&compiler, &tree, &shared);
                        assert_eq!(alone.cost, case.cost, "{}", about());
                        let sum = alone.cost.map(|_| sum(&compiler, &alone));
                        assert_eq!(alone.cost, sum, "{}", about());
                        compared += 1;
                    }
                }
            }
        });
    }
    println!("{compared} expressions, {cases_in_all} cases, {partial} with a way in some");
    assert!(compared > 1000 && cases_in_all > 1000 && partial > 10);
}

const SEEDS: u64 = 12;
const TREES: usize = 80;
/// How many constants are tried for each case.
const EXAMPLES: usize = 3;
/// More rewrites inside each other never make these expressions cheaper.
const REWRITES: usize = 6;

/// What the rules that write an expression cost.
fn sum(compiler: &Compiler, case: &Case) -> Cost {
    let decoder = compiler.model.machine.isa.decode_index();
    let rules: Vec<_> = compiler.rules().collect();
    let used = case.used.iter().map(|rule| rules[rule.unwrap()]);
    let costs = used.map(|rule| rule.priority(compiler.model, &decoder).unwrap().cost);
    costs.fold(Cost::default(), |all, one| all.checked_add(one).unwrap())
}
