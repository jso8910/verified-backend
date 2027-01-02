//! Compiles random functions, runs them in the simulator, and compares the
//! results with the same calculations in Rust.
use std::{
    collections::{BTreeMap, HashSet},
    fmt::Write,
    fs,
    ops::Range,
    path::PathBuf,
};

use ::rules::{Rule, number::Constants};
use emit::names;
use isa_spec::machine::Endianness;
use model::TargetModel;
use rand::{RngExt, SeedableRng, rngs::StdRng, seq::IndexedRandom};

use crate::{
    calls::{low_bits, words},
    codegen::fixture,
    frames, rules, run, test_rules,
    tools::{ElfFile, Tools, undefined_values},
};

/// How many different arguments each function gets.
const INPUTS: usize = 6;
/// The size of the variable that the functions use.
const MEMORY: usize = 64;
const WIDTHS: [u32; 4] = [8, 16, 32, 64];

const BINARY: [&str; 13] = [
    "add", "sub", "and", "or", "xor", "shl", "lshr", "ashr", "mul", "udiv", "sdiv", "urem", "srem",
];
const COMPARISONS: [&str; 10] = [
    "eq", "ne", "ult", "ule", "ugt", "uge", "slt", "sle", "sgt", "sge",
];
const INTRINSICS: [&str; 20] = [
    "bswap",
    "bitreverse",
    "ctpop",
    "ctlz",
    "cttz",
    "abs",
    "umin",
    "umax",
    "smin",
    "smax",
    "uadd.sat",
    "usub.sat",
    "sadd.sat",
    "ssub.sat",
    "ushl.sat",
    "sshl.sat",
    "ucmp",
    "scmp",
    "fshl",
    "fshr",
];

fn signed(value: u64, width: u32) -> i64 {
    (value << (64 - width)) as i64 >> (64 - width)
}

/// The result of an operation of LLVM, if it is defined.
fn evaluate(operation: &str, width: u32, [a, b, c]: [u64; 3]) -> u64 {
    let (sa, sb) = (signed(a, width), signed(b, width));
    let (min, max) = (-1i128 << (width - 1), (1i128 << (width - 1)) - 1);
    let clamp = |value: i128| value.clamp(min, max) as u64;
    let row = u128::from(a) << width | u128::from(b);
    let distance = c as u32 % width;
    let result = match operation {
        "add" => a.wrapping_add(b),
        "sub" => a.wrapping_sub(b),
        "mul" => a.wrapping_mul(b),
        "and" => a & b,
        "or" => a | b,
        "xor" => a ^ b,
        "shl" => a << b,
        "lshr" => a >> b,
        "ashr" => (sa >> b) as u64,
        "udiv" => a / b,
        "urem" => a % b,
        "sdiv" => (sa / sb) as u64,
        "srem" => (sa % sb) as u64,
        "eq" => (a == b).into(),
        "ne" => (a != b).into(),
        "ult" => (a < b).into(),
        "ule" => (a <= b).into(),
        "ugt" => (a > b).into(),
        "uge" => (a >= b).into(),
        "slt" => (sa < sb).into(),
        "sle" => (sa <= sb).into(),
        "sgt" => (sa > sb).into(),
        "sge" => (sa >= sb).into(),
        "bswap" => a.swap_bytes() >> (64 - width),
        "bitreverse" => a.reverse_bits() >> (64 - width),
        "ctpop" => a.count_ones().into(),
        "ctlz" => (a.leading_zeros() - (64 - width)).into(),
        "cttz" => a.trailing_zeros().min(width).into(),
        "abs" => sa.unsigned_abs(),
        "umin" => a.min(b),
        "umax" => a.max(b),
        "smin" => sa.min(sb) as u64,
        "smax" => sa.max(sb) as u64,
        "uadd.sat" => (u128::from(a) + u128::from(b)).min((1 << width) - 1) as u64,
        "usub.sat" => a.saturating_sub(b),
        "sadd.sat" => clamp(i128::from(sa) + i128::from(sb)),
        "ssub.sat" => clamp(i128::from(sa) - i128::from(sb)),
        "ushl.sat" => (u128::from(a) << b).min((1 << width) - 1) as u64,
        "sshl.sat" => clamp(i128::from(sa) << b),
        "ucmp" => a.cmp(&b) as u64,
        "scmp" => sa.cmp(&sb) as u64,
        "fshl" => (row << distance >> width) as u64,
        "fshr" => (row >> distance) as u64,
        _ => unreachable!("{operation}"),
    };
    low_bits(result, width)
}

/// Often a number at the edge of what an instruction can hold.
fn random_number(rng: &mut StdRng, width: u32) -> u64 {
    let power = 1u64 << rng.random_range(0..width);
    let number = match rng.random_range(0..6) {
        0 => power,
        1 => power - 1,
        2 => power.wrapping_neg(),
        3 => !power,
        4 => rng.random_range(0..32),
        _ => rng.random(),
    };
    low_bits(number, width)
}

/// A value in a function, with what it is for each input.
#[derive(Clone)]
struct Value {
    text: String,
    width: u32,
    is: [u64; INPUTS],
}

struct Function<'a> {
    rng: &'a mut StdRng,
    order: Endianness,
    text: String,
    values: Vec<Value>,
    memory: [Vec<u8>; INPUTS],
    /// For names.
    count: usize,
    /// The block that the next instruction is in.
    block: String,
}

impl Function<'_> {
    fn name(&mut self) -> String {
        self.count += 1;
        format!("%v{}", self.count)
    }

    fn line(&mut self, line: &str) {
        writeln!(self.text, "  {line}").unwrap();
    }

    fn define(&mut self, width: u32, text: &str, is: impl FnMut(usize) -> u64) -> Value {
        let name = self.name();
        self.line(&format!("{name} = {text}"));
        let value = Value {
            text: name,
            width,
            is: std::array::from_fn(is),
        };
        self.values.push(value.clone());
        value
    }

    fn constant(&mut self, width: u32) -> Value {
        let number = random_number(self.rng, width);
        Value {
            text: signed(number, width).to_string(),
            width,
            is: [number; INPUTS],
        }
    }

    /// An earlier value, converted to this width if there is none that has it.
    fn value(&mut self, width: u32) -> Value {
        let mut same = self.values.iter().filter(|value| value.width == width);
        let latest = same.next_back().cloned();
        let same: Vec<_> = self.values.iter().filter(|v| v.width == width).collect();
        match latest {
            Some(latest) if self.rng.random() => latest,
            Some(_) => (*same.choose(self.rng).unwrap()).clone(),
            None => {
                let from = self.values.choose(self.rng).unwrap().clone();
                self.convert(&from, width)
            }
        }
    }

    fn convert(&mut self, from: &Value, width: u32) -> Value {
        if from.width == width {
            return from.clone();
        }
        let is_signed = self.rng.random();
        let operation = match (width < from.width, is_signed) {
            (true, _) => "trunc",
            (false, true) => "sext",
            (false, false) => "zext",
        };
        let text = format!("{operation} i{} {} to i{width}", from.width, from.text);
        self.define(width, &text, |input| {
            let value = from.is[input];
            low_bits(
                match operation {
                    "sext" => signed(value, from.width) as u64,
                    _ => value,
                },
                width,
            )
        })
    }

    fn operand(&mut self, width: u32) -> Value {
        match self.rng.random_ratio(2, 5) {
            true => self.constant(width),
            false => self.value(width),
        }
    }

    fn binary(&mut self, operation: &str, width: u32) -> Value {
        let a = match self.rng.random_ratio(1, 10) {
            true => self.constant(width),
            false => self.value(width),
        };
        let b = self.second_operand(operation, width);
        let text = format!("{operation} i{width} {}, {}", a.text, b.text);
        self.define(width, &text, |input| {
            evaluate(operation, width, [a.is[input], b.is[input], 0])
        })
    }

    /// An operand that does not make the result undefined.
    fn second_operand(&mut self, operation: &str, width: u32) -> Value {
        let mut b = self.operand(width);
        let limits = match operation {
            "shl" | "lshr" | "ashr" | "ushl.sat" | "sshl.sat" => Some((width as u64 - 1, 0)),
            "udiv" | "sdiv" | "urem" | "srem" => Some((low_bits(u64::MAX, width) >> 1, 1)),
            _ => None,
        };
        if let Some((mask, bits)) = limits {
            let limit = |value: u64| value & mask | bits;
            b = match b.text.starts_with('%') {
                false => Value {
                    text: limit(b.is[0]).to_string(),
                    is: b.is.map(limit),
                    width,
                },
                true => {
                    let text = format!("and i{width} {}, {mask}", b.text);
                    let masked = self.define(width, &text, |input| b.is[input] & mask);
                    let text = format!("or i{width} {}, {bits}", masked.text);
                    self.define(width, &text, |input| masked.is[input] | bits)
                }
            };
        }
        b
    }

    fn compare(&mut self, operation: &str, width: u32) -> Value {
        let (a, b) = (self.value(width), self.operand(width));
        let text = format!("icmp {operation} i{width} {}, {}", a.text, b.text);
        self.define(1, &text, |input| {
            evaluate(operation, width, [a.is[input], b.is[input], 0])
        })
    }

    fn intrinsic(&mut self, name: &str, width: u32) -> Value {
        let (a, mut b) = (self.value(width), self.second_operand(name, width));
        let c = self.operand(width);
        let is_funnel = matches!(name, "fshl" | "fshr");
        if is_funnel && self.rng.random() {
            // Rotates.
            b = a.clone();
        }
        let (a_text, b_text) = (&a.text, &b.text);
        // This one can have another type than the operands.
        let result = match name {
            "ucmp" | "scmp" => format!(".i{width}"),
            _ => String::new(),
        };
        let arguments = match name {
            "bswap" | "bitreverse" | "ctpop" => format!("i{width} {a_text}"),
            "ctlz" | "cttz" | "abs" => format!("i{width} {a_text}, i1 false"),
            _ if is_funnel => format!("i{width} {a_text}, i{width} {b_text}, i{width} {}", c.text),
            _ => format!("i{width} {a_text}, i{width} {b_text}"),
        };
        let text = format!("call i{width} @llvm.{name}{result}.i{width}({arguments})");
        self.define(width, &text, |input| {
            evaluate(name, width, [a.is[input], b.is[input], c.is[input]])
        })
    }

    fn select(&mut self, width: u32) -> Value {
        let (a, b) = (self.operand(width), self.operand(width));
        let operation = *COMPARISONS.choose(self.rng).unwrap();
        let condition = match self.rng.random_ratio(1, 5) {
            true => self.value(1),
            false => self.compare(operation, 32),
        };
        let text = format!(
            "select i1 {}, i{width} {}, i{width} {}",
            condition.text, a.text, b.text
        );
        self.define(width, &text, |input| match condition.is[input] {
            1 => a.is[input],
            _ => b.is[input],
        })
    }

    /// A pointer into the variable, and where it points for each input.
    fn address(&mut self, bytes: usize) -> (String, [usize; INPUTS]) {
        let last = MEMORY - bytes;
        if self.rng.random() {
            let offset = self.rng.random_range(0..=last);
            let text = format!("getelementptr (i8, ptr @memory, i32 {offset})");
            return (text, [offset; INPUTS]);
        }
        let mut index = self.value(32);
        let mask = (last + 1).next_power_of_two() / 2 - 1;
        let text = format!("and i32 {}, {mask}", index.text);
        index = self.define(32, &text, |input| index.is[input] & mask as u64);
        let name = self.name();
        self.line(&format!(
            "{name} = getelementptr i8, ptr @memory, i32 {}",
            index.text
        ));
        (name, index.is.map(|index| index as usize))
    }

    /// What the functions may say about the alignment of these addresses.
    fn alignment(&mut self, addresses: &[usize]) -> u32 {
        let known = addresses.iter().map(|a| a.trailing_zeros()).min().unwrap();
        1 << self.rng.random_range(0..=known.min(3))
    }

    fn load(&mut self, width: u32) -> Value {
        let bytes = width as usize / 8;
        let (pointer, addresses) = self.address(bytes);
        let alignment = self.alignment(&addresses);
        let is_volatile = ["", "volatile "].choose(self.rng).unwrap();
        let text = format!("load {is_volatile}i{width}, ptr {pointer}, align {alignment}");
        let (memory, order) = (self.memory.clone(), self.order);
        self.define(width, &text, |input| {
            let start = addresses[input];
            let bytes = memory[input][start..start + bytes].iter();
            let join = |value, byte: &u8| value << 8 | u64::from(*byte);
            match order {
                Endianness::Big => bytes.fold(0, join),
                Endianness::Little => bytes.rev().fold(0, join),
            }
        })
    }

    fn store(&mut self, width: u32) {
        let bytes = width as usize / 8;
        let value = self.operand(width);
        let (pointer, addresses) = self.address(bytes);
        let alignment = self.alignment(&addresses);
        let is_volatile = ["", "volatile "].choose(self.rng).unwrap();
        self.line(&format!(
            "store {is_volatile}i{width} {}, ptr {pointer}, align {alignment}",
            value.text
        ));
        for ((memory, address), value) in self.memory.iter_mut().zip(addresses).zip(value.is) {
            let mut stored = value.to_le_bytes()[..bytes].to_vec();
            if self.order == Endianness::Big {
                stored.reverse();
            }
            memory[address..address + bytes].copy_from_slice(&stored);
        }
    }

    fn start_block(&mut self, name: String) {
        writeln!(self.text, "{name}:").unwrap();
        self.block = name;
    }

    /// Runs one of two blocks, each with an operation.
    fn branch(&mut self, comparison: &str, width: u32) -> Value {
        let condition = self.compare(comparison, width);
        self.count += 1;
        let label = |part| format!("{part}{}", self.count);
        let (then, otherwise, end) = (label("then"), label("else"), label("end"));
        self.line(&format!(
            "br i1 {}, label %{then}, label %{otherwise}",
            condition.text
        ));
        let visible = self.values.len();
        let mut results = vec![];
        for block in [then, otherwise] {
            self.start_block(block);
            let operation = *["add", "xor"].choose(self.rng).unwrap();
            let value = self.binary(operation, 32);
            self.line(&format!("br label %{end}"));
            self.values.truncate(visible);
            results.push((value, self.block.clone()));
        }
        self.start_block(end);
        let [(a, from_a), (b, from_b)] = &results[..] else {
            unreachable!("two blocks")
        };
        let text = format!(
            "phi i32 [ {}, %{from_a} ], [ {}, %{from_b} ]",
            a.text, b.text
        );
        self.define(32, &text, |input| match condition.is[input] {
            1 => a.is[input],
            _ => b.is[input],
        })
    }

    /// Chooses a number by another one, with enough cases for a table.
    fn switch(&mut self) -> Value {
        let on = self.value(32);
        let first = random_number(self.rng, 32);
        let text = format!("and i32 {}, 15", on.text);
        let on = self.define(32, &text, |input| on.is[input] & 15);
        let text = format!("add i32 {}, {first}", on.text);
        let on = self.define(32, &text, |input| low_bits(on.is[input] + first, 32));
        self.count += 1;
        let (id, from) = (self.count, self.block.clone());
        let default: u32 = self.rng.random();
        let results: Vec<u32> = (0..12).map(|_| self.rng.random()).collect();
        let mut cases = String::new();
        let mut blocks = String::new();
        let mut values = format!("[ {default}, %{from} ]");
        for (case, result) in results.iter().enumerate() {
            let number = first.wrapping_add(case as u64) as u32;
            write!(cases, " i32 {number}, label %case{id}.{case}").unwrap();
            write!(blocks, "case{id}.{case}:\n  br label %end{id}\n").unwrap();
            write!(values, ", [ {result}, %case{id}.{case} ]").unwrap();
        }
        self.line(&format!(
            "switch i32 {}, label %end{id} [{cases} ]",
            on.text
        ));
        self.text += &blocks;
        self.start_block(format!("end{id}"));
        self.define(32, &format!("phi i32 {values}"), |input| {
            let case = low_bits(on.is[input].wrapping_sub(first), 32) as usize;
            (*results.get(case).unwrap_or(&default)).into()
        })
    }

    /// Adds the operation with this number, of a kind that changes with it.
    fn step(&mut self, number: usize) -> Value {
        let width = WIDTHS[number % 4];
        let number = number / 4;
        let next = number / 8;
        match number % 8 {
            0 | 1 => self.binary(BINARY[(2 * next + number % 8) % BINARY.len()], width),
            2 => {
                let bit = self.compare(COMPARISONS[next % 10], width);
                self.convert(&bit, 32)
            }
            3 => self.branch(COMPARISONS[next % 10], width),
            4 => self.select(width),
            5 => {
                let mut name = INTRINSICS[next % INTRINSICS.len()];
                if name == "bswap" && width == 8 {
                    name = "ctpop";
                }
                self.intrinsic(name, width)
            }
            6 => {
                self.store([8, 16, 32, 64, 24, 48][next % 6]);
                self.load(width)
            }
            _ if next % 3 == 0 => self.switch(),
            _ => self.load([24, 48][next % 2]),
        }
    }
}

/// What a function calculates.
#[derive(Clone, Copy)]
pub enum Body {
    /// So many operations of all kinds.
    Mixed(usize),
    /// So many multiplications and divisions, whose results are all needed at
    /// the end. This leaves the register allocator few registers.
    Products(usize),
}

impl Function<'_> {
    /// Multiplies only for some inputs, and is one of the factors for others.
    fn conditional_product(&mut self) -> Value {
        let [a, b, on] = [(); 3].map(|()| self.value(32));
        let text = format!("and i32 {}, 1", on.text);
        let bit = self.define(32, &text, |input| on.is[input] & 1);
        let [condition, product] = [(); 2].map(|()| self.name());
        self.line(&format!("{condition} = icmp eq i32 {}, 0", bit.text));
        // Nothing else may use the product, or a rule cannot include it.
        self.line(&format!("{product} = mul i32 {}, {}", a.text, b.text));
        let text = format!("select i1 {condition}, i32 {product}, i32 {}", a.text);
        self.define(32, &text, |input| match bit.is[input] {
            0 => evaluate("mul", 32, [a.is[input], b.is[input], 0]),
            _ => a.is[input],
        })
    }

    fn products(&mut self, count: usize) -> Value {
        let mut products = vec![];
        for _ in 0..count {
            if self.rng.random_ratio(1, 5) {
                products.push(self.conditional_product());
                continue;
            }
            // Divisions by constants use the high half of a product.
            let operation = *["mul", "mul", "udiv", "sdiv"].choose(self.rng).unwrap();
            let width = *[32, 64].choose(self.rng).unwrap();
            products.push(self.binary(operation, width));
        }
        let mut result = self.convert(&products[0], 64);
        for product in &products[1..] {
            let product = self.convert(product, 64);
            let text = format!("xor i64 {}, {}", result.text, product.text);
            let before = result.is;
            result = self.define(64, &text, |input| before[input] ^ product.is[input]);
        }
        result
    }
}

/// A function: its name and text, and results for each input. `number` is that
/// of the first operation in a mixed one.
fn function(
    function: &mut Function,
    name: &str,
    number: usize,
    body: Body,
) -> (String, Vec<Vec<u32>>) {
    let mut result = match body {
        Body::Mixed(steps) => {
            let mut result = function.step(number);
            for _ in 1..steps {
                let next = function.rng.random_range(0..1000);
                result = function.step(next);
            }
            result
        }
        Body::Products(count) => function.products(count),
    };
    let width = if result.width > 32 { 64 } else { 32 };
    if result.width != width {
        result = function.convert(&result, width);
    }
    function.line(&format!("ret i{width} {}", result.text));
    let text = format!(
        "define i{width} @{name}(i32 %a, i32 %b, i32 %c) {{\n{}}}\n",
        function.text
    );
    let results = result.is.map(|value| words(value, width, function.order));
    (text, results.to_vec())
}

/// Compiles random functions, and compares their results. Returns the file with them.
pub fn check_functions(
    model: &TargetModel,
    tools: &Tools,
    library: &[PathBuf],
    (body, count): (Body, usize),
    arguments: &[&str],
) -> PathBuf {
    let (steps, kind) = match body {
        Body::Mixed(steps) => (steps, "operations"),
        Body::Products(steps) => (steps, "products"),
    };
    let mut rng = StdRng::seed_from_u64(steps as u64);
    let order = model.machine.data_endianness;
    let mut memory = vec![0; MEMORY];
    rng.fill(&mut memory[..]);
    let bytes: Vec<_> = memory.iter().map(|byte| format!("i8 {byte}")).collect();
    let mut ir = format!(
        "@memory = global [{MEMORY} x i8] [{}], align 8\n",
        bytes.join(", ")
    );
    let mut tests = vec![];
    for number in 0..count {
        let inputs: [[u32; 3]; INPUTS] =
            std::array::from_fn(|_| std::array::from_fn(|_| random_number(&mut rng, 32) as u32));
        let values = ["%a", "%b", "%c"]
            .iter()
            .enumerate()
            .map(|(index, name)| Value {
                text: name.to_string(),
                width: 32,
                is: inputs.map(|input| input[index].into()),
            });
        let mut state = Function {
            order,
            text: "entry:\n".into(),
            values: values.collect(),
            memory: std::array::from_fn(|_| memory.clone()),
            count: 0,
            block: "entry".into(),
            rng: &mut rng,
        };
        let name = format!("f{number}");
        let (text, results) = function(&mut state, &name, number, body);
        ir += &text;
        tests.push((name, text, inputs, results));
    }
    // The name of a file has at most 255 bytes, also with an ending for the program.
    let arguments_in_name: String = arguments.concat().chars().take(150).collect();
    let name = format!("select-{steps}-{kind}{arguments_in_name}.ll");
    let program = run::compile(tools, &name, &ir, arguments, library);
    let mut caller = program.caller();
    for (name, text, inputs, results) in &tests {
        for (input, expected) in inputs.iter().zip(results) {
            let found = run::call(&program, &mut caller, name, input);
            assert_eq!(found[..expected.len()], expected[..], "{input:x?}\n{text}");
        }
    }
    println!("{count} functions with {steps} {kind} give the right results {arguments:?}");
    tools.path(&name)
}

pub fn check(isa: &str, model: &TargetModel, tools: &Tools) {
    let library = run::library(tools);
    for level in ["-O2", "-O0"] {
        for body in [(Body::Mixed(1), 1000), (Body::Mixed(30), 100)] {
            let arguments = [level, "-verify-machineinstrs"];
            check_functions(model, tools, &library, body, &arguments);
        }
    }
    check_products(isa, model, tools, &library);
    // Copies between the instructions of a rule must keep its flags.
    for (rule, option) in rules::prefer_flags(isa, model) {
        let uses = count_preferred(model, tools, &library, (&rule, &BTreeMap::new()), &option);
        assert!(uses[1] > uses[0], "{option}: {uses:?}");
        for level in ["-O2", "-O0"] {
            for body in [(Body::Mixed(30), 100), (Body::Products(20), 20)] {
                let arguments = [level, "-verify-machineinstrs", &option];
                check_functions(model, tools, &library, body, &arguments);
            }
        }
    }
    // LLVM asks for its copies after it has chosen the registers. This rule needs one more,
    // so the compiler must take the next one for a copy. If it gave up on copies there, it
    // would add 0 instead.
    for (_, option) in rules::prefer(isa, model, "copy_through") {
        let rules = rules::read(isa, model).rules;
        let add = rules.iter().find(|rule| rule.name == "add_constant");
        let zero = BTreeMap::from([("c".to_owned(), 0)]);
        let add = (add.expect("it can add 0"), &zero);
        let uses = count_preferred(model, tools, &library, add, &option);
        assert_eq!(uses[1], uses[0], "{option} adds 0 for a copy");
    }
    if rules::has_test_rules(isa) {
        check_dear_opposite(model, tools);
        check_branches_for_branches(model, tools);
    }
}

/// The branch that selects a value can compare other values that are selected by branches, and so
/// on. LLVM does not look for the later ones itself, and would print `P_SELECT`. There are more
/// than 1,000, and only how many are inside each other has this limit.
fn check_branches_for_branches(model: &TargetModel, tools: &Tools) {
    let ir = "define i32 @choose(i32 %a, i32 %b) {
  %c = icmp ult i32 %a, 210
  %d = icmp ult i32 %b, 203
  %r = select i1 %c, i32 %a, i32 %b
  %s = select i1 %d, i32 %b, i32 %r
  ret i32 %s
}
";
    let prefer = format!(
        "-{}-test-preferred-rule={}",
        model.names.triple,
        test_rules::THROUGH_BRANCHES
    );
    for level in ["-O2", "-O0"] {
        let name = format!("branches-for-branches{level}.ll");
        let arguments = [level, "-verify-machineinstrs", &prefer];
        let program = run::compile(tools, &name, ir, &arguments, &[]);
        let mut caller = program.caller();
        for a in [0, 1, 199, 200, 209, 210, 211, 0x8000_0000, 0xffff_ffff] {
            for b in [0, 200, 202, 203, 204, 0x8000_0000] {
                let expected = if b >= 203 && a < 210 { a } else { b };
                let found = run::call(&program, &mut caller, "choose", &[a, b]);
                assert_eq!(found[0], expected, "{level}: {a:#x}, {b:#x}");
            }
        }

        // Otherwise, this could pass without the later branches. Each joins two values.
        let branches = |constant: u32| (1 << (constant - 200 + 1)) - 1;
        let stop = "-stop-after=finalize-isel";
        let run = tools.llc(&[level, stop, &prefer, "-o", "-"], &tools.path(&name));
        assert!(run.success, "{}", run.errors);
        let found = run.output.matches(" = PHI ").count();
        assert_eq!(found, branches(210) + branches(203), "{level}");
    }
}

/// A comparison whose opposite has a rule, where a branch with the constants 1 and 0 costs less
/// than this rule and `xor` (Q651). The opposite itself uses the rule.
fn check_dear_opposite(model: &TargetModel, tools: &Tools) {
    let function = |name: &str, comparison: &str| {
        format!(
            "define i32 @{name}(i32 %a) {{\n  %x = xor i32 %a, 345\n  \
             %c = icmp {comparison} i32 %x, 0\n  %r = zext i1 %c to i32\n  ret i32 %r\n}}\n"
        )
    };
    let ir = [function("negative", "slt"), function("positive", "sge")].concat();
    for level in ["-O2", "-O0"] {
        let name = format!("dear-opposite{level}.ll");
        let program = run::compile(tools, &name, &ir, &[level, "-verify-machineinstrs"], &[]);
        let mut caller = program.caller();
        for a in [0, 1, 345, 0x7fff_ffff, 0x8000_0000, 0xffff_ffff] {
            let is_negative = u32::from((a as i32) < 0);
            for (name, expected) in [("negative", is_negative), ("positive", 1 - is_negative)] {
                let found = run::call(&program, &mut caller, name, &[a]);
                assert_eq!(found[0], expected, "{level}: {name} of {a:#x}");
            }
        }

        // Otherwise, this could pass without the branch.
        let print = format!("-{}-test-costs", model.names.triple);
        let stop = "-stop-after=instruction-select";
        let run = tools.llc(&[level, stop, &print, "-o", "-"], &tools.path(&name));
        // The costs are in `errors`.
        assert!(run.success, "{}", run.errors);
        let ways = |function: &str| -> Vec<Vec<&str>> {
            let start = format!("costs {function} in ");
            let lines = run.errors.lines().filter(|line| line.starts_with(&start));
            lines.map(|line| line.split(' ').collect()).collect()
        };
        let uses = |function, rule| ways(function).iter().any(|way| way.contains(&rule));
        let [by_rule, by_branch] = [test_rules::SLOW_SIGN, "P_SELECT"];
        assert!(uses("negative", by_rule), "{level}: {}", run.errors);
        assert!(uses("positive", by_branch), "{level}: {}", run.errors);
        assert!(!uses("positive", by_rule), "{level}: {}", run.errors);
    }
}

/// How often the compiler uses a rule with these constants in a small program, without and
/// with an option. A test that prefers a rule could otherwise pass without testing it.
/// The function needs a frame pointer, because only code before the expansion of
/// pseudo-instructions may use a rule that is one itself.
fn count_preferred(
    model: &TargetModel,
    tools: &Tools,
    library: &[PathBuf],
    (rule, constants): (&Rule, &Constants),
    option: &str,
) -> [usize; 2] {
    let source = fs::read_to_string(fixture("preferred.ll")).unwrap();
    let compile = |level, options: &[&str]| {
        let name = format!("preferred{level}{}.ll", options.concat());
        let arguments = [&[level, "-verify-machineinstrs"], options].concat();
        let program = run::compile(tools, &name, &source, &arguments, library);
        let found = run::call(&program, &mut program.caller(), "sum", &[24]);
        assert_eq!(found[0], 24 + 1000, "{arguments:?}");
        let object = ElfFile::read(&tools.path(&format!("{name}.o"))).unwrap();
        rules::count_uses(model, rule, constants, &object.text)
    };
    compile("-O2", &[option]);
    // At -O2, LLVM deletes a comparison that nothing reads.
    let uses = [&[][..], &[option]].map(|options| compile("-O0", options));
    println!(
        "{option}: used `{}` {} times, and {} without it",
        rule.name, uses[1], uses[0]
    );
    uses
}

/// LLVM keeps an operation behind a check of its operand. The simulator stops at
/// an instruction that the manual does not define.
///
/// The rules of Lanai limit the distance of a shift, so that it is defined even
/// if LLVM moves it. So the functions are compiled a second time without this
/// limit. Then only LLVM's flag keeps the shift behind its check.
pub fn check_checks(isa: &str, tools: &Tools) {
    let library = run::library(tools);
    let source = fs::read_to_string(fixture("checks.ll")).unwrap();
    type Calculate = fn(u32, u32) -> u32;
    let functions: [(&str, Calculate, [Range<u32>; 2]); 3] = [
        ("divide", |a, b| a / b, [1..u32::MAX, 5..u32::MAX]),
        ("shift_left", |a, b| a << b, [0..32, 0..21]),
        ("shift_right", |a, b| a >> b, [0..32, 0..21]),
    ];
    let run_all = |name: &str, source: &str, arguments: &[&str]| {
        let program = run::compile(tools, name, source, arguments, &library);
        let mut caller = program.caller();
        for (name, calculate, [first, second]) in &functions {
            for b in [0, 1, 4, 5, 20, 21, 31, 32, 40, 1 << 31] {
                let (a, rounds) = (0x8765_4321, 3);
                let expected = (0..rounds).fold(0_u32, |mut result, _| {
                    if first.contains(&b) {
                        result = result.wrapping_add(calculate(a, b));
                    }
                    if second.contains(&b) {
                        result ^= calculate(a, b);
                    }
                    result
                });
                let found = run::call(&program, &mut caller, name, &[a, b, rounds]);
                assert_eq!(found[0], expected, "{name} {b:#x} {arguments:?}");
            }
        }
    };
    for level in ["-O2", "-O0"] {
        let arguments = [level, "-verify-machineinstrs"];
        run_all(&format!("checks{level}.ll"), &source, &arguments);
        if isa != "lanai" {
            continue;
        }
        let stop = [level, "-stop-after=instruction-select", "-o", "-"];
        let selected = tools.llc(&stop, &fixture("checks.ll"));
        selected.succeeded();
        let start = [&arguments[..], &["-start-after=instruction-select"]].concat();
        let unlimited = without_limits(&selected.output);
        run_all(&format!("unlimited{level}.mir"), &unlimited, &start);
    }
}

/// The functions of LLVM IR to call with three numbers.
fn defined(source: &str) -> impl Iterator<Item = &str> {
    source.lines().filter_map(|line| {
        let name = line.strip_prefix("define i32 @")?.split('(').next()?;
        line.contains("i32 %t").then_some(name)
    })
}

/// Runs functions that use undefined values and still have a defined result. A
/// proof gives such a value one register, and LLVM only does so if the value is
/// not undefined for it.
pub fn check_undefined(tools: &Tools) {
    let input = fixture("undefined.ll");
    let source = fs::read_to_string(&input).unwrap();
    let limits = fs::read_to_string(fixture("limits.ll")).unwrap();
    let library = run::library(tools);
    let mut failures = vec![];

    // LLVM would write a select with `and` and `or`, and use both values.
    let legal = tools.llc(&["-O0", "-stop-after=legalizer", "-o", "-"], &input);
    legal.succeeded();
    let functions: Vec<_> = legal.output.split("\nname:").collect();
    for name in ["select_shifted", "select_i8", "select_i64"] {
        let function = functions.iter().find(|f| f.trim().starts_with(name));
        let function = function.expect("is in the output");
        assert!(function.contains("G_SELECT"), "{name} has no select");
    }

    for level in ["-O0", "-O2"] {
        let print = tools.print_stages();
        let options = [level, "-o", "-", &print[0], &print[1], &print[2]];
        let printed = tools.llc(&options, &input);
        for line in undefined_values(&tools.unused_flags, &printed.errors) {
            failures.push(format!("{level}: {}", line.trim()));
        }

        let arguments = [level, "-verify-machineinstrs"];
        let name = format!("limits{level}.ll");
        let program = run::compile(tools, &name, &limits, &arguments, &library);
        let mut caller = program.caller();
        for name in defined(&limits) {
            for arguments in [[7, 9, 40], [0x8765_4321, 0, 0], [u32::MAX, 0, 0]] {
                let found = run::call(&program, &mut caller, name, &arguments)[0];
                if found != 1 {
                    failures.push(format!("{level}: {name}({arguments:x?}) breaks its limit"));
                }
            }
        }

        let name = format!("undefined{level}.ll");
        let program = run::compile(tools, &name, &source, &arguments, &library);
        let mut caller = program.caller();
        for name in defined(&source) {
            for [a, b] in [[7, 9], [0x8765_4321, 0x1234_5678], [u32::MAX, 0x8000_0001]] {
                let expected = |t: u32| match name {
                    "select_constant_by_parts" if t < 1 << 31 => 7,
                    "select_i1" => a & 1,
                    "select_inside_sum" => a.wrapping_add(b),
                    "select_i8" => a & 0xff,
                    "select_i16" => a & 0xffff,
                    "select_i64" | "select_half" => a.wrapping_sub(b),
                    "frozen_loop" => a.wrapping_add(b.wrapping_mul(5)),
                    "frozen_spilled" => a.wrapping_add(b.wrapping_mul(36)),
                    "undefined_address" => a.wrapping_add(b),
                    "undefined_argument" => a,
                    name if name.starts_with("frozen") => a.wrapping_mul(b),
                    name if name.starts_with("select_") => a,
                    name if name.starts_with("index_") => a,
                    name => panic!("{name} has no expected result"),
                };
                // The others need a negative number, and it is too far for a shift.
                let more: &[u32] = match name {
                    "select_constant_by_parts" => &[40],
                    name if name.starts_with("frozen") => &[40],
                    // `index_of_4` gives other indexes then, right after the vector.
                    name if name.starts_with("index_") => &[40, 72, 104, 136],
                    _ => &[],
                };
                for &t in more.iter().chain(&[u32::MAX, 1 << 31]) {
                    let expected = expected(t);
                    let address = program.symbol(name).expect("is in the program");
                    let found = match caller.call(address, &[a, b, t], 1_000_000) {
                        Ok(call) if call.results[0] == expected => continue,
                        Ok(call) => format!("{:#x}", call.results[0]),
                        Err(failure) => failure.to_string(),
                    };
                    failures.push(format!(
                        "{level}: {name}({a:#x}, {b:#x}, {t:#x}) = {found}, not {expected:#x}"
                    ));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Removes the limit of the distance from the four shifts of `checks.ll` for
/// Lanai, as if its rules did not have it.
fn without_limits(selected: &str) -> String {
    let mut result = String::new();
    // The limited distance, and the one before.
    let mut limit: Option<(&str, &str)> = None;
    let mut removed = 0;
    for line in selected.lines() {
        if let Some((name, operands)) = line.split_once(" = I_AND_R ") {
            let name = name.trim().split(':').next().unwrap();
            limit = Some((name, operands.split(',').next().unwrap()));
        } else if let Some((limited, distance)) = limit
            && let Some(start) = line.strip_suffix(&format!(", {limited}"))
        {
            writeln!(result, "{start}, {distance}").unwrap();
            removed += 1;
            continue;
        }
        writeln!(result, "{line}").unwrap();
    }
    assert_eq!(removed, 4, "{selected}");
    result
}

/// Multiplies with few free registers. The assembler and the encoder refuse
/// equal registers where the ISA does, so LLVM chose none if this compiles.
fn check_products(isa: &str, model: &TargetModel, tools: &Tools, library: &[PathBuf]) {
    let roles = model.abi.registers.roles.iter();
    let free = roles.filter(|role| model.is_allocatable(role.register));
    let body = (Body::Products(2 * free.count()), 20);
    let mut code = String::new();
    let stop = format!("-stop-before={}-asm-printer", model.names.triple);
    for allocator in frames::ALLOCATORS {
        let arguments = [allocator, &["-verify-machineinstrs"]].concat();
        let functions = check_functions(model, tools, library, body, &arguments);
        let run = tools.llc(&[allocator, &[&*stop, "-o", "-"]].concat(), &functions);
        run.succeeded();
        code += &run.output;
    }
    // The test must reach the instructions that it is about.
    let written: HashSet<_> = code.split_whitespace().collect();
    let set = rules::read(isa, model);
    // `frames` tests additions of constants.
    let rules = set
        .rules
        .iter()
        .filter(|rule| frames::offset_rule(rule).is_none());
    let steps = rules.flat_map(|rule| rule.steps());
    let forms = steps.map(|step| &model.syntax.forms[step.form]);
    for form in forms.filter(|form| !form.distinct.is_empty()) {
        let opcode = names::opcode(form.form);
        assert!(written.contains(&*opcode), "LLVM never chose {opcode}");
    }
}
