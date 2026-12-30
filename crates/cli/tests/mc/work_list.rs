//! Compares the work list's copy of the compiler, `crates/rules/src/compiler.rs`,
//! with the compiler. Random operations and constants must get the same rules in
//! both, or none in both.
use std::{collections::BTreeSet, fmt::Write, rc::Rc};

use ::rules::{
    compiler::{Answer, Compiler, Free, Register, Tree},
    number::{Constants, Number},
    operation::{Binary, Comparison, OPERATIONS, Operation},
};
use emit::names;
use model::TargetModel;
use rand::{RngExt, SeedableRng, rngs::StdRng, seq::IteratorRandom};

use crate::{
    rules::{self, RuleNumbers},
    tools::Tools,
};

const ADD: Operation = Operation::Binary(Binary::Add);
const TREES: usize = 400;
/// How many of these there are more, see [`Trees::shared`].
const SHARED: usize = 200;
/// How many registers the operations share.
const REGISTERS: u32 = 3;
/// How often each tree gets random constants.
const CONSTANTS: usize = 3;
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
                // `InstructionSelector.cpp` does this one, also at the root.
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

fn is_constant(tree: &Tree, wanted: i64) -> bool {
    matches!(tree, Tree::Constant(Number::Literal(number)) if *number == wanted)
}

/// Writes a tree as the operations that LLVM leaves to the selector.
#[derive(Default)]
struct Writer {
    text: String,
    values: u32,
}

impl Writer {
    fn define(&mut self, class: &str, operation: &str) -> String {
        let name = format!("%{}", REGISTERS + self.values);
        self.values += 1;
        writeln!(self.text, "    {name}:gpr({class}) = {operation}").unwrap();
        name
    }

    fn address(&mut self, tree: &Rc<Tree>) -> String {
        let number = self.value(tree);
        self.define("p0", &format!("G_INTTOPTR {number}(s32)"))
    }

    /// LLVM can also branch on any other value than 0.
    fn condition(&mut self, tree: &Rc<Tree>) -> String {
        if let Tree::Operation(Operation::Compare(Comparison::Ne), operands) = &**tree
            && is_constant(&operands[1], 0)
            && let Tree::Value(_) = *operands[0]
        {
            return self.value(&operands[0]);
        }
        self.value(tree)
    }

    fn value(&mut self, tree: &Rc<Tree>) -> String {
        let (operation, operands) = match &**tree {
            Tree::Value(Register::Virtual(index)) => return format!("%{index}"),
            Tree::Constant(Number::Literal(number)) => {
                return self.define("s32", &format!("G_CONSTANT i32 {number}"));
            }
            Tree::Symbol => {
                let address = self.define("p0", "G_GLOBAL_VALUE @symbol");
                return self.define("s32", &format!("G_PTRTOINT {address}(p0)"));
            }
            Tree::Operation(operation, operands) => (*operation, operands),
            other => panic!("{other:?} is no value"),
        };
        let text = match operation {
            Operation::Load { bits, signed } => {
                let address = self.address(&operands[0]);
                let kind = match (bits, signed) {
                    (32, _) => "G_LOAD",
                    (_, true) => "G_SEXTLOAD",
                    (_, false) => "G_ZEXTLOAD",
                };
                format!("{kind} {address}(p0) :: (load (s{bits}))")
            }
            Operation::Compare(comparison) => {
                let [a, b] = [0, 1].map(|index| self.value(&operands[index]));
                let predicate = predicate(comparison);
                format!("G_ICMP intpred({predicate}), {a}(s32), {b}")
            }
            Operation::Select => {
                let condition = self.condition(&operands[0]);
                let [a, b] = [1, 2].map(|index| self.value(&operands[index]));
                format!("G_SELECT {condition}(s32), {a}, {b}")
            }
            Operation::SignExtend(bits) => {
                format!("G_SEXT_INREG {}, {bits}", self.value(&operands[0]))
            }
            _ => {
                let mut all = OPERATIONS.iter();
                let (.., opcode) = all.find(|(_, other, _)| *other == operation).unwrap();
                let values: Vec<_> = operands.iter().map(|o| self.value(o)).collect();
                let values = values.iter().map(|value| format!("{value}(s32)"));
                let values = values.collect::<Vec<_>>().join(", ");
                format!("{} {values}", opcode.expect("LLVM has it"))
            }
        };
        self.define("s32", &text)
    }

    /// A function that does what the root says. `result` keeps its value in use.
    /// Its registers cannot be undefined: the compiler makes such a value 0.
    fn function(mut self, name: &str, tree: &Tree, result: &str) -> String {
        for index in 0..REGISTERS {
            writeln!(self.text, "    %{index}:gpr(s32) = COPY ${result}").unwrap();
        }
        match tree {
            Tree::Operation(Operation::Branch, operands) => {
                let condition = self.condition(&operands[0]);
                writeln!(self.text, "    G_BRCOND {condition}(s32), %bb.2\n").unwrap();
                self.text += "  bb.1:\n    successors: %bb.2\n\n  bb.2:\n";
                self.text = format!("    successors: %bb.1, %bb.2\n\n{}", self.text);
            }
            Tree::Operation(Operation::Store(bits), operands) => {
                let address = self.address(&operands[0]);
                let value = self.value(&operands[1]);
                writeln!(
                    self.text,
                    "    G_STORE {value}(s32), {address}(p0) :: (store (s{bits}))"
                )
                .unwrap();
            }
            _ => {
                let value = self.value(&Rc::new(tree.clone()));
                writeln!(self.text, "    ${result} = COPY {value}(s32)").unwrap();
            }
        }
        format!(
            "---\nname: {name}\nlegalized: true\nregBankSelected: true\nbody: |\n  bb.0:\n{}...\n",
            self.text
        )
    }
}

fn predicate(comparison: Comparison) -> &'static str {
    match comparison {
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
    }
}

/// The instructions of the rules that an answer names. One that LLVM needs twice
/// can be there once, if two operands are equal.
fn instructions(compiler: &Compiler, answer: &Answer) -> BTreeSet<String> {
    let model = compiler.model;
    let mut all = BTreeSet::new();
    for used in &answer.used {
        let Some(index) = used else {
            all.insert("P_SELECT".into());
            continue;
        };
        let rule = compiler.rules().nth(*index).unwrap();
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
        let general =
            ask(&compiler, &tree, count).unwrap_or_else(|error| panic!("{tree:?}: {error}"));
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
            cases.push((tree, answer));
        }
    }

    let role = &model.abi.registers.roles;
    let result = role.iter().find(|role| model.is_allocatable(role.register));
    let result = names::register(result.unwrap()).to_lowercase();
    let mut module = "--- |\n  @symbol = external global i32\n".to_owned();
    let mut functions = String::new();
    for (index, (tree, _)) in cases.iter().enumerate() {
        let name = format!("f{index}");
        writeln!(module, "  define void @{name}() {{ ret void }}").unwrap();
        functions += &Writer::default().function(&name, tree, &result);
    }
    let input = tools.write("work-list.mir", &format!("{module}...\n{functions}"));
    // LLVM checks first whether the legalizer leaves such operations, and refuses the
    // others. Without this check, only the rules decide.
    let options = [
        "-run-pass=instruction-select",
        "-global-isel-abort=2",
        "-disable-gisel-legality-check",
    ];
    let run = tools.llc(&[&options[..], &["-o", "-"]].concat(), &input);
    assert!(run.success, "{}", run.errors);
    let found = selected(&run.output, RuleNumbers::get(isa, model));
    assert_eq!(found.len(), cases.len());
    let [mut good, mut bad] = [0; 2];
    for (index, ((tree, answer), found)) in cases.iter().zip(found).enumerate() {
        let fails = !answer.failed.is_empty();
        // The compiler may still find another way than a rewrite that is wrong.
        if fails && answer.is_rewrite_wrong {
            continue;
        }
        let expected = (!fails).then(|| instructions(&compiler, answer));
        assert_eq!(found, expected, "f{index}: {tree:?}");
        *if fails { &mut bad } else { &mut good } += 1;
    }
    println!("the work list is right about {good} programs that compile and {bad} that do not");
    assert!(good > 300 && bad > 30);
}
