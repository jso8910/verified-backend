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
    compiler::{Case, Compiler, FEW_REWRITES, MAX_REWRITES, MAX_STEPS, Register, Tree, everything},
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

/// A question to the search of the work list, for the one of the compiler: the ISA, the costs, the
/// rules, a function, and what the compiler must print about it, see [`all_expected`].
pub type Asked = (String, InstructionCosts, String, String, Expected);

/// The answer of a search without a limit of steps, and those of the searches after this limit.
pub type Expected = [String; 1 + FEW_REWRITES.len()];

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

/// `depth` is how many operations may still be inside each other. Constants do not count, and
/// neither does the conversion of an address to a pointer.
fn is_seen_below(tree: &Tree, depth: usize) -> bool {
    let Tree::Operation(operation, operands) = tree else {
        return true;
    };
    operands.iter().enumerate().all(|(index, operand)| {
        let depth = match (operation, index) {
            // It starts again with a condition.
            (Operation::Select | Operation::Branch, 0) => DEPTH,
            _ => depth,
        };
        match **operand {
            Tree::Value(_) | Tree::Label | Tree::Constant(_) => true,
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

/// What the search of the compiler prints about a function.
#[derive(Clone, Copy, Debug)]
pub struct Printed<'a> {
    /// The cycles, overwritten operands, additional registers, bytes and changed flags, and the rules in the order of
    /// their instructions. Nothing if there is no way.
    pub way: &'a str,
    /// Those of the first search.
    pub steps: usize,
    /// Whether the first search reached the limit of depth.
    pub is_too_deep: bool,
    /// If a search after a limit found this way: which one of [`FEW_REWRITES`].
    pub again: Option<usize>,
}

/// The five numbers of a way, in the order in which they are compared.
pub fn numbers(way: &str) -> Option<[u32; 5]> {
    let numbers: Vec<_> = way.split(' ').map_while(|n| n.parse().ok()).collect();
    numbers.try_into().ok()
}

/// What the search of the compiler prints about each function. The root comes first, because
/// LLVM selects from the end.
pub fn costs(errors: &str) -> HashMap<&str, Printed<'_>> {
    let mut all = HashMap::new();
    for line in errors.lines() {
        let deep = line.strip_prefix("too deep ");
        let Some(line) = deep.unwrap_or(line).strip_prefix("costs ") else {
            continue;
        };
        let (start, way) = line.split_once(':').unwrap();
        let start: Vec<_> = start.split(' ').collect();
        let (function, steps, again) = match start[..] {
            [function, "in", steps, "steps"] => (function, steps, None),
            [
                function,
                "in",
                steps,
                "steps",
                "and",
                "with",
                few,
                "rewrites",
            ] => {
                let few: usize = few.parse().unwrap();
                let place = FEW_REWRITES.iter().position(|known| *known == few);
                (function, steps, Some(place.unwrap()))
            }
            _ => panic!("{line}"),
        };
        all.entry(function).or_insert(Printed {
            way: way.trim_start(),
            steps: steps.parse().unwrap(),
            is_too_deep: deep.is_some(),
            again,
        });
    }
    all
}

/// The same from the search of the work list.
pub fn expected_costs(compiler: &Compiler, case: &Case) -> String {
    let Some(cost) = case.cost else {
        return String::new();
    };
    let names: Vec<_> = compiler.rules().map(|rule| &*rule.name).collect();
    let numbers = [
        cost.cycles,
        cost.overwritten,
        cost.registers,
        cost.bytes,
        cost.flags,
    ];
    let numbers = numbers.map(|n| n.to_string());
    let rules = case
        .used
        .iter()
        .map(|rule| rule.map_or("P_SELECT", |rule| names[rule]));
    let all: Vec<_> = numbers.iter().map(|n| &**n).chain(rules).collect();
    all.join(" ")
}

/// The options for each answer of [`Expected`]: the usual one, and then only so many rewrites
/// inside each other.
pub fn all_options(triple: &str) -> [Option<String>; 1 + FEW_REWRITES.len()] {
    let [a, b, c] = FEW_REWRITES.map(|most| Some(format!("-{triple}-test-cost-rewrites={most}")));
    [None, a, b, c]
}

/// The answers of the work list for an expression without unknown constants.
pub fn all_expected(compiler: &Compiler, tree: &Rc<Tree>, shared: &[Rc<Tree>]) -> Expected {
    let is_used = vec![true; compiler.rules().count()];
    let [a, b, c] = FEW_REWRITES;
    let all = [MAX_REWRITES, a, b, c].map(|most| {
        compiler.set_limits(MAX_STEPS, most);
        let cases = compiler.costs(&is_used, tree, shared, None, everything(0));
        let [case] = &cases.unwrap()[..] else {
            panic!("no constant is unknown");
        };
        expected_costs(compiler, case)
    });
    compiler.set_limits(MAX_STEPS, MAX_REWRITES);
    all
}

/// Checks the answer of the compiler with a limit of `most` steps. `all` are its answers with
/// [`all_options`] and the usual limit. See [`check_limited`].
pub fn check_limited_steps(
    most: usize,
    limited: Printed,
    all: [Printed; 1 + FEW_REWRITES.len()],
) -> bool {
    let is_over = all.map(|search| search.steps > most);
    assert_eq!(
        limited.steps > most,
        is_over[0],
        "with {most} steps: {limited:?}\n{all:?}"
    );
    check_limited(limited, all, is_over)
}

/// Checks the answer of the compiler with a limit. `all` are the answers without this limit of
/// the first search and of those with few rewrites, and `is_over` says which of these four
/// searches reach it. If the first one does not, the answer must be the same after the same
/// steps. Otherwise, it must be the cheapest one of all searches: those that end have their
/// usual answer, and the others at most a cheaper one than these.
///
/// Returns whether the answer costs less than the one without a limit. This is only possible
/// if a rule for an operation costs more than its last resort: a search that ends early does
/// not know yet that there is such a rule, and that the last resort may not be used.
pub fn check_limited(
    limited: Printed,
    all: [Printed; 1 + FEW_REWRITES.len()],
    is_over: [bool; 1 + FEW_REWRITES.len()],
) -> bool {
    let what = format!("{limited:?}\n{all:?}\n{is_over:?}");
    let [usual, few @ ..] = all;
    let [is_over, few_over @ ..] = is_over;
    if !is_over {
        assert_eq!(
            (limited.way, limited.steps),
            (usual.way, usual.steps),
            "{what}"
        );
        assert_eq!(limited.again, None, "{what}");
        return false;
    }
    if let Some(index) = limited.again
        && !few_over[index]
    {
        assert_eq!(limited.way, few[index].way, "{what}");
    }
    let found = numbers(limited.way);
    let ended = few.iter().zip(few_over).filter(|(_, is_over)| !is_over);
    for best in ended.filter_map(|(other, _)| numbers(other.way)) {
        assert!(found.is_some_and(|found| found <= best), "{what}");
    }
    found.is_some_and(|found| {
        let usual = numbers(usual.way).expect("a way that the complete search finds too");
        found < usual
    })
}
