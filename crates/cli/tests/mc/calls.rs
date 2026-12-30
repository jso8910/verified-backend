//! Runs LLVM's code for random calls and functions in a small interpreter, and
//! checks that every word is where [`Abi::assign`] puts it.
use std::{collections::HashMap, fmt::Write, ops::Range};

use isa_abi::{
    Abi,
    call::{Location, Passing, Value},
};
use isa_spec::{isa_specification::ArchitecturalRegister, machine::Endianness};
use model::TargetModel;
use rand::{RngExt, SeedableRng, rngs::StdRng};

use crate::{
    clang::{ir_value, without_pointers},
    codegen::{assert_error, mir_reg_of},
    tools::Tools,
};

const CALLS: usize = 500;
/// The second is for ISAs whose own call instruction does not reach far.
const CALL: [&str; 2] = ["CALL", "CALL_REGISTER"];
/// The stack pointer in every function, once it has its frame.
const STACK: u32 = 0x8000_0000;
/// Where callees store their arguments and callers their results.
const OUTPUT: u32 = 0x4000;
/// Marks bits that nothing defines.
const JUNK: u64 = 0xdead_beef_dead_beef;
/// The address of `memcpy`.
const MEMCPY: u64 = 0x3fff_0000;

/// What Clang passes directly. Arguments in memory come last.
const TYPES: [&str; 18] = [
    "i32",
    "i64",
    "ptr",
    "i8 signext",
    "i16 zeroext",
    "[1 x i32]",
    "[2 x i32]",
    "[3 x i32]",
    "[9 x i32]",
    "[1 x i64]",
    "[2 x i64]",
    "[4 x i64]",
    "[16 x i32]",
    "ptr byval([1 x i32]) align 4",
    "ptr byval([5 x i32]) align 4",
    "ptr byval([17 x i32]) align 4",
    "ptr byval([18 x i32]) align 8",
    "ptr byval([40 x i32]) align 8",
];
/// Bytes between two arguments in memory, more than the largest one has.
const DISTANCE: u32 = 256;
/// Where the caller has its structures, and the callee its own stack objects.
const STRUCTURES: u32 = 0x10_0000;
const OBJECTS: u32 = 0x9000_0000;

/// Runs generic machine instructions of one function, block after block.
struct Interpreter<'a> {
    order: Endianness,
    /// The names of the registers for arguments.
    arguments: Vec<String>,
    /// Physical and virtual ones.
    registers: HashMap<&'a str, u64>,
    /// Words by address.
    memory: HashMap<u32, u32>,
    lines: std::vec::IntoIter<&'a str>,
    fixed_stack: HashMap<&'a str, u32>,
    /// The addresses in objects that LLVM may take for constant.
    constant: Vec<Range<u32>>,
}

/// Bits of a type such as `s32`, `p0` or `i8`.
fn width(ty: &str) -> u32 {
    match ty {
        "p0" | "ptr" => 32,
        _ => ty[1..].parse().unwrap_or_else(|_| panic!("type {ty}")),
    }
}

pub fn low_bits(value: u64, width: u32) -> u64 {
    value & (u64::MAX >> (64 - width))
}

/// Splits `%1:_(s32)` or `%1(s32)` into the register and its type.
fn typed(operand: &str) -> (&str, u32) {
    let (register, ty) = operand.split_once('(').unwrap_or((operand, "s32)"));
    let register = register.split(':').next().unwrap();
    (register, width(ty.trim_end_matches(')')))
}

impl<'a> Interpreter<'a> {
    /// `mir` is the output of `llc`. Functions start with these registers.
    fn new(
        model: &TargetModel,
        mir: &'a str,
        function: &str,
        registers: &'a [(String, u32)],
    ) -> Self {
        let start = mir.find(&format!("\nname: {function}\n"));
        let start = start.or_else(|| mir.find(&format!("\nname:            {function}\n")));
        let text = &mir[start.unwrap_or_else(|| panic!("no {function} in\n{mir}")) + 1..];
        let text = &text[..text.find("\n...").unwrap()];
        let (header, body) = text.split_once("body:").unwrap();
        let mut fixed_stack = HashMap::new();
        let mut constant = vec![];
        let before_call = STACK + model.abi.registers.return_address.pushed_bytes();
        let objects = header
            .split_once("fixedStack:")
            .map_or("", |(_, text)| text);
        // The other objects on the stack have numbers of their own.
        let objects = objects.split("\nstack:").next().unwrap();
        for object in objects.split("- {").skip(1) {
            let field = |name| {
                let text = object.split_once(name)?.1;
                text.split([',', ' ']).next()
            };
            let offset = field(" offset: ").map_or(0, |offset| offset.parse().unwrap());
            let address = before_call.wrapping_add_signed(offset);
            fixed_stack.insert(field(" id: ").unwrap(), address);
            if field(" isImmutable: ") != Some("false") {
                let size: u32 = field(" size: ").unwrap().parse().unwrap();
                constant.push(address..address + size);
            }
        }
        let lines: Vec<_> = body.lines().map(str::trim).collect();
        Self {
            order: model.machine.data_endianness,
            arguments: {
                let registers = model.abi.call.arguments.iter();
                registers.map(|r| mir_reg_of(model, *r)).collect()
            },
            registers: registers
                .iter()
                .map(|(name, value)| (&**name, (*value).into()))
                .collect(),
            memory: HashMap::new(),
            lines: lines.into_iter(),
            fixed_stack,
            constant,
        }
    }

    /// Runs until an instruction with one of these opcodes, and gives its text.
    /// Calls of `memcpy` only copy.
    fn run_to(&mut self, stops: &[&str]) -> &'a str {
        loop {
            let line = self.lines.next().expect("the function ends too early");
            if self.is_memcpy(line) {
                self.memcpy(line);
                continue;
            }
            if stops.contains(&line.split([' ', ',']).next().unwrap()) {
                return line;
            }
            self.step(line);
        }
    }

    fn is_memcpy(&self, line: &str) -> bool {
        let Some(callee) = CALL
            .iter()
            .find_map(|call| line.strip_prefix(call)?.strip_prefix(' '))
        else {
            return false;
        };
        let callee = callee.split(',').next().unwrap();
        callee == "&memcpy"
            || callee.starts_with('%') && self.registers.get(typed(callee).0) == Some(&MEMCPY)
    }

    fn memcpy(&mut self, line: &str) {
        let used: Vec<_> = self.arguments[..3].to_vec();
        for register in &used {
            assert!(line.contains(&format!("implicit {register}")), "{line}");
        }
        let [to, from, size] = [0, 1, 2].map(|index| self.registers[&*used[index]] as u32);
        self.copy(to, from, size);
        // It may change all of them.
        for register in &self.arguments {
            *self.registers.get_mut(&**register).unwrap() = JUNK;
        }
    }

    fn copy(&mut self, to: u32, from: u32, size: u32) {
        assert_eq!(size % 4, 0);
        for offset in (0..size).step_by(4) {
            let word = self.memory[&(from + offset)];
            self.memory.insert(to + offset, word);
        }
    }

    fn step(&mut self, line: &'a str) {
        let is_header = line.ends_with(':') || line.ends_with('|') || line.is_empty();
        if is_header || line.starts_with("liveins") || line.starts_with("successors") {
            return;
        }
        let line = line.split(" :: ").next().unwrap();
        let (results, line) = line.split_once(" = ").unwrap_or(("", line));
        let results: Vec<_> = results.split(", ").filter(|r| !r.is_empty()).collect();
        // Flags such as `nuw` come before the opcode.
        let start = line.find(|c: char| c.is_ascii_uppercase()).unwrap();
        let (opcode, operands) = line[start..].split_once(' ').unwrap();
        let operands: Vec<_> = operands.split(", ").collect();
        let number = |text: &str| text.parse::<i64>().unwrap() as u64;
        let value = |operand: &str| {
            let (register, width) = typed(operand);
            low_bits(self.registers[register], width)
        };
        let mut result = match opcode {
            "ADJCALLSTACKDOWN" | "ADJCALLSTACKUP" => return,
            "COPY" | "G_INTTOPTR" | "G_ZEXT" => value(operands[0]),
            "G_CONSTANT" => {
                let (ty, text) = operands[0].split_once(' ').unwrap();
                low_bits(number(text), width(ty))
            }
            "G_SEXT" => {
                let unused = 64 - typed(operands[0]).1;
                ((value(operands[0]) << unused) as i64 >> unused) as u64
            }
            "G_ANYEXT" => {
                let width = typed(operands[0]).1;
                value(operands[0]) | JUNK << width
            }
            "G_TRUNC" | "G_ASSERT_SEXT" | "G_ASSERT_ZEXT" => value(operands[0]),
            "G_IMPLICIT_DEF" => JUNK,
            "G_PTR_ADD" => value(operands[0]).wrapping_add(value(operands[1])),
            "G_FRAME_INDEX" => match operands[0].strip_prefix("%fixed-stack.") {
                Some(id) => self.fixed_stack[id].into(),
                None => {
                    let id = operands[0].strip_prefix("%stack.").unwrap();
                    (OBJECTS + DISTANCE * id.parse::<u32>().unwrap()).into()
                }
            },
            "G_MERGE_VALUES" => {
                let parts = operands.iter().rev();
                parts.fold(0, |high, part| high << typed(part).1 | value(part))
            }
            // The low part is first.
            "G_UNMERGE_VALUES" => value(operands[0]),
            "G_LOAD" => {
                let address = value(operands[0]) as u32;
                assert_eq!(typed(results[0]).1, 32, "{line}");
                self.memory[&address].into()
            }
            "G_STORE" => {
                let (stored, address) = (value(operands[0]), value(operands[1]) as u32);
                let is_constant = self.constant.iter().any(|range| range.contains(&address));
                assert!(!is_constant, "changes a constant: {line}");
                let words = words(stored, typed(operands[0]).1, self.order);
                self.memory.extend((address..).step_by(4).zip(words));
                return;
            }
            "G_MEMCPY_INLINE" | "G_MEMCPY" => {
                let [to, from, size] = [0, 1, 2].map(|index| value(operands[index]) as u32);
                self.copy(to, from, size);
                return;
            }
            _ if operands.iter().any(|operand| operand.ends_with("&memcpy")) => MEMCPY,
            // The address of the function to call.
            _ if operands.iter().any(|operand| operand.starts_with('@')) => JUNK,
            _ => panic!("unexpected instruction: {line}"),
        };
        for part in results {
            let (register, width) = typed(part);
            self.registers.insert(register, low_bits(result, width));
            result = result.checked_shr(width).unwrap_or(0);
        }
    }

    fn at(&self, address: u32) -> Option<u32> {
        self.memory.get(&address).copied()
    }

    fn register(&self, name: &str) -> Option<u32> {
        self.registers.get(name).map(|value| *value as u32)
    }
}

/// The words of a value in the order that they have in memory.
pub fn words(value: u64, width: u32, order: Endianness) -> Vec<u32> {
    match (width, order) {
        (..=32, _) => vec![value as u32],
        (_, Endianness::Little) => vec![value as u32, (value >> 32) as u32],
        (_, Endianness::Big) => vec![(value >> 32) as u32, value as u32],
    }
}

/// Makes a constant of a type in [`TYPES`], and gives its words. Each word is
/// different.
fn constant(ty: &str, order: Endianness, next: &mut u32) -> (String, Vec<u32>) {
    let mut word = || {
        *next += 1;
        *next
    };
    if let Some((count, element)) = ty.strip_prefix('[').and_then(|ty| ty.split_once(" x ")) {
        let element = element.trim_end_matches(']');
        let elements = (0..count.parse().unwrap()).map(|_| constant(element, order, next));
        let (texts, words): (Vec<_>, Vec<_>) = elements.unzip();
        let texts: Vec<_> = texts
            .iter()
            .map(|text| format!("{element} {text}"))
            .collect();
        return (format!("[{}]", texts.join(", ")), words.concat());
    }
    match ty {
        "i64" => {
            let value = u64::from(word()) << 32 | u64::from(word());
            (value.to_string(), words(value, 64, order))
        }
        "ptr" => {
            let value = word();
            (format!("inttoptr (i32 {value} to ptr)"), vec![value])
        }
        // Negative, so that the two extensions differ.
        "i8 signext" => {
            let value = -1 - (word() % 100) as i32;
            (value.to_string(), vec![value as u32])
        }
        "i16 zeroext" => {
            let value = -1 - (word() % 1000) as i32;
            (value.to_string(), vec![value as u32 & 0xffff])
        }
        _ => {
            let value = word();
            (value.to_string(), vec![value])
        }
    }
}

/// The type without the attributes after it.
fn bare(ty: &str) -> &str {
    let attributes = [" signext", " zeroext", " byval("];
    let start = attributes.iter().find_map(|text| ty.find(text));
    &ty[..start.unwrap_or(ty.len())]
}

/// The type of a structure that is passed in memory.
fn in_memory(ty: &str) -> Option<&str> {
    Some(ty.split_once(" byval(")?.1.split_once(')')?.0)
}

/// The bits of a register that storing a value of this type puts in memory.
fn stored_bits(ty: &str, register: u32) -> u32 {
    match bare(ty) {
        "i8" => register & 0xff,
        "i16" => register & 0xffff,
        _ => register,
    }
}

fn store(ty: &str, value: &str, address: u32) -> String {
    if let Some(ty) = in_memory(ty) {
        let load = format!("  {value}.copy = load {ty}, ptr {value}, align 4\n");
        return load + store(ty, &format!("{value}.copy"), address).as_str();
    }
    let ty = bare(ty);
    format!("  store {ty} {value}, ptr inttoptr (i32 {address} to ptr)\n")
}

pub fn check(model: &TargetModel, tools: &Tools) {
    let abi = without_pointers(model.abi);
    let order = model.machine.data_endianness;
    let name = |register| mir_reg_of(model, register);
    // Any different values.
    let roles = abi.registers.roles.iter().map(|role| role.register);
    let initial: Vec<_> = (0x700_0000..)
        .zip(roles.filter(|register| register.width == 32))
        .map(
            |(value, register)| match register == abi.registers.stack_pointer {
                true => (name(register), STACK),
                false => (name(register), value),
            },
        )
        .collect();
    let mut rng = StdRng::seed_from_u64(13);
    let mut next = 0x100_0000;
    let mut ir = String::new();
    let mut calls = vec![];
    for call in 0..CALLS {
        let types = (0..1 + call % 8).map(|_| TYPES[rng.random_range(0..TYPES.len())]);
        let types: Vec<_> = types.collect();
        // C promotes narrow variadic arguments.
        let named = types.len() - call / 8 % types.len();
        let is_promoted = |ty: &&str| !ty.contains("ext");
        let variadic: Vec<_> = types[named..].iter().copied().filter(is_promoted).collect();
        let dots = if variadic.is_empty() { "" } else { ", ..." };
        let types = [&types[..named], &variadic].concat();
        let mut memory = HashMap::new();
        let arguments = types.iter().zip((STRUCTURES..).step_by(DISTANCE as usize));
        let (texts, words): (Vec<_>, Vec<_>) = arguments
            .map(|(ty, address)| match in_memory(ty) {
                Some(ty) => {
                    let (_, words) = constant(ty, order, &mut next);
                    memory.extend((address..).step_by(4).zip(words.iter().copied()));
                    (format!("inttoptr (i32 {address} to ptr)"), words)
                }
                None => constant(ty, order, &mut next),
            })
            .unzip();
        let arguments = types.iter().zip(&texts).map(|(ty, v)| format!("{ty} {v}"));
        let arguments: Vec<_> = arguments.collect();
        let parameters = types[..named].iter().enumerate();
        let parameters: Vec<_> = parameters.map(|(i, ty)| format!("{ty} %a{i}")).collect();
        let mut stores = String::new();
        for (index, ty) in types[..named].iter().enumerate() {
            stores += &store(ty, &format!("%a{index}"), OUTPUT + DISTANCE * index as u32);
        }
        // The function may change its own copies.
        for (index, ty) in types[..named].iter().enumerate() {
            if in_memory(ty).is_some() {
                writeln!(stores, "  store i32 0, ptr %a{index}, align 4").unwrap();
            }
        }
        let function_type: Vec<_> = types[..named].iter().map(|ty| bare(ty)).collect();
        writeln!(
            ir,
            "declare void @f{call}({}{dots})\n\
             define void @caller{call}() {{\n  \
             call void ({}{dots}) @f{call}({})\n  ret void\n}}\n\
             define void @callee{call}({}{dots}) {{\n{stores}  ret void\n}}",
            types[..named].join(", "),
            function_type.join(", "),
            arguments.join(", "),
            parameters.join(", "),
        )
        .unwrap();
        let values = types
            .iter()
            .enumerate()
            .map(|(index, ty)| match index < named {
                true => ir_value(ty),
                false => ir_value(ty).variadic(),
            });
        let values: Vec<_> = values.collect();
        calls.push((values, types[..named].to_vec(), words, memory));
    }
    let path = tools.write("random-calls.ll", &ir);
    let run = tools.llc(
        &[
            "-stop-after=irtranslator",
            "-verify-machineinstrs",
            "-o",
            "-",
        ],
        &path,
    );
    run.succeeded();
    for (index, (values, types, words, memory)) in calls.into_iter().enumerate() {
        let mut caller = Interpreter::new(model, &run.output, &format!("caller{index}"), &initial);
        caller.memory = memory;
        check_caller(model, &abi, caller, &values, &words)
            .unwrap_or_else(|error| panic!("caller{index}: {error}"));
        let callee = Interpreter::new(model, &run.output, &format!("callee{index}"), &initial);
        check_callee(model, &abi, callee, &values, &types)
            .unwrap_or_else(|error| panic!("callee{index}: {error}"));
    }
    check_results(model, &abi, tools, &initial);
    check_errors(model, tools);
    println!("{CALLS} calls and functions place their arguments");
}

/// Successive words of each argument.
fn places(abi: &Abi, values: &[Value]) -> (Vec<Vec<Location>>, u32) {
    let assignment = abi.assign(None, values);
    let direct = assignment
        .arguments
        .into_iter()
        .map(|passing| match passing {
            Passing::Direct(words) => words,
            Passing::Indirect(_) => unreachable!("nothing goes by pointer"),
        });
    (direct.collect(), assignment.stack_size)
}

fn check_caller(
    model: &TargetModel,
    abi: &Abi,
    mut code: Interpreter,
    values: &[Value],
    words: &[Vec<u32>],
) -> Result<(), String> {
    let (places, stack_size) = places(abi, values);
    let start = code.run_to(&["ADJCALLSTACKDOWN"]);
    if !start.starts_with(&format!("ADJCALLSTACKDOWN {stack_size}, 0,")) {
        return Err(format!("needs {stack_size} bytes: {start}"));
    }
    let call = code.run_to(&CALL);
    let mut uses = vec![];
    for (place, word) in places.iter().flatten().zip(words.iter().flatten()) {
        let found = match *place {
            Location::Register(register) => {
                let name = mir_reg_of(model, register);
                let found = code.register(&name);
                uses.push(format!("implicit {name}"));
                found
            }
            Location::Stack(offset) => code.at(STACK + offset),
        };
        if found != Some(*word) {
            return Err(format!("{place:?} has {found:x?}, not {word:#x}"));
        }
    }
    let operands: Vec<_> = call.split(", ").collect();
    if !operands.contains(&"csr") {
        return Err(format!("does not say what stays the same: {call}"));
    }
    match uses.iter().find(|used| !operands.contains(&&***used)) {
        Some(missing) => Err(format!("no {missing} in {call}")),
        None => Ok(()),
    }
}

fn check_callee(
    model: &TargetModel,
    abi: &Abi,
    mut code: Interpreter,
    values: &[Value],
    types: &[&str],
) -> Result<(), String> {
    let named = types.len();
    let arguments = STACK + abi.registers.return_address.pushed_bytes();
    let (places, stack_size) = places(abi, &values[..named]);
    for offset in (0..stack_size).step_by(4) {
        code.memory.insert(arguments + offset, 0x600_0000 + offset);
    }
    let before = |code: &Interpreter, place| match place {
        Location::Register(register) => code.register(&mir_reg_of(model, register)),
        Location::Stack(offset) => code.at(arguments + offset),
    };
    let expected = places.iter().zip(types).map(|(words, ty)| {
        let words = words.iter().map(|place| before(&code, *place));
        words
            .map(|word| word.map(|word| stored_bits(ty, word)))
            .collect::<Vec<_>>()
    });
    let expected: Vec<_> = expected.collect();
    // The registers that the function must save, if it is variadic.
    let mut free = &abi.call.arguments[..];
    for place in places.iter().flatten() {
        if let Location::Register(register) = place {
            let index = free.iter().position(|r| r == register);
            free = &free[index.map_or(0, |index| index + 1)..];
        }
    }
    let is_variadic = values.len() > named && !abi.call.variadic_on_stack && stack_size == 0;
    let saved: Vec<_> = free
        .iter()
        .map(|r| before(&code, Location::Register(*r)))
        .collect();

    code.run_to(&["RETURN"]);
    for (index, words) in expected.iter().enumerate() {
        let start = OUTPUT + DISTANCE * index as u32;
        let stored = (start..).step_by(4).map(|address| code.at(address));
        let stored: Vec<_> = stored.take(words.len()).collect();
        if stored != *words {
            return Err(format!("argument {index} is {stored:x?}, not {words:x?}"));
        }
    }
    if is_variadic {
        let first = arguments - 4 * saved.len() as u32;
        let stored: Vec<_> = (first..arguments).step_by(4).map(|a| code.at(a)).collect();
        if stored != saved {
            return Err(format!("saves {stored:x?}, not {saved:x?}"));
        }
    }
    Ok(())
}

/// Checks results of calls and functions, also those too large for registers.
fn check_results(model: &TargetModel, abi: &Abi, tools: &Tools, initial: &[(String, u32)]) {
    let order = model.machine.data_endianness;
    let name = |register: ArchitecturalRegister| mir_reg_of(model, register);
    let mut next = 0x200_0000;
    let mut ir = String::new();
    let mut expected = vec![];
    // Results are never in memory. Those types come last.
    let types = TYPES.iter().filter(|ty| in_memory(ty).is_none());
    for (index, ty) in types.enumerate() {
        let (text, words) = constant(ty, order, &mut next);
        // Attributes come before the type of a result.
        let bare = bare(ty);
        let result = format!("{} {bare}", ty.strip_prefix(bare).unwrap());
        write!(
            ir,
            "define {result} @function{index}() {{\n  ret {bare} {text}\n}}\n\
             declare {result} @f{index}()\n\
             define void @call{index}() {{\n  %r = call {result} @f{index}()\n{}  ret void\n}}\n",
            store(ty, "%r", OUTPUT),
        )
        .unwrap();
        expected.push(words);
    }
    ir += "define void @address(ptr sret(i32) %p) {\n  ret void\n}\n";
    let path = tools.write("results.ll", &ir);
    let run = tools.llc(
        &[
            "-stop-after=irtranslator",
            "-verify-machineinstrs",
            "-o",
            "-",
        ],
        &path,
    );
    run.succeeded();
    let code = |function: &str| Interpreter::new(model, &run.output, function, initial);
    let registers: Vec<_> = abi.call.results.iter().map(|r| name(*r)).collect();
    let address = name(abi.call.arguments[0]);
    for (index, words) in expected.iter().enumerate() {
        let mut function = code(&format!("function{index}"));
        let address = function.register(&address).unwrap();
        let end = function.run_to(&["RETURN"]);
        let in_registers = words.len() <= registers.len();
        for (offset, word) in words.iter().enumerate() {
            let found = match in_registers {
                true => function.register(&registers[offset]),
                false => function.at(address + 4 * offset as u32),
            };
            assert_eq!(found, Some(*word), "word {offset} of {}", TYPES[index]);
            let has_use =
                end.contains(&format!("implicit {}", registers[offset % registers.len()]));
            assert!(!in_registers || has_use, "{end}");
        }
        if in_registers {
            let mut call = code(&format!("call{index}"));
            call.run_to(&CALL);
            let results = registers.iter().map(|r| call.register(r).unwrap());
            let results: Vec<_> = results
                .map(|word| Some(stored_bits(TYPES[index], word)))
                .collect();
            call.run_to(&["RETURN"]);
            let stored = (OUTPUT..).step_by(4).map(|address| call.at(address));
            let stored: Vec<_> = stored.take(words.len()).collect();
            assert_eq!(stored, results[..words.len()], "{}", TYPES[index]);
        }
    }
    if abi.call.returns_result_address {
        let mut function = code("address");
        let address = function.register(&address);
        let end = function.run_to(&["RETURN"]);
        assert_eq!(function.register(&registers[0]), address);
        assert!(end.contains(&format!("implicit {}", registers[0])), "{end}");
    }
}

fn check_errors(model: &TargetModel, tools: &Tools) {
    let refuse = |name: &str, ir: &str, expected: &str| {
        let path = tools.write(name, ir);
        let run = tools.llc(&["-stop-after=irtranslator", "-o", "-"], &path);
        assert_error(&run, expected);
    };
    let tail = "declare void @g()\ndefine void @f() {\n  musttail call void @g()\n  ret void\n}\n";
    refuse("musttail.ll", tail, "musttail");
    if model.idioms.call_register.is_none() {
        let call = "define void @f(ptr %g) {\n  call void %g()\n  ret void\n}\n";
        refuse("indirect.ll", call, "address in a register");
    }
}
