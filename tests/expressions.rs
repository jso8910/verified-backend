#![allow(dead_code)] // Each test uses a part of this.
//! Expressions as a text for LLVM, and what the search of the generated compiler prints about
//! them. Tests of several crates include this file.
use std::{collections::HashMap, fmt::Write, rc::Rc};

use isa_spec::{
    cost::{CostTable, cycles},
    instruction_semantics::Expr,
    machine::Machine,
};
use rules::{
    compiler::{Case, Compiler, Register, Tree},
    number::Number,
    operation::{Comparison, OPERATIONS, Operation},
};

/// `MaxDepth` in `Operations.h`: so many operations below the outermost one are in the tree
/// of the compiler. It selects deeper ones apart, and takes their values from registers.
const DEPTH: usize = 4;

/// Stands for a register in the text of a function.
const REGISTER: &str = "$REGISTER";

/// What each instruction costs, by its name in the ISA.
pub type InstructionCosts = Vec<(String, u16)>;

/// A question to the search of the work list, for the one of the compiler: the costs, the
/// rules, a function, and what the compiler must print about it.
pub type Asked = (InstructionCosts, String, String, String);

/// All instructions cost 1, except for these.
pub fn set_costs(machine: &mut Machine, costs: &InstructionCosts) {
    let instructions = machine.isa.instructions.iter();
    let names: Vec<_> = instructions.map(|i| i.name.clone()).collect();
    for (known, _) in costs {
        assert!(names.contains(known), "{known}");
    }
    let rows = names.into_iter().map(|name| {
        let known = costs.iter().find(|(other, _)| *other == name);
        let cost = known.map_or(1, |(_, cost)| *cost);
        (vec![name], cycles(cost).into())
    });
    machine.costs = vec![CostTable {
        processor: "a test".into(),
        rows: rows.collect(),
    }];
}

/// The costs that [`set_costs`] has set.
pub fn instruction_costs(machine: &Machine) -> InstructionCosts {
    let rows = machine.costs.iter().flat_map(|table| &table.rows);
    let costs = rows.map(|(names, cost)| {
        let Expr::Const { value, .. } = cost.cycles else {
            panic!("{names:?} has no fixed cost");
        };
        (names[0].clone(), value.try_into().unwrap())
    });
    costs.collect()
}

/// Whether the compiler sees all of a tree at once.
pub fn is_seen(tree: &Tree) -> bool {
    is_seen_below(tree, DEPTH)
}

/// `depth` is how many operations may still be inside each other.
fn is_seen_below(tree: &Tree, depth: usize) -> bool {
    let Tree::Operation(operation, operands) = tree else {
        return true;
    };
    operands.iter().enumerate().all(|(index, operand)| {
        let depth = match (operation, index) {
            // It starts again with a condition.
            (Operation::Select | Operation::Branch, 0) => DEPTH,
            // The conversion to a pointer counts too.
            (Operation::Load { .. } | Operation::Store(_), 0) => depth.saturating_sub(1),
            _ => depth,
        };
        match **operand {
            Tree::Value(_) | Tree::Label => true,
            _ => depth > 0 && is_seen_below(operand, depth - 1),
        }
    })
}

/// The parts of a tree that several operands are.
pub fn reused(tree: &Tree) -> Vec<Rc<Tree>> {
    let mut parts: HashMap<*const Tree, (usize, Rc<Tree>)> = HashMap::new();
    let mut open = vec![tree];
    while let Some(part) = open.pop() {
        let Tree::Operation(_, operands) = part else {
            continue;
        };
        for operand in operands {
            let (count, _) = parts
                .entry(Rc::as_ptr(operand))
                .or_insert((0, operand.clone()));
            *count += 1;
            if *count == 1 {
                open.push(operand);
            }
        }
    }
    let parts = parts.into_values().filter(|(count, _)| *count > 1);
    parts.map(|(_, part)| part).collect()
}

pub fn is_constant(tree: &Tree, wanted: i64) -> bool {
    matches!(tree, Tree::Constant(Number::Literal(number)) if *number == wanted)
}

/// Writes a tree as the operations that LLVM leaves to the selector.
#[derive(Default)]
struct Writer {
    text: String,
    values: u32,
    /// The registers of the parts that several operands are.
    reused: HashMap<*const Tree, Option<String>>,
}

impl Writer {
    fn define(&mut self, class: &str, operation: &str) -> String {
        let name = format!("%{}", self.values);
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
            && !self.reused.contains_key(&Rc::as_ptr(tree))
        {
            return self.value(&operands[0]);
        }
        self.value(tree)
    }

    fn value(&mut self, tree: &Rc<Tree>) -> String {
        if let Some(Some(register)) = self.reused.get(&Rc::as_ptr(tree)) {
            return register.clone();
        }
        let register = self.new_value(tree);
        if let Some(known) = self.reused.get_mut(&Rc::as_ptr(tree)) {
            *known = Some(register.clone());
        }
        register
    }

    fn new_value(&mut self, tree: &Rc<Tree>) -> String {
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

    /// Copies of the parts with several uses to a register of the machine, so that each has
    /// one more use.
    fn uses(&mut self) {
        let mut registers: Vec<_> = self.reused.values().flatten().cloned().collect();
        registers.sort();
        for register in registers {
            writeln!(self.text, "    {REGISTER} = COPY {register}(s32)").unwrap();
        }
    }
}

/// The highest number of a register in a tree, plus one.
fn registers(tree: &Tree) -> u32 {
    match tree {
        Tree::Value(Register::Virtual(number)) => number + 1,
        Tree::Operation(_, operands) => operands.iter().map(|o| registers(o)).max().unwrap_or(0),
        _ => 0,
    }
}

/// The body of a function that does what the root says. Its result and `shared` parts stay
/// in use. Its registers cannot be undefined: the compiler makes such a value 0.
pub fn function(tree: &Rc<Tree>, shared: &[Rc<Tree>]) -> String {
    let registers = registers(tree);
    let mut writer = Writer {
        values: registers,
        reused: shared.iter().map(|part| (Rc::as_ptr(part), None)).collect(),
        ..Writer::default()
    };
    for index in 0..registers {
        writeln!(writer.text, "    %{index}:gpr(s32) = COPY {REGISTER}").unwrap();
    }
    match &**tree {
        Tree::Operation(Operation::Branch, operands) => {
            let condition = writer.condition(&operands[0]);
            writer.uses();
            writeln!(writer.text, "    G_BRCOND {condition}(s32), %bb.2\n").unwrap();
            writer.text += "  bb.1:\n    successors: %bb.2\n\n  bb.2:\n";
            writer.text = format!("    successors: %bb.1, %bb.2\n\n{}", writer.text);
        }
        Tree::Operation(Operation::Store(bits), operands) => {
            let address = writer.address(&operands[0]);
            let value = writer.value(&operands[1]);
            writer.uses();
            let store = format!("G_STORE {value}(s32), {address}(p0) :: (store (s{bits}))");
            writeln!(writer.text, "    {store}").unwrap();
        }
        _ => {
            let value = writer.value(tree);
            writer.uses();
            writeln!(writer.text, "    {REGISTER} = COPY {value}(s32)").unwrap();
        }
    }
    writer.text
}

/// Functions with these bodies, named `f0`, `f1` and so on. `register` is any allocatable
/// one of the machine.
pub fn module(functions: impl IntoIterator<Item = String>, register: &str) -> String {
    let mut module = "--- |\n  @symbol = external global i32\n".to_owned();
    let mut all = String::new();
    for (index, body) in functions.into_iter().enumerate() {
        let name = format!("f{index}");
        writeln!(module, "  define void @{name}() {{ ret void }}").unwrap();
        let body = body.replace(REGISTER, &format!("${}", register.to_lowercase()));
        all += &format!(
            "---\nname: {name}\nlegalized: true\nregBankSelected: true\nbody: |\n  bb.0:\n{body}...\n"
        );
    }
    format!("{module}...\n{all}")
}

/// The options with which the compiler only selects instructions for [`module`], and prints
/// their costs. LLVM checks first whether the legalizer leaves such operations, and refuses
/// the others. Without this check, only the rules decide.
pub fn options(triple: &str) -> [String; 4] {
    [
        format!("-{triple}-test-costs"),
        "-run-pass=instruction-select".into(),
        "-global-isel-abort=2".into(),
        "-disable-gisel-legality-check".into(),
    ]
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

/// What the search of the compiler prints about each function, and its steps: the cycles,
/// additional registers, bytes and changed flags, and the rules in the order of their
/// instructions. Nothing if there is no way. The root comes first, because LLVM selects
/// from the end.
pub fn costs(errors: &str) -> HashMap<&str, (&str, usize)> {
    let mut all = HashMap::new();
    for line in errors.lines() {
        // At the limit of depth, it says so first.
        let line = line.strip_prefix("too deep ").unwrap_or(line);
        let Some(line) = line.strip_prefix("costs ") else {
            continue;
        };
        let (start, found) = line.split_once(':').unwrap();
        let start: Vec<_> = start.split(' ').collect();
        let [function, "in", steps, "steps"] = start[..] else {
            panic!("{line}");
        };
        let steps = steps.parse().unwrap();
        all.entry(function).or_insert((found.trim_start(), steps));
    }
    all
}

/// The same from the search of the work list.
pub fn expected_costs(compiler: &Compiler, case: &Case) -> String {
    let Some(cost) = case.cost else {
        return String::new();
    };
    let names: Vec<_> = compiler.rules().map(|rule| &*rule.name).collect();
    let numbers = [cost.cycles, cost.registers, cost.bytes, cost.flags].map(|n| n.to_string());
    let rules = case
        .used
        .iter()
        .map(|rule| rule.map_or("P_SELECT", |rule| names[rule]));
    let all: Vec<_> = numbers.iter().map(|n| &**n).chain(rules).collect();
    all.join(" ")
}
