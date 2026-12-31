//! Compares the work list's copy of the compiler, `crates/rules/src/compiler.rs`,
//! with the compiler. Random operations and constants must get the same rules in
//! both, or none in both. The searches for the cheapest way must agree too.
use std::{
    collections::{BTreeSet, HashMap},
    rc::Rc,
};

use ::rules::{
    compiler::{Case, Compiler, Free, Register, Tree, everything},
    number::{Constants, Number},
    operation::{Binary, Comparison, OPERATIONS, Operation},
};
use emit::names;
use model::TargetModel;
use rand::{RngExt, SeedableRng, rngs::StdRng, seq::IteratorRandom};

use crate::{
    expressions::{self, Printed, costs, expected_costs, is_constant, is_seen, numbers, reused},
    rules::{self, RuleNumbers},
    test_rules,
    tools::{Run, Tools},
};

const ADD: Operation = Operation::Binary(Binary::Add);
const TREES: usize = 400;
/// Limits of steps that some larger expressions reach.
const STEPS: [usize; 3] = [10, 30, 100];
/// The same for operations inside each other.
const DEPTHS: [usize; 3] = [3, 5, 8];
/// How many of these there are more, see [`Trees::shared`].
const SHARED: usize = 200;
/// How many registers the operations share.
const REGISTERS: u32 = 3;
/// How often each tree gets random constants.
const CONSTANTS: usize = 3;
/// How often an operand becomes one that the tree already has, in a second version of a
/// tree.
const REUSED: f64 = 0.3;
/// How often one is a border of common conditions. Few others are near one.
const BORDERS: f64 = 0.7;

/// Makes trees with unknown constants.
struct Trees {
    rng: StdRng,
    /// Operations that can be a part of others.
    inside: Vec<Operation>,
    constants: usize,
    borders: Vec<i64>,
}

impl Trees {
    fn number(&mut self) -> i64 {
        match self.rng.random_bool(BORDERS) {
            true => *self.borders.iter().choose(&mut self.rng).unwrap(),
            false => rules::random_constant(&mut self.rng),
        }
    }

    fn constant(&mut self) -> Tree {
        self.constants += 1;
        Tree::unknown(self.constants - 1)
    }

    fn operand(&mut self, depth: usize) -> Tree {
        match self.rng.random_range(0..10) {
            0..3 => self.constant(),
            3..7 if depth > 0 => self.part(depth - 1, |_| true),
            _ => Tree::Value(Register::Virtual(self.rng.random_range(0..REGISTERS))),
        }
    }

    fn part(&mut self, depth: usize, is_allowed: fn(Operation) -> bool) -> Tree {
        let allowed = self.inside.iter().copied().filter(|o| is_allowed(*o));
        let operation = allowed.choose(&mut self.rng).unwrap();
        self.operation(operation, depth)
    }

    fn operation(&mut self, operation: Operation, depth: usize) -> Tree {
        if operation == Operation::Value {
            return match self.rng.random() {
                true => self.constant(),
                false => Tree::Symbol,
            };
        }
        let operands = 0..operation.operands();
        let mut operands: Vec<_> = operands.map(|_| self.operand(depth)).collect();
        if matches!(operation, Operation::Branch | Operation::Select) {
            operands[0] = self.part(depth, |o| matches!(o, Operation::Compare(_)));
        }
        if operation == Operation::Branch {
            operands[1] = Tree::Label;
        }
        Tree::operation(operation, operands)
    }

    /// A tree for the rewrites `select_by_parts`, `select_shl_by_parts` and
    /// `select_once`, or nearly. The compiler calculates some of its values before the
    /// others, so that no rule takes them into its instructions.
    fn shared(&mut self) -> Tree {
        let shift = Operation::Binary(Binary::ShiftLeft);
        let number = |number| Tree::constant(Number::Literal(number)).unwrap();
        let tag = *[340, 342, 343].iter().choose(&mut self.rng).unwrap();
        let test = self.operand(2);
        let first = self.operand(1);
        let second = match self.rng.random_bool(0.7) {
            true => self.operation(shift, 1),
            false => self.operand(1),
        };
        let test = Tree::operation(Operation::Binary(Binary::Xor), [test, number(tag)]);
        let (comparison, compared, values) = match self.rng.random_range(0..3) {
            0 => (
                Comparison::GreaterSigned,
                [number(0), test],
                [first, second],
            ),
            1 => (
                Comparison::GreaterEqualSigned,
                [test, number(0)],
                [second, first],
            ),
            _ => (Comparison::LessSigned, [test, number(0)], [first, second]),
        };
        let condition = Tree::operation(Operation::Compare(comparison), compared);
        let [first, second] = values;
        Tree::operation(Operation::Select, [condition, first, second])
    }

    /// The tree with one of its values also in other places.
    fn reuse(&mut self, tree: &Tree) -> Tree {
        let mut values = vec![];
        let mut open = vec![tree];
        while let Some(tree) = open.pop() {
            if let Tree::Operation(_, operands) = tree {
                values.extend(operands.iter().filter(|o| ***o != Tree::Label));
                open.extend(operands.iter().map(|operand| &**operand));
            }
        }
        match values.into_iter().choose(&mut self.rng) {
            Some(value) => (*self.with_reused(&Rc::new(tree.clone()), value, true)).clone(),
            None => tree.clone(),
        }
    }

    fn with_reused(&mut self, tree: &Rc<Tree>, value: &Rc<Tree>, is_root: bool) -> Rc<Tree> {
        if Rc::ptr_eq(tree, value) {
            return tree.clone();
        }
        // Nothing can be a part of itself.
        if !is_root && !has(tree, value) && self.rng.random_bool(REUSED) {
            return value.clone();
        }
        let Tree::Operation(operation, operands) = &**tree else {
            return tree.clone();
        };
        let is_condition =
            |index| index == 0 && matches!(operation, Operation::Branch | Operation::Select);
        let is_compared = matches!(**value, Tree::Operation(Operation::Compare(_), _));
        let operands = operands.iter().enumerate().map(|(index, operand)| {
            let must_stay = **operand == Tree::Label || is_condition(index) && !is_compared;
            self.with_reused(operand, value, must_stay)
        });
        Rc::new(Tree::Operation(*operation, operands.collect()))
    }
}

fn has(tree: &Rc<Tree>, value: &Rc<Tree>) -> bool {
    Rc::ptr_eq(tree, value)
        || matches!(&**tree, Tree::Operation(_, operands) if operands.iter().any(|o| has(o, value)))
}

/// The tree with these numbers instead of the unknown constants, simplified like
/// LLVM does it.
fn known(tree: &Tree, constants: &Constants) -> Tree {
    match tree {
        Tree::Operation(operation, operands) => {
            let operands = operands.iter().map(|operand| {
                let operand = known(operand, constants);
                match &operand {
                    Tree::Operation(ADD, terms) if is_constant(&terms[1], 0) => (*terms[0]).clone(),
                    _ => operand,
                }
            });
            let operands: Vec<_> = operands.collect();
            match (operation, &*operands) {
                // `Operations.cpp` does this one, also at the root.
                (Operation::Binary(Binary::And), [value, one])
                    if is_constant(one, 1)
                        && matches!(value, Tree::Operation(Operation::Compare(_), _)) =>
                {
                    value.clone()
                }
                _ => Tree::operation(*operation, operands),
            }
        }
        Tree::Constant(number) => {
            Tree::Constant(Number::Literal(number.evaluate(constants).unwrap()))
        }
        other => other.clone(),
    }
}

/// The cheapest way to write a tree without unknown constants. Its parts with several uses
/// may be in a register already.
fn cheapest(compiler: &Compiler, tree: &Rc<Tree>, reused: &[Rc<Tree>]) -> Case {
    let is_used = vec![true; compiler.rules().count()];
    let cases = compiler.costs(&is_used, tree, reused, None, everything(0));
    let [case] = <[_; 1]>::try_from(cases.unwrap()).unwrap();
    case
}

/// The instructions of the rules that write a tree. One that LLVM needs twice can be there
/// once, if two operands are equal.
fn instructions(compiler: &Compiler, case: &Case) -> BTreeSet<String> {
    let model = compiler.model;
    let mut all = BTreeSet::new();
    for used in case.used.iter() {
        let Some(index) = used else {
            all.insert("P_SELECT".into());
            continue;
        };
        let rule = compiler.rules().nth(index).unwrap();
        if rule.is_pseudo(model) {
            all.insert(names::pseudo(&rule.name));
            continue;
        }
        let forms = rule.steps().iter().map(|step| step.form);
        all.extend(forms.map(|form| names::opcode(model.syntax.forms[form].form)));
    }
    all
}

/// The instructions of each function, or none if LLVM could not select them all.
fn selected(output: &str, numbers: &RuleNumbers) -> Vec<Option<BTreeSet<String>>> {
    let functions = output.split("\nname:").skip(1);
    let read = |function: &str| {
        let (properties, body) = function.split_once("\nbody:").unwrap();
        let mut properties = properties.lines();
        if properties.any(|line| line.starts_with("failedISel:") && line.ends_with("true")) {
            return None;
        }
        let lines = body.lines().map(str::trim).filter(|line| {
            !line.is_empty()
                && !["bb.", "...", "---", "|", "successors:"]
                    .iter()
                    .any(|s| line.starts_with(s))
        });
        let opcodes = lines.map(|line| {
            if let Some((rule, _)) = numbers.rule_in(line) {
                return names::pseudo(rule);
            }
            let instruction = line.split_once(" = ").map_or(line, |(_, right)| right);
            instruction.split(' ').next().unwrap().to_owned()
        });
        let is_ours = |opcode: &String| !["COPY", "JUMP"].contains(&&**opcode);
        Some(opcodes.filter(is_ours).collect())
    };
    functions.map(read).collect()
}

/// What the compiler selects for each of these trees, as functions in LLVM's text, and
/// what it prints about their costs.
fn select<'a>(
    model: &TargetModel,
    tools: &Tools,
    file: &str,
    trees: impl Iterator<Item = &'a Tree>,
) -> Run {
    select_with(model, tools, file, trees, &[])
}

/// The same with more options.
fn select_with<'a>(
    model: &TargetModel,
    tools: &Tools,
    file: &str,
    trees: impl Iterator<Item = &'a Tree>,
    more: &[&str],
) -> Run {
    let role = &model.abi.registers.roles;
    let result = role.iter().find(|role| model.is_allocatable(role.register));
    let result = names::register(result.unwrap());
    let functions = trees.map(|tree| {
        let tree = Rc::new(tree.clone());
        expressions::function(&tree, &reused(&tree))
    });
    let input = tools.write(file, &expressions::module(functions, &result));
    let options = expressions::options(&model.names.triple);
    let options = options.iter().map(|option| &**option);
    let options = options.chain(more.iter().copied()).chain(["-o", "-"]);
    let run = tools.llc(&options.collect::<Vec<_>>(), &input);
    assert!(run.success, "{}", run.errors);
    run
}

/// Which rules of [`test_rules::NESTED`] must apply to a register with these constants
/// added, from the inside to the outside, and what each of them adds.
fn nested_rules(constants: &[i64]) -> Vec<(usize, i64)> {
    let Some((_, inside)) = constants.split_last() else {
        return vec![];
    };
    for index in 0..test_rules::NESTED.len() {
        let count = if index == 5 { 3 } else { 2 };
        // For fewer constants, one `ADDI` for each is cheaper than the two of such a rule. With
        // as many as `ADDI`s, the rule that covers more of the program wins.
        let Some(others) = constants.len().checked_sub(count) else {
            continue;
        };
        let (rest, own) = constants.split_at(others);
        let holds = match (index, own) {
            (0, [c, _]) => *c == 45,
            (1, [_, d]) => *d == 46,
            (2, [c, d]) => *c == 47 && (50..=60).contains(d),
            (3, [d, _]) => *d == 48,
            (4, [c, _]) => *c == 49,
            (5, [c, d, e]) => *c == 21 && *d >= 22 && *e == 23,
            _ => unreachable!("a rule without its condition here"),
        };
        let sum = own.iter().sum::<i64>();
        // `ADDI` has 8 bits for its signed number.
        if holds && (-128..128).contains(&(sum - test_rules::nested_mark(index))) {
            let mut rules = nested_rules(rest);
            rules.push((index, sum));
            return rules;
        }
    }
    nested_rules(inside)
}

/// A rule must apply only if its condition holds, also for constants that are not in the
/// outermost operation. Otherwise, a program would be wrong.
pub fn check_nested_conditions(isa: &str, model: &TargetModel, tools: &Tools) {
    if !rules::has_test_rules(isa) {
        println!("only {} has rules for this", test_rules::ISA);
        return;
    }
    // The constants from the inside to the outside. None is as small as the marks of the
    // rules.
    let inner = [44, 45, 46, 47, 48, 49, 50, 45 - 128, 45 + 128, 45 + 65536];
    let outer = [
        44,
        45,
        46,
        47,
        49,
        50,
        55,
        60,
        61,
        46 - 128,
        46 + 128,
        46 + 65536,
    ];
    let mut cases = vec![];
    for c in inner {
        cases.extend(outer.map(|d| vec![c, d]));
    }
    for c in [20, 21, 22, 23] {
        for d in [21, 22, 23, 80] {
            cases.extend([21, 22, 23, 24].map(|e| vec![c, d, e]));
        }
    }
    let trees = cases.iter().map(|constants| {
        let register = Tree::Value(Register::Virtual(0));
        constants.iter().fold(register, |tree, number| {
            let number = Tree::constant(Number::Literal(*number)).unwrap();
            Tree::operation(ADD, [tree, number])
        })
    });
    let trees: Vec<_> = trees.collect();
    let output = select(model, tools, "nested-conditions.mir", trees.iter()).output;
    let functions: Vec<_> = output.split("\nname:").skip(1).collect();
    assert_eq!(functions.len(), cases.len());
    let mut forms = model.syntax.forms.iter().map(|form| form.form);
    let addition = forms.find(|form| form.name == "ADDI").unwrap();
    let addition = format!(" {} ", names::opcode(addition));
    let mut used = [0; test_rules::NESTED.len()];
    let mut unused = 0;
    for (constants, function) in cases.iter().zip(functions) {
        let lines = function.lines().filter(|line| line.contains(&addition));
        // The last number of each instruction. Flags can follow.
        let numbers = lines.map(|line| {
            let words = line.split(", ").filter_map(|word| word.trim().parse().ok());
            words.last().unwrap()
        });
        let numbers: Vec<i64> = numbers.collect();
        // Each rule has two of these instructions, and the second one says which rule it is.
        let mut found = vec![];
        for (position, number) in numbers.iter().enumerate() {
            let mark = (0..used.len()).find(|index| test_rules::nested_mark(*index) == *number);
            if let Some(index) = mark {
                assert!(position > 0, "{constants:?}:\n{function}");
                found.push((index, numbers[position - 1] + number));
                used[index] += 1;
            }
        }
        assert_eq!(found, nested_rules(constants), "{constants:?}:\n{function}");
        unused += usize::from(found.is_empty());
    }
    println!(
        "how often each rule applied: {used:?}, and none in {unused} of {} cases",
        cases.len()
    );
    assert!(used.iter().all(|count| *count > 0), "{used:?}");
    assert!(unused > 0);
}

/// The search remembers its answers. It must not take one for another expression in which a
/// rule names a value twice, but finds two different ones.
pub fn check_remembered(isa: &str, model: &TargetModel, tools: &Tools) {
    if !rules::has_test_rules(isa) {
        println!("only {} has rules for this", test_rules::ISA);
        return;
    }
    let binary = |operation, a: &Rc<Tree>, b: &Rc<Tree>| {
        Rc::new(Tree::Operation(
            Operation::Binary(operation),
            [a, b].map(Rc::clone).into(),
        ))
    };
    let number = |number| Rc::new(Tree::constant(Number::Literal(number)).unwrap());
    let [a, b] = [0, 1].map(|index| Rc::new(Tree::Value(Register::Virtual(index))));
    let c = number(5);
    // The compiler reads `c` as a constant at one place, and only its register inside `c & b`,
    // which is before or after it.
    let mut trees = vec![];
    for is_first in [false, true] {
        let term = |first| {
            let masked = binary(Binary::And, first, &b);
            let [x, y] = match is_first {
                true => [&c, &masked],
                false => [&masked, &c],
            };
            let average = binary(Binary::AverageFloorUnsigned, x, y);
            binary(Binary::ShiftLeft, &average, &number(3))
        };
        // Only the first one is an average of `c & b` and `c`.
        let terms = [&c, &a].map(term);
        for [left, right] in [[0, 1], [1, 0]] {
            let difference = binary(Binary::Sub, &terms[left], &terms[right]);
            trees.push((*binary(Binary::And, &difference, &b)).clone());
        }
    }
    let (set, _) = test_rules::all_rules(model);
    let compiler = Compiler::new(model, &set).unwrap();
    for (index, tree) in trees.iter().enumerate() {
        let run = select(model, tools, "remembered.mir", [tree].into_iter());
        let found = costs(&run.errors)["f0"].way;
        let tree = Rc::new(tree.clone());
        let expected = expected_costs(&compiler, &cheapest(&compiler, &tree, &reused(&tree)));
        assert_eq!(found, expected, "tree {index}");
        // One shift shows that the rewrite was used, which has no instructions of its own.
        for rule in ["test_average", "test_average_twice", "shl_constant"] {
            let count = found.split(' ').filter(|name| *name == rule).count();
            assert_eq!(count, 1, "tree {index}: {found}");
        }
    }
}

/// The operands of an operation in registers, as in the work list.
fn alone(operation: Operation) -> Tree {
    let register = |index| Tree::Value(Register::Virtual(index as u32));
    let mut operands: Vec<_> = (0..operation.operands()).map(register).collect();
    if matches!(operation, Operation::Branch | Operation::Select) {
        operands[0] = Tree::operation(
            Operation::Compare(Comparison::LessSigned),
            [register(3), register(4)],
        );
    }
    if operation == Operation::Branch {
        operands[1] = Tree::Label;
    }
    Tree::operation(operation, operands)
}

/// The constants of a tree, each as a tree of its own.
fn constants_of(tree: &Tree) -> Vec<Tree> {
    match tree {
        Tree::Operation(_, operands) => operands.iter().flat_map(|o| constants_of(o)).collect(),
        Tree::Constant(_) => vec![tree.clone()],
        _ => vec![],
    }
}

/// The compiler must select each expression whose operations it can select one by one, also
/// if a limit is so small that the search only just finds a way for each of those. The
/// work list says no more about larger expressions.
pub fn check_limits(isa: &str, model: &TargetModel, tools: &Tools) {
    let set = rules::read(isa, model);
    let compiler = Compiler::new(model, &set).unwrap();
    let is_used = vec![true; set.rules.len()];
    let is_covered = |operation: &Operation| {
        let answer = compiler.has_way(&is_used, alone(*operation), 0);
        answer.unwrap().failed.is_empty()
    };
    let roots = OPERATIONS.iter().map(|(_, operation, _)| *operation);
    let roots = roots.filter(|o| ![Operation::Copy, Operation::Value].contains(o));
    let covered: Vec<_> = roots.filter(is_covered).collect();
    let is_inside = |o: &Operation| o.has_value() && !matches!(o, Operation::Load { .. });
    let mut trees = Trees {
        rng: StdRng::seed_from_u64(31),
        inside: covered.iter().copied().filter(is_inside).collect(),
        constants: 0,
        borders: rules::border_constants(),
    };
    let larger = covered.iter().cycle().take(TREES).map(|root| {
        trees.constants = 0;
        let tree = trees.operation(*root, 3);
        let numbers = (0..trees.constants).map(|index| {
            let Tree::Constant(Number::Constant(name)) = Tree::unknown(index) else {
                unreachable!("it is a constant");
            };
            (name, trees.number())
        });
        let numbers = numbers.collect();
        known(&tree, &numbers)
    });
    let larger: Vec<_> = larger.collect();
    let constants = larger.iter().flat_map(constants_of);
    let single: Vec<_> = covered
        .iter()
        .copied()
        .map(alone)
        .chain(constants)
        .collect();

    let cheapest = select(model, tools, "no-limit.mir", larger.iter());
    let cheapest = costs(&cheapest.errors);
    for limit in ["steps", "rewrites", "depth"] {
        let run = |trees: &[Tree], number: usize| {
            let option = format!("-{}-test-cost-{limit}={number}", model.names.triple);
            let file = format!("limit-{limit}.mir");
            let run = select_with(model, tools, &file, trees.iter(), &[&option]);
            let found = selected(&run.output, RuleNumbers::get(isa, model));
            assert_eq!(found.len(), trees.len());
            let missing = found.iter().zip(trees).filter(|(found, _)| found.is_none());
            let missing: Vec<_> = missing.map(|(_, tree)| tree.clone()).collect();
            (missing, run)
        };
        let number = (0..1000).find(|number| run(&single, *number).0.is_empty());
        let number = number.expect("a limit that is enough for each operation");
        let (missing, run) = run(&larger, number);
        assert!(missing.is_empty(), "with {number} {limit}: {missing:?}");
        let costs = costs(&run.errors);
        let again = costs.values().filter(|found| found.way.is_empty()).count();
        println!(
            "with {number} {limit}, {again} of {} expressions need a search for one operation alone",
            larger.len()
        );
        assert!(again > 0, "no expression reaches the limit");
        // A cheaper way than the cheapest one would have a wrong cost.
        let (mut dearer, mut most) = (0, 1.0_f64);
        for (function, found) in &costs {
            let Some(found) = numbers(found.way) else {
                continue;
            };
            let best = numbers(cheapest[function].way).unwrap();
            assert!(
                best <= found,
                "with {number} {limit}, {function}: {best:?} {found:?}"
            );
            dearer += usize::from(best < found);
            most = most.max(f64::from(found[0].max(1)) / f64::from(best[0].max(1)));
        }
        println!(
            "with {number} {limit}, {dearer} others are not the cheapest, at most {most:.1} times the cycles"
        );
    }
    check_few_rewrites(model, tools, &compiler, &larger);
}

/// After the limit of steps or of depth, the compiler searches again with few rewrites inside
/// each other. Each of these searches must agree with the work list, and the cheapest way must
/// win. With the real rules, no way is cheaper than without a limit.
fn check_few_rewrites(model: &TargetModel, tools: &Tools, compiler: &Compiler, trees: &[Tree]) {
    let triple = &model.names.triple;
    let run = |options: &[Option<String>]| {
        let options: Vec<_> = options.iter().flatten().map(String::as_str).collect();
        select_with(model, tools, "few-rewrites.mir", trees.iter(), &options).errors
    };
    let all = expressions::all_options(triple).map(|option| run(&[option]));
    let all = all.each_ref().map(|errors| costs(errors));
    for (index, tree) in trees.iter().enumerate().filter(|(_, tree)| is_seen(tree)) {
        let tree = Rc::new(tree.clone());
        let expected = expressions::all_expected(compiler, &tree, &reused(&tree));
        let found = all.each_ref().map(|costs| costs[&*format!("f{index}")].way);
        assert_eq!(found, expected, "f{index}: {tree:?}");
    }
    let print = |limit: &str, limited: &HashMap<&str, Printed>, over: usize| {
        let again = limited.values().filter(|found| found.again.is_some());
        println!(
            "with {limit}, {over} of {} expressions reach the limit, and for {} the second \
             search or a later one wins",
            trees.len(),
            again.count()
        );
    };
    for most in STEPS {
        let limited = run(&[Some(format!("-{triple}-test-cost-steps={most}"))]);
        let limited = costs(&limited);
        for (function, found) in &limited {
            let all = all.each_ref().map(|costs| costs[function]);
            assert!(!expressions::check_limited_steps(most, *found, all));
        }
        let over = limited.values().filter(|found| found.steps > most).count();
        print(&format!("{most} steps"), &limited, over);
    }
    for most in DEPTHS {
        let limit = format!("-{triple}-test-cost-depth={most}");
        let limited = expressions::all_options(triple).map(|few| run(&[Some(limit.clone()), few]));
        let limited = limited.each_ref().map(|errors| costs(errors));
        for function in limited[0].keys() {
            let all = all.each_ref().map(|costs| costs[function]);
            let found = limited.each_ref().map(|costs| costs[function]);
            let is_over = found.map(|search| search.is_too_deep);
            let is_cheaper = expressions::check_limited(found[0], all, is_over);
            assert!(!is_cheaper, "with a depth of {most}: {found:?}\n{all:?}");
        }
        let over = limited[0].values().filter(|found| found.is_too_deep);
        print(&format!("a depth of {most}"), &limited[0], over.count());
    }
}

pub fn check(isa: &str, model: &TargetModel, tools: &Tools) {
    let set = rules::read(isa, model);
    let new_compiler = || Compiler::new(model, &set).unwrap();
    let compiler = new_compiler();
    let is_used = vec![true; set.rules.len()];
    let ask = |compiler: &Compiler, tree: &Tree, constants| {
        let free = Free::New {
            is_allocated: false,
        };
        compiler.select(&is_used, tree.clone(), constants, None, None, &free)
    };
    let roots = OPERATIONS.iter().map(|(_, operation, _)| *operation);
    let roots = roots.filter(|operation| *operation != Operation::Copy);
    // LLVM makes the value of any other operation in a register first, or it
    // replaces the operation.
    let can_be_inside = |operation: &Operation| {
        let is_apart = matches!(operation, Operation::Value | Operation::Load { .. });
        let registers = (0..operation.operands()).map(|_| Tree::Value(Register::Virtual(0)));
        operation.has_value()
            && !is_apart
            && (*operation == Operation::Select || {
                let answer = ask(&compiler, &Tree::operation(*operation, registers), 0);
                answer.unwrap().failed.is_empty()
            })
    };
    let mut trees = Trees {
        rng: StdRng::seed_from_u64(29),
        inside: roots.clone().filter(can_be_inside).collect(),
        constants: 0,
        borders: rules::border_constants(),
    };
    // An answer for all constants must also hold for each of them.
    let mut cases = vec![];
    let roots = roots.cycle().take(TREES).map(Some);
    for root in roots.chain([None; SHARED]) {
        // Each one keeps all its questions to the solver, and those of ARM are large. One
        // for all trees needed 3 GB.
        let compiler = new_compiler();
        trees.constants = 0;
        let depth = trees.rng.random_range(0..3);
        let tree = match root {
            Some(root) => trees.operation(root, depth),
            None => trees.shared(),
        };
        let count = trees.constants;
        let general = compiler.has_way(&is_used, tree.clone(), count);
        let general = general.unwrap_or_else(|error| panic!("{tree:?}: {error}"));
        // No entry of the work list has more constants, and this would take long.
        if count == 1 {
            let chosen = ask(&compiler, &tree, count).unwrap();
            assert_eq!(
                chosen.failed.is_empty(),
                general.failed.is_empty(),
                "{tree:?}"
            );
            assert!(chosen.undecided.is_empty(), "{tree:?}");
        }
        assert!(general.undecided.is_empty(), "{tree:?}");
        let bad = general.failed.iter().take(2).cloned();
        let mut examples: Vec<_> = bad.map(|example| (example, true)).collect();
        for _ in 0..if count == 0 { 1 } else { CONSTANTS } {
            let numbers = (0..count).map(|index| {
                let Tree::Constant(Number::Constant(name)) = Tree::unknown(index) else {
                    unreachable!("it is a constant");
                };
                (name, trees.number())
            });
            examples.push((numbers.collect(), false));
        }
        for (constants, is_bad) in examples {
            let tree = known(&tree, &constants);
            let answer = ask(&compiler, &tree, 0).unwrap();
            let fails = !answer.failed.is_empty();
            assert!(fails || !is_bad, "{tree:?}");
            assert!(!fails || !general.failed.is_empty(), "{tree:?}");
            let reusing = trees.reuse(&tree);
            cases.push((tree, fails));
            if !reused(&reusing).is_empty() {
                let answer = ask(&compiler, &reusing, 0).unwrap();
                cases.push((reusing, !answer.failed.is_empty()));
            }
        }
    }

    let trees = cases.iter().map(|(tree, _)| tree);
    let run = select(model, tools, "work-list.mir", trees);
    let costs = costs(&run.errors);
    let found = selected(&run.output, RuleNumbers::get(isa, model));
    assert_eq!(found.len(), cases.len());
    let [mut good, mut bad] = [0; 2];
    let mut ways = vec![];
    for (index, ((tree, fails), found)) in cases.iter().zip(found).enumerate() {
        let tree = Rc::new(tree.clone());
        let reused = reused(&tree);
        let way = cheapest(&compiler, &tree, &reused);
        assert_eq!(found.is_none(), *fails, "f{index}: {tree:?}");
        if let Some(found) = found {
            let own = instructions(&compiler, &way);
            // Each of these is calculated once, but only if the way needs its value.
            let mut all = own.clone();
            for part in &reused {
                all.extend(instructions(&compiler, &cheapest(&compiler, part, &reused)));
            }
            assert!(
                own.is_subset(&found) && found.is_subset(&all),
                "f{index}: {tree:?}\n{found:?}\n{own:?}\n{all:?}"
            );
            good += 1;
        } else {
            bad += 1;
        }
        ways.push(way);
    }
    let mut wrong = vec![];
    let mut most_steps = 0;
    let mut compared = 0;
    for (index, ((tree, _), way)) in cases.iter().zip(&ways).enumerate() {
        if !is_seen(tree) {
            continue;
        }
        compared += 1;
        let name = format!("f{index}");
        let found = &costs[&*name];
        most_steps = most_steps.max(found.steps);
        let expected = expected_costs(&compiler, way);
        if found.way != expected {
            wrong.push(format!(
                "{name}: {tree:?}\n  compiler: {:?}\n  work list: {expected:?}",
                found.way
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "the costs of {} of {compared} trees differ:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    println!(
        "both searches agree about {compared} of {} trees, in at most {most_steps} steps",
        cases.len()
    );
    assert!(compared * 10 > cases.len() * 9, "too many trees are deeper");
    println!("the work list is right about {good} programs that compile and {bad} that do not");
    assert!(good > 300 && bad > 30);
}
