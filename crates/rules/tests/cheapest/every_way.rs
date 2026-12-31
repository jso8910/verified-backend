//! Writes an expression in every possible way, one by one. This is slow and has no cleverness
//! at all. It shares no code with the search in `crates/rules/src/compiler/cheapest.rs`, so
//! both only agree if both are right. What the compiler does is an assumption of both, so this
//! needs tests of its own.
//!
//! It knows only what these tests need: all constants have a value, every rule can name every
//! register, and no way needs a branch.
use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

use model::TargetModel;
use rules::{
    Action, Node, Rule, RuleSet,
    compiler::Tree,
    cost::Cost,
    number::{Constants, Number},
    operation::{Binary, Operation},
};

pub struct EveryWay<'a> {
    model: &'a TargetModel<'a>,
    rules: Vec<(&'a Rule, Cost)>,
}

/// What is known about the program.
struct Program<'a> {
    /// The address of each part of the expression. The compiler has made everything else.
    parts: BTreeSet<*const Tree>,
    /// Parts that something else uses too.
    shared: &'a [Rc<Tree>],
}

fn add_parts(tree: &Rc<Tree>, parts: &mut BTreeSet<*const Tree>) {
    parts.insert(Rc::as_ptr(tree));
    if let Tree::Operation(_, operands) = &**tree {
        operands
            .iter()
            .for_each(|operand| add_parts(operand, parts));
    }
}

/// What the names of a pattern stand for.
#[derive(Clone, Default)]
struct Names {
    registers: BTreeMap<String, Rc<Tree>>,
    constants: Constants,
}

fn number(tree: &Tree) -> Option<i64> {
    match tree {
        Tree::Constant(Number::Literal(number)) => Some(*number),
        _ => None,
    }
}

/// Every sum of one cost of each set.
fn sums(a: &BTreeSet<Cost>, b: &BTreeSet<Cost>) -> BTreeSet<Cost> {
    let sum = |a: &Cost, b: &Cost| a.checked_add(*b).expect("it is small");
    a.iter()
        .flat_map(|a| b.iter().map(move |b| sum(a, b)))
        .collect()
}

impl<'a> EveryWay<'a> {
    pub fn new(model: &'a TargetModel, rules: &'a RuleSet) -> Self {
        let decoder = model.machine.isa.decode_index();
        let rules = rules.rules.iter();
        let rules = rules.map(|rule| (rule, rule.priority(model, &decoder).unwrap().cost));
        Self {
            model,
            rules: rules.collect(),
        }
    }

    /// The costs of all ways with at most this many rewrites inside each other. Ways that
    /// go in circles are among them.
    pub fn costs(&self, tree: &Rc<Tree>, shared: &[Rc<Tree>], rewrites: usize) -> BTreeSet<Cost> {
        let mut parts = BTreeSet::new();
        add_parts(tree, &mut parts);
        self.ways(tree, &Program { parts, shared }, rewrites)
    }

    fn ways(&self, tree: &Rc<Tree>, program: &Program, rewrites: usize) -> BTreeSet<Cost> {
        let is_free = program.shared.iter().any(|part| Rc::ptr_eq(part, tree));
        let (operation, operands) = match &**tree {
            Tree::Value(_) => return [Cost::default()].into(),
            _ if is_free => return [Cost::default()].into(),
            Tree::Operation(operation, operands) => (*operation, operands.clone()),
            _ => (Operation::Value, vec![tree.clone()]),
        };
        let mut all = BTreeSet::new();
        for (rule, own) in &self.rules {
            let Node::Operation(wanted, patterns) = &rule.pattern else {
                continue;
            };
            if *wanted != operation {
                continue;
            }
            for names in self.operands(operation, patterns, &operands, program, Names::default()) {
                if !rule.applies(self.model, &names.constants).unwrap() {
                    continue;
                }
                let start = BTreeSet::from([*own]);
                all.extend(match &rule.action {
                    // Each name is one register, however often it is used.
                    Action::Select(_) => {
                        let values = names.registers.values();
                        let costs = values.map(|value| self.ways(value, program, rewrites));
                        costs.fold(start, |all, costs| sums(&all, &costs))
                    }
                    Action::Rewrite(_) if rewrites == 0 => continue,
                    Action::Rewrite(result) => {
                        let (names, first) = self.calculate_first(names, result, program, rewrites);
                        let result = replace(result, &names);
                        sums(&first, &self.ways(&result, program, rewrites - 1))
                    }
                    Action::Combine(_) => unreachable!("no test has such a rule"),
                });
            }
        }
        all
    }

    /// Puts values that a replacement names several times into new registers.
    fn calculate_first(
        &self,
        mut names: Names,
        result: &Node,
        program: &Program,
        rewrites: usize,
    ) -> (Names, BTreeSet<Cost>) {
        let mut uses = BTreeMap::<String, usize>::new();
        result.visit(&mut |node| {
            if let Node::Register(name) = node {
                *uses.entry(name.clone()).or_default() += 1;
            }
        });
        let mut costs = BTreeSet::from([Cost::default()]);
        for (name, value) in &mut names.registers {
            if uses.get(name) > Some(&1) && matches!(**value, Tree::Operation(..)) {
                costs = sums(&costs, &self.ways(value, program, rewrites - 1));
                // No other register has this number.
                let number = 1_000_000 + Rc::as_ptr(value).addr() as u32 % 1_000_000_000;
                *value = Rc::new(Tree::Value(rules::compiler::Register::Virtual(number)));
            }
        }
        (names, costs)
    }

    fn operands(
        &self,
        operation: Operation,
        patterns: &[Node],
        operands: &[Rc<Tree>],
        program: &Program,
        names: Names,
    ) -> Vec<Names> {
        let in_order = |operands: &[&Rc<Tree>]| {
            let mut all = vec![names.clone()];
            for (pattern, operand) in patterns.iter().zip(operands) {
                let next = all.into_iter();
                all = next
                    .flat_map(|names| self.node(pattern, operand, program, names))
                    .collect();
            }
            all
        };
        let mut found = in_order(&operands.iter().collect::<Vec<_>>());
        if let ([a, b], true) = (operands, operation.commutes()) {
            found.extend(in_order(&[b, a]));
        }
        found
    }

    fn node(
        &self,
        pattern: &Node,
        tree: &Rc<Tree>,
        program: &Program,
        mut names: Names,
    ) -> Vec<Names> {
        let add = Operation::Binary(Binary::Add);
        match (pattern, &**tree) {
            (Node::Operation(wanted, patterns), Tree::Operation(operation, operands))
                if wanted == operation =>
            {
                return self.operands(*operation, patterns, operands, program, names);
            }
            // Nothing is added.
            (Node::Operation(wanted, patterns), _)
                if *wanted == add && matches!(patterns[1], Node::Constant(_)) =>
            {
                let zero = Rc::new(Tree::Constant(Number::Literal(0)));
                let mut all = self.node(&patterns[0], tree, program, names);
                all = all
                    .into_iter()
                    .flat_map(|names| self.node(&patterns[1], &zero, program, names))
                    .collect();
                return all;
            }
            (Node::Register(name), _) => {
                // An addition of the program has a register, and is calculated.
                let value = match &**tree {
                    _ if program.parts.contains(&Rc::as_ptr(tree)) => tree,
                    Tree::Operation(operation, operands)
                        if *operation == add && number(&operands[1]) == Some(0) =>
                    {
                        &operands[0]
                    }
                    _ => tree,
                };
                match names.registers.get(name) {
                    Some(old) if Rc::ptr_eq(old, value) => {}
                    Some(old) if matches!(**old, Tree::Operation(..)) || old != value => {
                        return vec![];
                    }
                    _ => {
                        names.registers.insert(name.clone(), value.clone());
                    }
                }
            }
            (Node::Constant(name), _) => match number(tree) {
                Some(number) => {
                    names.constants.insert(name.clone(), number);
                }
                None => return vec![],
            },
            (Node::Number(wanted), _) => {
                let wanted = wanted.evaluate(&Constants::new()).unwrap();
                if number(tree).is_none_or(|number| number as i32 != wanted as i32) {
                    return vec![];
                }
            }
            _ => return vec![],
        }
        vec![names]
    }
}

fn replace(node: &Node, names: &Names) -> Rc<Tree> {
    let literal = |number: i64| Rc::new(Tree::Constant(Number::Literal((number as i32).into())));
    match node {
        Node::Operation(operation, operands) => {
            let operands = operands.iter().map(|operand| replace(operand, names));
            Rc::new(Tree::Operation(*operation, operands.collect()))
        }
        Node::Register(name) => names.registers[name].clone(),
        Node::Constant(name) => literal(names.constants[name]),
        Node::Number(number) => literal(number.evaluate(&names.constants).unwrap()),
        other => panic!("no test has {other:?} here"),
    }
}
