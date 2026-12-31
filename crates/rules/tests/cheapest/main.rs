//! The cheapest way to write a whole expression.
//!
//! The rules here are never proved, and most are wrong: only their patterns and the costs of
//! their instructions count. Each rule has an instruction of its own, so that a test can
//! choose what it costs.
#[path = "../common/mod.rs"]
mod common;
mod every_way;

use std::rc::Rc;

use isa_spec::{
    cost::{CostTable, cycles},
    machine::Machine,
};
use model::TargetModel;
use rand::{RngExt, SeedableRng, rngs::StdRng, seq::IteratorRandom};
use rules::{
    RuleSet,
    compiler::{Case, Compiler, Register, Tree, everything},
    cost::Cost,
    number::{Constants, Number},
    operation::{Binary, Comparison, Operation},
};

use every_way::EveryWay;

const SUB: Operation = Operation::Binary(Binary::Sub);
const ADD: Operation = Operation::Binary(Binary::Add);
const SHL: Operation = Operation::Binary(Binary::ShiftLeft);
const MUL: Operation = Operation::Binary(Binary::Mul);

/// The toy ISA, whose instructions cost 1, except for these.
fn with_costs(costs: &[(&str, u16)]) -> Machine {
    let (mut machine, _) = common::toymin();
    let names: Vec<_> = machine
        .isa
        .instructions
        .iter()
        .map(|i| i.name.clone())
        .collect();
    for (known, _) in costs {
        assert!(
            names.iter().any(|name| name.eq_ignore_ascii_case(known)),
            "{known}"
        );
    }
    let rows = names.into_iter().map(|name| {
        let mut known = costs.iter();
        let known = known.find(|(other, _)| other.eq_ignore_ascii_case(&name));
        (
            vec![name],
            cycles(known.map_or(1, |(_, cost)| *cost)).into(),
        )
    });
    machine.costs = vec![CostTable {
        processor: "a test".into(),
        rows: rows.collect(),
    }];
    machine
}

/// Calls the test with a model of the toy ISA with these costs, and these rules.
fn with(costs: &[(&str, u16)], text: &str, test: impl FnOnce(&TargetModel, &RuleSet)) {
    let machine = with_costs(costs);
    let (_, abi) = common::toymin();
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
        .costs(&is_used, tree, shared, everything(0))
        .unwrap();
    assert_eq!(cases.len(), 1);
    cases.remove(0)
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
    let names: Vec<_> = compiler.rules().map(|rule| rule.name.clone()).collect();
    let used = case.used.iter();
    let used = used.map(|rule| rule.map_or("-".into(), |rule| names[rule].clone()));
    Some((used.collect(), case.cost?.cycles))
}

fn found(names: &[&str], cycles: u32) -> Option<(Vec<String>, u32)> {
    Some((names.iter().map(|name| (*name).into()).collect(), cycles))
}

const ADDITION: &str = "select add\n(add $a $b)\nADD rd=$dst ra=$a rb=$b\n\n";
const SHIFT: &str = "select shift\n(shl $a #c)\nSLLI rd=$dst ra=$a shamt=c\n\n";
const SHIFT_AND_ADD: &str = "select shift_add\n(add $a (shl $b #c))\nXORI rd=$dst ra=$b imm=c\n\n";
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

/// Without a rule of its own, a `select` costs its values, the branch and a copy. It never
/// wins against a rule, however much that costs.
#[test]
fn a_select_by_branch_is_the_last_resort() {
    let copy = "select copy\n(copy $a)\nMOV rd=$dst ra=$a\n\n";
    let branch = "select branch\n(branch (ltu $a $b) @l)\nBLTU ra=$a rb=$b target=@l\n\n";
    let parts = "select parts\n(select (ltu $a $b) $x $y)\nXOR rd=$t ra=$a rb=$b\n\
                 XOR rd=$u ra=$x rb=$y\nXOR rd=$dst ra=$t rb=$u\n\n";
    let less = Operation::Compare(Comparison::LessUnsigned);
    let condition = Tree::operation(less, [register(0), register(1)]);
    let sum = Tree::operation(ADD, [register(2), register(3)]);
    let tree = Tree::operation(Operation::Select, [condition, sum, register(2)]);
    let costs = [("BLTU", 5), ("MOV", 7), ("XOR", 100)];
    with(
        &costs,
        &[ADDITION, copy, branch].concat(),
        |model, rules| {
            assert_eq!(chosen(model, rules, tree.clone()), found(&["add", "-"], 13));
        },
    );
    with(
        &costs,
        &[ADDITION, copy, branch, parts].concat(),
        |model, rules| {
            let chosen = chosen(model, rules, tree.clone());
            assert_eq!(chosen, found(&["add", "parts"], 301));
        },
    );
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
    let tree = |operation, a: &Rc<Tree>, b: &Rc<Tree>| {
        Rc::new(Tree::Operation(operation, vec![a.clone(), b.clone()]))
    };
    let rules = [ADDITION, SHIFT, SUBTRACTION, PRODUCT].concat();
    // Only one of the two shifts has another use.
    with(&[], &rules, |model, rules| {
        let two = Rc::new(literal(2));
        let shifts = [(); 2].map(|()| tree(SHL, &x, &two));
        let [first, second] = [0, 1].map(|index| tree(ADD, &y, &shifts[index]));
        for (a, b, names) in [
            (&first, &second, ["add", "shift", "add", "mul"]),
            (&second, &first, ["shift", "add", "add", "mul"]),
        ] {
            let chosen = chosen_with(model, rules, &tree(MUL, a, b), &shifts[..1]);
            assert_eq!(chosen, found(&names, 4));
        }
    });
    // Only an offset of 0 that is the second operand is left out.
    let zero = "select zero\n(value 0)\nLUI rd=$dst imm=0\n\n";
    with(&[], &[&rules, zero].concat(), |model, rules| {
        let zero = Rc::new(literal(0));
        let sums = [tree(ADD, &x, &zero), tree(ADD, &zero, &x)];
        let [without, with] = sums.map(|sum| tree(SUB, &sum, &y));
        for (a, b, names) in [
            (&without, &with, ["sub", "zero", "add", "sub", "mul"]),
            (&with, &without, ["zero", "add", "sub", "sub", "mul"]),
        ] {
            let chosen = chosen_with(model, rules, &tree(MUL, a, b), &[]);
            assert_eq!(chosen, found(&names, 5));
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

/// Every rewrite makes the expression larger, and could go on forever.
#[test]
fn growing_expressions_end() {
    let constant = "select constant\n(value #c)\nLUI rd=$dst imm=0\n\n";
    for growing in [
        "(sub (add $a $b) 0)",
        "(sub (shl $a 1) (shl $b 2))",
        "(add (sub (sub $a $b) 1) (sub 2 (sub $a $b)))",
    ] {
        let grow = format!("rewrite grow\n(sub $a $b)\n{growing}\n\n");
        let others = [ADDITION, SHIFT, constant].concat();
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

/// Rules for [`the_least_cost_is_that_of_all_ways`], with many ways for each operation, also
/// in circles and with conditions on constants.
const MANY: &str = "
select constant
(value #c)
LUI rd=$t imm=zext(c >> 16, 16)
ORI rd=$dst ra=$t imm=c & 0xffff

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

    /// Some of the operations inside.
    fn shared(&mut self, tree: &Rc<Tree>, found: &mut Vec<Rc<Tree>>) {
        let Tree::Operation(_, operands) = &**tree else {
            return;
        };
        for operand in operands {
            if matches!(**operand, Tree::Operation(..)) && self.rng.random_bool(0.3) {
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
    let (mut compared, mut cases_in_all) = (0, 0);
    for seed in 0..SEEDS {
        let mut rng = StdRng::seed_from_u64(seed);
        let costs = instructions.map(|name| (name, rng.random_range(0..5)));
        with(&costs, MANY, |model, rules| {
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
                let cases = compiler.costs(&is_used, &tree, &shared, path).unwrap();
                cases_in_all += cases.len();
                for case in cases {
                    for example in case.path.examples().take(EXAMPLES) {
                        let mut shared = shared.clone();
                        let tree = known(&tree, example, &mut shared);
                        let all = every.costs(&tree, &shared, REWRITES);
                        let about = || format!("{tree:?}\n{costs:?}\n{shared:?}");
                        assert_eq!(case.cost, all.first().copied(), "{}", about());
                        let alone = self::costs(&compiler, &tree, &shared);
                        assert_eq!(alone.cost, case.cost, "{}", about());
                        assert_eq!(alone.cost, Some(sum(&compiler, &alone)), "{}", about());
                        compared += 1;
                    }
                }
            }
        });
    }
    println!("{compared} expressions, {cases_in_all} cases");
    assert!(compared > 1000 && cases_in_all > 1000);
}

const SEEDS: u64 = 12;
const TREES: usize = 80;
/// How many constants are tried for each case.
const EXAMPLES: usize = 3;
/// More rewrites inside each other never make these expressions cheaper.
const REWRITES: usize = 4;

/// What the rules that write an expression cost.
fn sum(compiler: &Compiler, case: &Case) -> Cost {
    let decoder = compiler.model.machine.isa.decode_index();
    let rules: Vec<_> = compiler.rules().collect();
    let used = case.used.iter().map(|rule| rules[rule.unwrap()]);
    let costs = used.map(|rule| rule.priority(compiler.model, &decoder).unwrap().cost);
    costs.fold(Cost::default(), |all, one| all + one)
}
