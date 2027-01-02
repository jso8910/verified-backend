//! Tests stack frames, spills, copies and delay slots: random functions in
//! LLVM's machine code text run in the simulator, which also checks the
//! callee-saved registers, the stack pointer and the caller's stack.
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    fmt::Write,
    fs,
    path::Path,
};

use emit::names;
use isa_abi::registers::{Preservation, ReturnAddress};
use isa_spec::{machine::Endianness, syntax::AsmInstruction};
use model::{Access, Base, IdiomOperand, TargetModel};
use rand::{RngExt, SeedableRng, rngs::StdRng, seq::IndexedRandom};
use rules::{
    Node, Rule,
    number::Constants,
    operation::{Binary, Operation},
    stack_pointer,
};
use sim::Program;

use crate::{
    branches::reach,
    codegen::{assert_error, assert_internal_error, format_mir, mir_reg_of, return_mir},
    rules as rule_files,
    run::{call, check_return, compile, library, steps_of},
    test_rules::{self, THROUGH_REGISTER, WITH_FOUR, WITH_THREE},
    tools::{ElfFile, Run, Tools, decode, nop},
};

/// Stack objects: one of the tested size, and one for the registers' contents,
/// which is closer to the stack pointer.
const MAIN: usize = 0;
const NEAR: usize = 1;
/// Bytes that a test uses at the lower end of a variable-size object.
const DYNAMIC_BYTES: i32 = 32;

#[derive(Clone, Debug)]
enum Op {
    Store {
        bytes: u32,
        register: String,
        place: Place,
    },
    Load {
        bytes: u32,
        signed: bool,
        register: String,
        place: Place,
    },
    /// Loads a word through its address in the same register.
    LoadIndirect {
        register: String,
        place: Place,
    },
    /// Loads a word that the caller put on the stack.
    LoadArgument {
        register: String,
        index: usize,
    },
    Copy {
        from: String,
        to: String,
    },
    /// Moves the stack pointer this far below the main object.
    Allocate {
        register: String,
        distance: i32,
    },
    /// Goes to the next instruction.
    Jump,
    Call {
        callee: usize,
        stack: Vec<String>,
    },
}

impl Op {
    /// The registers that it reads by name.
    fn reads(&self) -> &[String] {
        match self {
            Op::Store { register, .. } => std::slice::from_ref(register),
            Op::Copy { from, .. } => std::slice::from_ref(from),
            Op::Call { stack, .. } => stack,
            _ => &[],
        }
    }

    /// The register that it only writes.
    fn result(&self) -> Option<&String> {
        match self {
            Op::Load { register, .. }
            | Op::LoadIndirect { register, .. }
            | Op::LoadArgument { register, .. }
            | Op::Copy { to: register, .. } => Some(register),
            _ => None,
        }
    }

    /// Gives every virtual register a new number where it is written, because
    /// LLVM wants independent values in different ones.
    fn rename(&mut self, numbers: &mut HashMap<String, String>, next: usize) {
        let read = |register: &mut String| {
            if let Some(number) = numbers.get(register) {
                register.clone_from(number);
            }
        };
        match self {
            Op::Store { register, .. } => read(register),
            Op::Copy { from, .. } => read(from),
            Op::Call { stack, .. } => stack.iter_mut().for_each(read),
            _ => {}
        }
        if let Op::Load { register, .. }
        | Op::LoadIndirect { register, .. }
        | Op::LoadArgument { register, .. }
        | Op::Copy { to: register, .. } = self
            && register.starts_with('%')
        {
            let number = format!("%{next}");
            numbers.insert(register.clone(), number.clone());
            *register = number;
        }
    }
}

/// An object and an offset.
type Place = (usize, i32);

#[derive(Clone, Copy, Debug, Default)]
struct Shape {
    /// Of the main object.
    size: u32,
    /// Random operations.
    count: usize,
    stack_arguments: usize,
    callee: Option<usize>,
    has_frame_pointer: bool,
    is_dynamic: bool,
    has_jumps: bool,
    /// Uses this many virtual registers instead of all physical ones.
    virtuals: usize,
}

struct Function {
    shape: Shape,
    near_size: u32,
    ops: Vec<Op>,
}

/// What a function knows of its registers and memory.
struct State {
    order: Endianness,
    registers: HashMap<String, u32>,
    memory: HashMap<Place, u8>,
}

impl State {
    fn store(&mut self, (object, offset): Place, value: u32, bytes: u32) {
        for index in 0..bytes {
            let shift = match self.order {
                Endianness::Little => 8 * index,
                Endianness::Big => 8 * (bytes - 1 - index),
            };
            let byte = (value >> shift) as u8;
            self.memory.insert((object, offset + index as i32), byte);
        }
    }

    fn load(&self, (object, offset): Place, bytes: u32, signed: bool) -> Option<u32> {
        let mut value = 0;
        for index in 0..bytes {
            let index = match self.order {
                Endianness::Little => bytes - 1 - index,
                Endianness::Big => index,
            };
            value = value << 8 | u32::from(*self.memory.get(&(object, offset + index as i32))?);
        }
        let unused = 32 - 8 * bytes;
        Some(match signed {
            true => ((value << unused) as i32 >> unused) as u32,
            false => value,
        })
    }
}

struct Tester<'a> {
    model: &'a TargetModel<'a>,
    sp: String,
    fp: String,
    return_address: Option<String>,
    allocatable: Vec<String>,
    caller_saved: Vec<String>,
    arguments: Vec<String>,
    results: Vec<String>,
}

impl<'a> Tester<'a> {
    fn new(model: &'a TargetModel<'a>) -> Self {
        let registers = &model.abi.registers;
        let name = |register| mir_reg_of(model, register);
        let roles = registers.roles.iter();
        let allocatable = roles.filter(|role| model.is_allocatable(role.register));
        let caller_saved = allocatable
            .clone()
            .filter(|role| role.preservation == Preservation::Caller);
        Self {
            model,
            sp: name(registers.stack_pointer),
            fp: name(registers.frame_pointer),
            return_address: match registers.return_address {
                ReturnAddress::Register(register) => Some(name(register)),
                ReturnAddress::Stack { .. } => None,
            },
            caller_saved: caller_saved.map(|role| name(role.register)).collect(),
            allocatable: allocatable.map(|role| name(role.register)).collect(),
            arguments: model.abi.call.arguments.iter().map(|r| name(*r)).collect(),
            results: model.abi.call.results.iter().map(|r| name(*r)).collect(),
        }
    }

    /// A load or store of a word at `base + offset`, if one instruction can use
    /// these registers.
    fn access(&self, write: bool, value: &str, base: &str, offset: i64) -> Option<String> {
        let model = self.model;
        model
            .instructions
            .iter()
            .enumerate()
            .find_map(|(form, facts)| {
                let [memory] = &facts.memory[..] else {
                    return None;
                };
                let address = memory.address.as_ref()?;
                let syntax = &model.syntax.forms[form];
                if (memory.write, memory.bytes, address.constant) != (write, 4, 0)
                    || facts.transfer.is_some()
                    || facts
                        .implicit
                        .iter()
                        .any(|(_, a)| a.write != model::Write::Never)
                {
                    return None;
                }
                let mut operands = vec![];
                let mut values = vec![];
                let mut is_base_named = false;
                for (index, operand) in facts.operands.iter().enumerate() {
                    let mut find = |wanted: &str| {
                        let registers = operand.registers.iter();
                        let mut named = registers.map(|(n, r)| (*n, mir_reg_of(model, *r)));
                        let (number, _) = named.find(|(_, name)| name == wanted)?;
                        values.push(number as i64);
                        operands.push(wanted.to_owned());
                        Some(())
                    };
                    if address.offset == Some(index) {
                        values.push(offset);
                        operands.push(offset.to_string());
                    } else if address.base == Base::Operand(index) {
                        find(base)?;
                        is_base_named = operand.access.write == model::Write::Never;
                    } else {
                        find(value)?;
                    }
                }
                if let Base::Fixed(register) = address.base {
                    is_base_named = mir_reg_of(model, register) == base;
                }
                let is_plain =
                    operands.iter().filter(|o| *o == value).count() == 1 || value == base;
                // Some forms have no encoding for an offset that others have.
                syntax.encode(&values).ok()?;
                let has_offset = address.offset.is_some() || offset == 0;
                (is_base_named && has_offset && is_plain)
                    .then(|| format_mir(model, form, &operands))
            })
    }

    fn can_be_address(&self, register: &str) -> bool {
        self.access(false, register, register, 0).is_some()
    }

    fn can_be_stack_argument(&self, register: &str) -> bool {
        self.access(true, register, &self.sp, 0).is_some()
    }

    /// Fails if the operation uses something unknown.
    fn step(&self, state: &mut State, op: &Op, stack: &[u32], functions: &[Function]) {
        match op {
            Op::Store {
                bytes,
                register,
                place,
            } => state.store(*place, state.registers[register], *bytes),
            Op::Load {
                bytes,
                signed,
                register,
                place,
            } => {
                let value = state.load(*place, *bytes, *signed).expect("known bytes");
                state.registers.insert(register.clone(), value);
            }
            Op::LoadIndirect { register, place } => {
                let value = state.load(*place, 4, false).expect("known bytes");
                state.registers.insert(register.clone(), value);
            }
            Op::LoadArgument { register, index } => {
                state.registers.insert(register.clone(), stack[*index]);
            }
            Op::Copy { from, to } => {
                state.registers.insert(to.clone(), state.registers[from]);
            }
            Op::Allocate { register, .. } => {
                state.registers.remove(register);
            }
            Op::Jump => {}
            Op::Call { callee, stack } => {
                let arguments = self.arguments.iter().map(|r| state.registers[r]);
                let arguments: Vec<_> = arguments.collect();
                let stack: Vec<_> = stack.iter().map(|r| state.registers[r]).collect();
                let results = self.evaluate(functions, *callee, &arguments, &stack);
                for register in &self.caller_saved {
                    state.registers.remove(register);
                }
                let results = self.results.iter().cloned().zip(results);
                state.registers.extend(results);
            }
        }
    }

    fn start(&self, arguments: &[u32]) -> State {
        State {
            order: self.model.machine.data_endianness,
            registers: self
                .arguments
                .iter()
                .cloned()
                .zip(arguments.iter().copied())
                .collect(),
            memory: HashMap::new(),
        }
    }

    /// The function's results.
    fn evaluate(
        &self,
        functions: &[Function],
        index: usize,
        arguments: &[u32],
        stack: &[u32],
    ) -> Vec<u32> {
        let mut state = self.start(arguments);
        for op in &functions[index].ops {
            self.step(&mut state, op, stack, functions);
        }
        let results = self.results.iter().map(|r| state.registers[r]);
        results.collect()
    }

    fn generate(&self, rng: &mut StdRng, shape: Shape, functions: &[Function]) -> Function {
        let has_fp = shape.has_frame_pointer || shape.is_dynamic;
        let registers: Vec<String> = match shape.virtuals {
            0 => {
                let usable = self.allocatable.iter();
                let usable = usable.filter(|r| !has_fp || **r != self.fp);
                usable.cloned().collect()
            }
            count => (0..count).map(|index| format!("%{index}")).collect(),
        };
        // First the arguments, then a copy of every register.
        let saved = self.arguments.len() + shape.stack_arguments;
        let near = |index: usize| (NEAR, 4 * index as i32);
        let near_size = 4 * (saved + registers.len()) as u32;

        let mut ops: Vec<Op> = vec![];
        // The values do not matter here, only which are known.
        let mut state = self.start(&vec![0; self.arguments.len()]);
        let mut add = |state: &mut State, op: Op| {
            let stack = vec![0; shape.stack_arguments];
            self.step(state, &op, &stack, functions);
            ops.push(op);
        };
        let word = |register: &String, place| Op::Store {
            bytes: 4,
            register: register.clone(),
            place,
        };
        for (index, register) in self.arguments.iter().enumerate() {
            add(&mut state, word(register, near(index)));
        }
        for index in 0..shape.stack_arguments {
            let register = self.arguments[0].clone();
            add(
                &mut state,
                Op::LoadArgument {
                    register: register.clone(),
                    index,
                },
            );
            let place = near(self.arguments.len() + index);
            add(&mut state, word(&register, place));
        }

        let mut distance = 0;
        if shape.is_dynamic {
            // More than the whole frame, so that the stack pointer goes down.
            let used = shape.size + near_size + 4 * registers.len() as u32 + 32;
            let alignment = self.model.abi.stack_alignment.max(DYNAMIC_BYTES as u32);
            distance = used.next_multiple_of(alignment) as i32;
            let register = self.arguments[0].clone();
            add(&mut state, Op::Allocate { register, distance });
        }

        // Gives every register a value that depends on an argument.
        let fill = |rng: &mut StdRng, state: &mut State, add: &mut dyn FnMut(&mut State, Op)| {
            for register in &registers {
                if !state.registers.contains_key(register) {
                    let bytes = *[1, 2, 4, 4].choose(rng).unwrap();
                    let (object, offset) = near(rng.random_range(0..saved));
                    let offset = offset + (rng.random_range(0..4) & !(bytes as i32 - 1));
                    let op = Op::Load {
                        bytes,
                        signed: bytes < 4 && rng.random(),
                        register: register.clone(),
                        place: (object, offset),
                    };
                    add(state, op);
                }
            }
        };
        fill(rng, &mut state, &mut add);

        // Where the accesses can go, and what they have stored.
        let place = |rng: &mut StdRng, bytes: u32| {
            let last = shape.size - bytes;
            let offset = match rng.random_range(0..4) {
                0 if shape.is_dynamic => {
                    let offset = rng.random_range(0..DYNAMIC_BYTES) & !(bytes as i32 - 1);
                    return (MAIN, offset - distance);
                }
                // Around the limits of immediates.
                0 | 1 => {
                    let power = 1u32 << rng.random_range(0..=last.max(1).ilog2());
                    power
                        .saturating_add_signed(rng.random_range(-8..=8))
                        .min(last)
                }
                2 => rng.random_range(0..=last),
                _ => last,
            };
            (MAIN, (offset & !(bytes - 1)) as i32)
        };
        let mut stored: Vec<(Place, u32)> = vec![];
        for index in 0..shape.count {
            let register = registers.choose(rng).unwrap().clone();
            let bytes = *[1, 2, 4, 4].choose(rng).unwrap();
            if shape.has_jumps && index % 4 == 3 {
                add(&mut state, Op::Jump);
            }
            if index == shape.count / 2
                && let Some(callee) = shape.callee
            {
                if shape.virtuals > 0 {
                    for argument in &self.arguments {
                        let from = registers.choose(rng).unwrap().clone();
                        let to = argument.clone();
                        add(&mut state, Op::Copy { from, to });
                    }
                }
                // Next to the call, where a delay slot could be wrong for it.
                if let Some(link) = self.return_address.as_ref().filter(|_| shape.virtuals == 0) {
                    let (from, to) = (self.arguments[0].clone(), link.clone());
                    add(
                        &mut state,
                        match rng.random() {
                            true => Op::Copy { from, to },
                            false => word(link, (MAIN, 0)),
                        },
                    );
                    stored.push(((MAIN, 0), 4));
                    stored.retain(|(place, _)| state.load(*place, 4, false).is_some());
                }
                // The arguments must go below this, which the result shows.
                if shape.is_dynamic {
                    let place = (MAIN, -distance);
                    add(&mut state, word(&self.arguments[0], place));
                    stored = vec![(place, 4)];
                }
                let can_pass = registers
                    .iter()
                    .chain(&self.arguments)
                    .filter(|r| self.can_be_stack_argument(r) && state.registers.contains_key(*r));
                let can_pass: Vec<_> = can_pass.cloned().collect();
                let count = functions[callee].shape.stack_arguments;
                let stack = (0..count).map(|_| can_pass.choose(rng).unwrap().clone());
                let stack = stack.collect();
                add(&mut state, Op::Call { callee, stack });
                fill(rng, &mut state, &mut add);
                continue;
            }
            let op = match (rng.random_range(0..6), stored.choose(rng)) {
                (0, _) => {
                    let from = registers.choose(rng).unwrap().clone();
                    if from == register {
                        continue;
                    }
                    Op::Copy { from, to: register }
                }
                (1 | 2, Some(&(place, 4))) if self.can_be_address(&register) => {
                    Op::LoadIndirect { register, place }
                }
                (1..=3, Some(&((object, offset), stored))) => {
                    let bytes = bytes.min(stored);
                    let part = rng.random_range(0..stored / bytes) * bytes;
                    Op::Load {
                        bytes,
                        signed: bytes < 4 && rng.random(),
                        register,
                        place: (object, offset + part as i32),
                    }
                }
                _ => {
                    let place = place(rng, bytes);
                    stored.push((place, bytes));
                    Op::Store {
                        bytes,
                        register,
                        place,
                    }
                }
            };
            add(&mut state, op);
        }

        // All registers are in use up to here.
        for (index, register) in registers.iter().enumerate() {
            add(&mut state, word(register, near(saved + index)));
        }
        // Results from what was stored last, and from any register.
        for (index, register) in self.results.iter().enumerate() {
            let (place, bytes) = match stored.choose(rng) {
                Some(stored) if index == 0 => *stored,
                _ => (near(saved + rng.random_range(0..registers.len())), 4),
            };
            let op = Op::Load {
                bytes,
                signed: false,
                register: register.clone(),
                place,
            };
            add(&mut state, op);
        }
        let mut numbers = HashMap::new();
        for (index, op) in ops.iter_mut().enumerate() {
            op.rename(&mut numbers, index);
        }
        // LLVM's register allocators expect that nothing computes a virtual
        // register that is never read.
        let mut read = HashSet::new();
        let mut kept = vec![];
        for op in ops.into_iter().rev() {
            let is_unused = |r: &String| r.starts_with('%') && !read.contains(r);
            if !op.result().is_some_and(is_unused) {
                read.extend(op.reads().iter().cloned());
                kept.push(op);
            }
        }
        kept.reverse();
        let ops = kept;
        Function {
            shape,
            near_size,
            ops,
        }
    }

    fn frame_setup(&self, name: &str, bytes: usize) -> String {
        let sp = &self.sp;
        format!("    {name} {bytes}, 0, implicit-def {sp}, implicit {sp}\n")
    }

    /// `callee` is an operand, and `opcode` CALL or CALL_REGISTER.
    fn call(&self, opcode: &str, callee: &str) -> String {
        let link = match &self.return_address {
            Some(register) => format!("implicit-def {register}"),
            None => format!("implicit-def {0}, implicit {0}", self.sp),
        };
        let uses = self.arguments.iter().map(|r| format!(", implicit {r}"));
        let defs = self.results.iter().map(|r| format!(", implicit-def {r}"));
        let registers = uses.chain(defs).collect::<String>();
        format!("    {opcode} {callee}, csr, {link}{registers}\n")
    }

    fn return_results(&self) -> String {
        let text = return_mir(self.model);
        let separator = if text.contains(' ') { "," } else { "" };
        let results: Vec<_> = self
            .results
            .iter()
            .map(|r| format!("implicit {r}"))
            .collect();
        format!("    {text}{separator} {}\n", results.join(", "))
    }

    /// A function in LLVM's machine code text. `objects` are sizes and
    /// alignments.
    fn text(
        &self,
        name: &str,
        objects: &[(u32, u32)],
        stack_arguments: usize,
        is_dynamic: bool,
        has_calls: bool,
        body: &str,
    ) -> String {
        let mut text = format!(
            "---\nname: {name}\ntracksRegLiveness: true\nisSSA: false\n\
             frameInfo:\n  adjustsStack: {has_calls}\n  hasCalls: {has_calls}\n"
        );
        if stack_arguments > 0 {
            text += "fixedStack:\n";
        }
        for index in 0..stack_arguments {
            let offset = 4 * index;
            writeln!(
                text,
                "  - {{ id: {index}, offset: {offset}, size: 4, alignment: 4 }}"
            )
            .unwrap();
        }
        if !objects.is_empty() || is_dynamic {
            text += "stack:\n";
        }
        for (index, (size, alignment)) in objects.iter().enumerate() {
            writeln!(
                text,
                "  - {{ id: {index}, size: {size}, alignment: {alignment} }}"
            )
            .unwrap();
        }
        if is_dynamic {
            let index = objects.len();
            writeln!(
                text,
                "  - {{ id: {index}, type: variable-sized, alignment: 1 }}"
            )
            .unwrap();
        }
        let live = self.arguments.join(", ");
        format!("{text}body: |\n  bb.0:\n    liveins: {live}\n{body}...\n")
    }

    fn function_text(&self, name: &str, functions: &[Function], index: usize) -> String {
        let function = &functions[index];
        let shape = function.shape;
        let result = |register: &str| match register.starts_with('%') {
            true => format!("{register}:gpr"),
            false => register.to_string(),
        };
        let place = |(object, offset): Place| format!("%stack.{object}, {offset}");
        let mut body = String::new();
        let mut state = self.start(&vec![0; self.arguments.len()]);
        let mut block = 0;
        for op in &function.ops {
            let line = match op {
                Op::Store {
                    bytes,
                    register,
                    place: to,
                } => format!("P_FRAME_STORE{} {register}, {}", 8 * bytes, place(*to)),
                Op::Load {
                    bytes,
                    signed,
                    register,
                    place: from,
                } => {
                    let extension = match (bytes, signed) {
                        (4, _) => "",
                        (_, true) => "S",
                        (_, false) => "U",
                    };
                    let (register, from) = (result(register), place(*from));
                    format!("{register} = P_FRAME_LOAD{}{extension} {from}", 8 * bytes)
                }
                Op::LoadIndirect {
                    register,
                    place: from,
                } => {
                    let load = self.access(false, register, register, 0).unwrap();
                    format!("{register} = P_FRAME_ADDR {}\n    {load}", place(*from))
                }
                Op::LoadArgument { register, index } => {
                    format!("{register} = P_FRAME_LOAD32 %fixed-stack.{index}, 0")
                }
                Op::Copy { from, to } => format!("{} = COPY {from}", result(to)),
                Op::Allocate { register, distance } => format!(
                    "{register} = P_FRAME_ADDR %stack.{MAIN}, {}\n    {} = COPY {register}",
                    -distance, self.sp
                ),
                Op::Jump => {
                    block += 1;
                    let mut live: Vec<_> = state.registers.keys().cloned().collect();
                    live.sort_unstable();
                    format!(
                        "JUMP %bb.{block}\n\n  bb.{block}:\n    liveins: {}",
                        live.join(", ")
                    )
                }
                Op::Call { callee, stack } => {
                    let bytes = 4 * stack.len();
                    let mut text = self.frame_setup("ADJCALLSTACKDOWN", bytes);
                    for (index, register) in stack.iter().enumerate() {
                        let store = self.access(true, register, &self.sp, 4 * index as i64);
                        writeln!(text, "    {}", store.unwrap()).unwrap();
                    }
                    text += &self.call("CALL", &format!("&f{callee}"));
                    text += &self.frame_setup("ADJCALLSTACKUP", bytes);
                    text.trim().to_string()
                }
            };
            if matches!(op, Op::Jump) {
                let successor = format!("    successors: %bb.{block}\n");
                // At the start of the block that ends here.
                let start = body
                    .rfind("liveins:")
                    .map_or(0, |i| i + body[i..].find('\n').expect("a whole line") + 1);
                body.insert_str(start, &successor);
            }
            writeln!(body, "    {line}").unwrap();
            let stack = vec![0; shape.stack_arguments];
            self.step(&mut state, op, &stack, functions);
        }
        body += &self.return_results();
        let alignment = self.model.abi.stack_alignment;
        let objects = [(shape.size, alignment), (function.near_size, 4)];
        self.text(
            name,
            &objects,
            shape.stack_arguments,
            shape.is_dynamic,
            shape.callee.is_some(),
            &body,
        )
    }

    /// Calls every function without stack arguments, and gives the number of
    /// instructions that ran.
    fn compare(&self, rng: &mut StdRng, program: &Program, functions: &[Function]) -> u64 {
        let mut steps = 0;
        let mut caller = program.caller();
        for (index, function) in functions.iter().enumerate() {
            if function.shape.stack_arguments > 0 {
                continue;
            }
            let arguments: Vec<u32> = self.arguments.iter().map(|_| rng.random()).collect();
            let name = format!("f{index}");
            let address = program.symbol(&name).expect("is in the program");
            let run = caller.call(address, &arguments, 1_000_000);
            let run = run.unwrap_or_else(|failure| {
                panic!(
                    "{name}: {failure}\n{}",
                    self.function_text(&name, functions, index)
                )
            });
            let expected = self.evaluate(functions, index, &arguments, &[]);
            assert_eq!(
                run.results,
                expected,
                "{arguments:x?}\n{}",
                self.function_text(&name, functions, index)
            );
            steps += run.steps;
        }
        steps
    }
}

/// Without LLVM's passes that remove copies.
const FROM_FRAMES: [&str; 3] = [
    "-start-before=prolog-epilog",
    "-disable-copyprop",
    "-verify-machineinstrs",
];

/// Arguments that select LLVM's greedy, basic and fast register allocators.
pub const ALLOCATORS: [&[&str]; 3] = [&["-O2"], &["-O2", "-regalloc=basic"], &["-O0"]];

/// Whether a function has a frame pointer, and a variable-size object.
const POINTERS: [(bool, bool); 3] = [(false, false), (true, false), (false, true)];

fn pointer_arguments(has_frame_pointer: bool) -> Vec<&'static str> {
    let pointer = match has_frame_pointer {
        true => "-frame-pointer=all",
        false => "-frame-pointer=none",
    };
    [&FROM_FRAMES[..], &[pointer]].concat()
}

/// Copies between all pairs of registers, and from the stack pointer.
fn check_copies(tester: &Tester, tools: &Tools) {
    let argument = &tester.arguments[0];
    let result = &tester.results[0];
    let ret = return_mir(tester.model);
    let separator = if ret.contains(' ') { "," } else { "" };
    let ret = format!("    {ret}{separator} implicit {result}\n");
    let copy = |from: &str, to: &str| match from == to {
        true => String::new(),
        false => format!("    {to} = COPY {from}\n"),
    };
    let mut source = String::new();
    let mut names = vec![];
    for from in &tester.allocatable {
        for to in &tester.allocatable {
            let copies = [copy(argument, from), copy(from, to), copy(to, result)];
            let body = copies.concat() + ret.as_str();
            let name = format!("copy{}", names.len());
            source += &tester.text(&name, &[], 0, false, false, &body);
            names.push(name);
        }
    }
    let pairs = names.len();
    for to in &tester.allocatable {
        let load = tester.access(false, result, to, 0);
        let (true, Some(load)) = (to != argument, load) else {
            continue;
        };
        let store = tester.access(true, argument, &tester.sp, 0).unwrap();
        let body = [
            tester.frame_setup("ADJCALLSTACKDOWN", 16),
            format!("    {store}\n    {to} = COPY {}\n    {load}\n", tester.sp),
            tester.frame_setup("ADJCALLSTACKUP", 16),
            ret.clone(),
        ]
        .concat();
        let name = format!("copy{}", names.len());
        source += &tester.text(&name, &[], 0, false, true, &body);
        names.push(name);
    }
    let program = compile(tools, "copies.mir", &source, &FROM_FRAMES, &[]);
    for name in &names {
        let results = call(&program, &mut program.caller(), name, &[0x1234_5678]);
        assert_eq!(results[0], 0x1234_5678, "{name}");
    }
    println!("{pairs} copies, {} from SP", names.len() - pairs);
}

/// Compiles random functions from the pass that `arguments` name, and runs them.
fn check_functions(
    tester: &Tester,
    tools: &Tools,
    rng: &mut StdRng,
    name: &str,
    shapes: &[Shape],
    arguments: &[&str],
) {
    let mut functions = vec![];
    for shape in shapes {
        functions.push(tester.generate(rng, *shape, &functions));
    }
    let texts = (0..functions.len())
        .map(|index| tester.function_text(&format!("f{index}"), &functions, index));
    let source: String = texts.collect();
    let program = compile(tools, name, &source, arguments, &[]);
    tester.compare(rng, &program, &functions);
}

/// Functions that call each other, where every third has stack arguments.
fn call_shapes(count: usize, base: Shape) -> Vec<Shape> {
    let shapes = (0..count).map(|index| Shape {
        size: base.size + 8 * (index as u32 % 5),
        stack_arguments: if index % 3 == 1 { 1 + index % 4 } else { 0 },
        callee: (index > 0).then(|| index - 1 - index / 2 % index.min(3)),
        ..base
    });
    shapes.collect()
}

fn check_random(tester: &Tester, tools: &Tools, rng: &mut StdRng) {
    let small = Shape {
        size: 16,
        count: 24,
        ..Shape::default()
    };
    let shapes: Vec<_> = (0..60)
        .map(|index| Shape {
            size: 4 * (1 + index % 20),
            ..small
        })
        .collect();
    let mut run = |name, shapes: &[Shape], arguments: &[&str]| {
        check_functions(tester, tools, rng, name, shapes, arguments)
    };
    run("small.mir", &shapes, &FROM_FRAMES);

    // Sizes around the limits of immediates.
    let limits = [7, 8, 9, 10, 11, 12, 13, 15, 16].map(|bits| 1u32 << bits);
    let mut sizes = vec![100_000];
    for limit in limits {
        sizes.extend([limit - 120, limit - 8, limit, limit + 24]);
    }
    for size in &sizes {
        let shape = Shape {
            size: *size,
            count: 5,
            ..small
        };
        for (has_frame_pointer, is_dynamic) in POINTERS {
            let shape = Shape {
                has_frame_pointer,
                is_dynamic,
                ..shape
            };
            let arguments = pointer_arguments(has_frame_pointer);
            run("large.mir", &[shape], &arguments);
        }
    }

    for (has_frame_pointer, is_dynamic) in POINTERS {
        let base = Shape {
            has_frame_pointer,
            is_dynamic,
            count: 16,
            ..small
        };
        let arguments = pointer_arguments(has_frame_pointer);
        let shapes = call_shapes(30, base);
        run("calls.mir", &shapes, &arguments);
    }

    // The register allocator spills.
    let base = Shape {
        virtuals: tester.allocatable.len() + 4,
        ..small
    };
    let shapes = call_shapes(20, base);
    let verify = "-verify-machineinstrs";
    let greedy = ["-start-before=greedy", verify];
    run("greedy.mir", &shapes, &greedy);
    let fast = ["-O0", "-start-before=regallocfast", verify];
    run("fast.mir", &shapes, &fast);
}

/// Frames from LLVM IR, with each register allocator. Rules for large constants
/// must work for the stack pointer, which is the operand and the result. ARM has
/// two for the smaller ones that must not be used there.
fn check_large_frames(tools: &Tools) {
    for words in [6_000, 6_001, 10_001, 25_001] {
        let ir = format!(
            "
            define i32 @large(i32 %a, i32 %b) {{
              %array = alloca [{words} x i32]
              %last = getelementptr [{words} x i32], ptr %array, i32 0, i32 {}
              store volatile i32 %a, ptr %array
              store volatile i32 %b, ptr %last
              %x = load volatile i32, ptr %array
              %y = load volatile i32, ptr %last
              %difference = sub i32 %x, %y
              ret i32 %difference
            }}
            ",
            words - 1
        );
        for allocator in ALLOCATORS {
            let arguments = [allocator, &["-verify-machineinstrs"]].concat();
            let name = format!("large-{words}.ll");
            let program = compile(tools, &name, &ir, &arguments, &[]);
            // This also checks that the stack pointer is restored.
            let results = call(&program, &mut program.caller(), "large", &[50, 8]);
            assert_eq!(results[0], 42, "{words} words, {allocator:?}");
        }
    }
}

/// A large frame while every register is in use, so that only rules without another
/// register can move the stack pointer. On Lanai, a call pushes 4 bytes, and the stack
/// is aligned to 8. The simulator checks the alignment after each instruction.
fn check_steps_without_registers(tester: &Tester, tools: &Tools) {
    let registers = &tester.allocatable;
    let used = registers
        .iter()
        .map(|register| format!("implicit {register}"));
    let used = used.collect::<Vec<_>>().join(", ");
    let text = return_mir(tester.model);
    let separator = if text.contains(' ') { "," } else { "" };
    let sizes = [100_000, 100_004, 100_008, 100_012];
    let mut source = String::new();
    for size in sizes {
        let body = format!("    {text}{separator} {used}\n");
        let mir = tester.text(&format!("full{size}"), &[(size, 4)], 0, false, false, &body);
        let live = tester.arguments.join(", ");
        source += &mir.replacen(&live, &registers.join(", "), 1);
    }
    let program = compile(tools, "no-registers.mir", &source, &FROM_FRAMES, &[]);
    for size in sizes {
        // This also checks that the function restores the stack pointer.
        let mut caller = program.caller().with_interrupts();
        call(&program, &mut caller, &format!("full{size}"), &[7]);
    }
    println!("large frames work without a free register");
}

/// The simulator finds a stack pointer that is not aligned. Here it runs functions
/// with small frames of all sizes that call nothing, and one that calls another. Only
/// a function without a frame that calls nothing leaves the stack pointer as it is.
fn check_small_frames(tester: &Tester, tools: &Tools) {
    let alignment = tester.model.abi.stack_alignment;
    let sizes = 1..=2 * alignment + 4;
    let leaf = |size| {
        format!(
            "define i32 @leaf{size}(i32 %a) {{\n  %x = alloca [{size} x i8]\n  \
             %byte = trunc i32 %a to i8\n  store volatile i8 %byte, ptr %x\n  \
             %loaded = load volatile i8, ptr %x\n  %y = zext i8 %loaded to i32\n  \
             ret i32 %y\n}}\n"
        )
    };
    // The last ones are on the stack, which the function finds without a frame.
    let parameters = (0..16).map(|i| format!("i32 %a{i}")).collect::<Vec<_>>();
    let arguments = (0..16).map(|i| format!("i32 {i}")).collect::<Vec<_>>();
    let (parameters, arguments) = (parameters.join(", "), arguments.join(", "));
    let ir = format!(
        "{}define void @empty() {{\n  ret void\n}}\n\
         define i32 @last({parameters}) noinline {{\n  ret i32 %a15\n}}\n\
         define i32 @caller(i32 %a) {{\n  %x = call i32 @last({arguments})\n  \
         %y = add i32 %x, %a\n  ret i32 %y\n}}\n\
         define i32 @address() noinline {{\n  %x = alloca i32, align {alignment}\n  \
         store volatile i32 0, ptr %x\n  %y = ptrtoint ptr %x to i32\n  ret i32 %y\n}}\n\
         define i32 @through() {{\n  %x = call i32 @address()\n  ret i32 %x\n}}\n",
        sizes.clone().map(leaf).collect::<String>()
    );
    let steps = check_return(tester.model, tools, "return-in-frames.mir");
    for allocator in ALLOCATORS {
        let arguments = [allocator, &["-verify-machineinstrs"]].concat();
        let program = compile(tools, "alignment.ll", &ir, &arguments, &[]);
        let run = |name: &str, argument| {
            let mut caller = program.caller().with_interrupts();
            call(&program, &mut caller, name, &[argument])[0]
        };
        for size in sizes.clone() {
            assert_eq!(run(&format!("leaf{size}"), 77), 77);
        }
        assert_eq!(run("caller", 100), 115);
        // If the caller called from a wrong address, the simulator could not know,
        // but the object of the called function would be at a wrong one.
        for name in ["address", "through"] {
            assert_eq!(run(name, 0) % alignment, 0, "{name} {allocator:?}");
        }
        assert_eq!(steps_of(&program, "empty"), steps, "{allocator:?}");
    }
}

/// Sizes of stack objects for the rules that [`check_steps`] is about.
const FAR: [i64; 2] = [100_000, 523_264];

/// Some rules are correct for values, but would move the stack pointer in unsafe
/// steps. LLVM prefers each of them here, and must still not use it for the stack
/// pointer. The functions run with interrupts, which would notice it.
fn check_steps(isa: &str, model: &TargetModel, tools: &Tools) {
    let set = rule_files::read(isa, model);
    // Without the answer of the prover, the result could be there.
    let is_open = |rule: &Rule| {
        let rule = Rule {
            moves_sp: None,
            ..rule.clone()
        };
        stack_pointer::is_open(model, &rule).unwrap()
    };
    let mut checked = vec![];
    for rule in set.rules.iter().filter(|r| !r.may_move_sp().unwrap()) {
        let Some(name) = far_constant(rule).filter(|_| is_open(rule)) else {
            continue;
        };
        let constants = |size: i64| Constants::from([(name.into(), -size)]);
        let mut sizes = FAR.into_iter();
        let size = sizes.find(|size| rule.applies(model, &constants(*size)) == Ok(true));
        let size = size.unwrap_or_else(|| panic!("no size for {}", rule.name));
        let option = format!("-{}-test-preferred-rule={}", model.names.triple, rule.name);
        for level in ["-O0", "-O2"] {
            check_steps_of(model, tools, rule, size, &constants(size), [level, &option]);
        }
        println!("{} is used, but not for the stack pointer", rule.name);
        checked.push(&*rule.name);
    }
    // The rule that exists for this test.
    let made_for_it = "add_too_high_first";
    let is_there = set.rules.iter().any(|rule| rule.name == made_for_it);
    assert_eq!(checked.contains(&made_for_it), is_there);
}

/// The constant of a rule that adds any constant to any value.
fn far_constant(rule: &Rule) -> Option<&str> {
    let Node::Operation(Operation::Binary(Binary::Add), operands) = &rule.pattern else {
        return None;
    };
    match &operands[..] {
        [Node::Register(_), Node::Constant(name)] => Some(name),
        _ => None,
    }
}

fn check_steps_of(
    model: &TargetModel,
    tools: &Tools,
    rule: &Rule,
    size: i64,
    constants: &Constants,
    [level, option]: [&str; 2],
) {
    let run = |kind: &str, source: &str| {
        let name = format!("{kind}-{}{level}.ll", rule.name);
        let arguments = [level, "-verify-machineinstrs", option];
        let program = compile(tools, &name, source, &arguments, &[]);
        let object = ElfFile::read(&tools.path(&format!("{name}.o"))).unwrap();
        let uses = rule_files::count_uses(model, rule, constants, &object.text);
        (program, uses)
    };
    let value = format!("define i32 @value(i32 %a) {{ %b = add i32 %a, -{size} ret i32 %b }}");
    let (program, uses) = run("value", &value);
    assert!(uses > 0, "{} is not used at {level}", rule.name);
    let results = call(&program, &mut program.caller(), "value", &[size as u32 + 7]);
    assert_eq!(results[0], 7);

    // LLVM can add spill slots to the object, so one of these frames has the size
    // that the rule is for.
    let sizes = (0..=64).step_by(4).map(|less| size - less);
    let functions = sizes.clone().map(|size| {
        format!(
            "define i32 @frame{size}(i32 %a, i32 %b) {{
               %array = alloca [{size} x i8], align 4
               %last = getelementptr i8, ptr %array, i32 {}
               store volatile i32 %a, ptr %array
               store volatile i32 %b, ptr %last
               %x = load volatile i32, ptr %array
               %y = load volatile i32, ptr %last
               %difference = sub i32 %x, %y
               ret i32 %difference
             }}\n",
            size - 4
        )
    });
    let (program, uses) = run("frame", &functions.collect::<String>());
    assert_eq!(uses, 0, "{} moves the stack pointer at {level}", rule.name);
    let mut caller = program.caller().with_interrupts();
    for size in sizes {
        let results = call(&program, &mut caller, &format!("frame{size}"), &[50, 8]);
        assert_eq!(results[0], 42, "{size} {} {level}", rule.name);
    }

    // Before register allocation, the new stack pointer is a value like any other,
    // which LLVM then copies.
    let dynamic = format!(
        "define i32 @dynamic(i32 %a, i1 %again) {{
         entry:
           br label %loop
         loop:
           %memory = alloca i8, i32 {size}, align 4
           %last = getelementptr i8, ptr %memory, i32 {}
           store volatile i32 %a, ptr %memory
           store volatile i32 1, ptr %last
           %x = load volatile i32, ptr %memory
           %y = load volatile i32, ptr %last
           %sum = add i32 %x, %y
           br i1 %again, label %loop, label %end
         end:
           ret i32 %sum
         }}",
        size - 4
    );
    let (program, _) = run("dynamic", &dynamic);
    let mut caller = program.caller().with_interrupts();
    let results = call(&program, &mut caller, "dynamic", &[41, 0]);
    assert_eq!(results[0], 42, "{} {level}", rule.name);
}

/// Copies of the stack pointer in registers that LLVM chooses.
fn check_stack_pointer(isa: &str, tester: &Tester, tools: &Tools) {
    fn few(n: u32, seed: u32) -> u32 {
        (0..n).fold(seed, |seed, i| {
            let first = if i == 0 { 3 } else { 0 };
            (((seed.wrapping_add(i)) ^ first) << 1) ^ i
        })
    }
    fn many(n: u32, seed: u32) -> u32 {
        let mut v: [u32; 8] = std::array::from_fn(|i| seed.wrapping_add(i as u32));
        for i in 0..n {
            let stored = v[0].wrapping_add(i);
            v[0] = v[0].wrapping_add(v[1] ^ stored);
            for k in 1..7 {
                let other = if k % 2 == 1 { i } else { v[k - 2] };
                v[k] = v[k].wrapping_add(v[k + 1] ^ other);
            }
            v[7] = v[7].wrapping_add(stored);
        }
        v.into_iter().fold(0, |a, b| a ^ b)
    }
    fn frame(n: u32, seed: u32) -> u32 {
        let fixed = (0..n).fold(seed, |fixed, i| {
            let more = fixed.wrapping_add(i);
            (more ^ 5).wrapping_add(more)
        });
        fixed ^ seed
    }
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/codegen/stack_pointer.c");
    let library = library(tools);
    for level in ["-O0", "-O1", "-O2", "-Os"] {
        let output = tools.path(&format!("stack_pointer{level}.ll"));
        let options = ["-S", "-emit-llvm", level, "-o", output.to_str().unwrap()];
        tools.clang(&options, &source).succeeded();
        check_copied_class(isa, tester.model, tools, &output);
        let ir = fs::read_to_string(&output).unwrap();
        for allocator in ALLOCATORS {
            let arguments = [allocator, &["-verify-machineinstrs"]].concat();
            let name = format!("stack_pointer{level}.ll");
            let program = compile(tools, &name, &ir, &arguments, &library);
            let functions: [(&str, fn(u32, u32) -> u32); 3] =
                [("few", few), ("many", many), ("frame", frame)];
            for (name, expected) in functions {
                for arguments in [[0, 7], [1, 9], [13, 0x8765_4321]] {
                    let results = call(&program, &mut program.caller(), name, &arguments);
                    let [n, seed] = arguments;
                    assert_eq!(
                        results[0],
                        expected(n, seed),
                        "{name} {level} {allocator:?}"
                    );
                }
            }
        }
    }
}

/// Once registers are chosen, LLVM replaces only operands that it marks `renamable`. It
/// marks none for our targets, because they do not set `AllowRegisterRenaming`. So a
/// register that a rule names stays that register, and two different ones stay different.
fn check_no_renaming(tools: &Tools) {
    let ir = "
        declare void @use(ptr)
        define i32 @near(i32 %a) {
          %x = alloca i32
          store volatile i32 %a, ptr %x
          call void @use(ptr %x)
          %b = load volatile i32, ptr %x
          %c = icmp eq i32 %b, 0
          %d = zext i1 %c to i32
          ret i32 %d
        }
        ";
    let input = tools.write("renaming.ll", ir);
    for allocator in ALLOCATORS {
        let arguments = [allocator, &["-print-after-all", "-o", "/dev/null"]].concat();
        let run = tools.llc(&arguments, &input);
        assert!(run.success, "{}", run.errors);
        // This pass gives the marks, or the fast allocator, which has no such pass.
        let is_allocated = ["(virtregrewriter)", "(regallocfast)"];
        assert!(is_allocated.iter().any(|pass| run.errors.contains(pass)));
        let marked = run.errors.lines().find(|line| line.contains("renamable "));
        assert_eq!(
            marked, None,
            "{allocator:?}: LLVM can replace registers now. Check that it never does so for \
             those that a rule names (Q179), and that the prover still covers two operands \
             with the same value (Q180, docs/prover.md)"
        );
    }
}

/// Rules may name the stack pointer, but no value that is copied to or from it may
/// have a register class with it. LLVM could then use it for that value.
fn check_copied_class(isa: &str, model: &TargetModel, tools: &Tools, input: &Path) {
    let files = emit::emit(model, 0, Some(&rule_files::read(isa, model)), "").unwrap();
    let mut classes = HashMap::new();
    for definition in files["Target.td"].split("\ndef ").skip(1) {
        if let Some((name, rest)) = definition.split_once(" : RegisterClass<") {
            let (registers, _) = rest.split_once(")>").unwrap();
            classes.insert(name.to_lowercase(), registers.to_lowercase());
        }
    }
    let run = tools.llc(&["-stop-after=instruction-select", "-o", "-"], input);
    run.succeeded();
    let sp = mir_reg_of(model, model.abi.registers.stack_pointer);
    let words = |line: &str| -> Vec<String> {
        let words = line.split(|c: char| !(c.is_alphanumeric() || "%$_:".contains(c)));
        words.map(String::from).collect()
    };
    let mut copies = 0;
    // Each function has its own numbers.
    for function in run.output.split("\n...\n") {
        let with_sp = function.lines().map(words);
        for words in with_sp.filter(|words| words.contains(&sp)) {
            for value in words.iter().filter_map(|word| word.strip_prefix('%')) {
                let id = value.split(':').next().unwrap();
                let start = format!("- {{ id: {id}, class: ");
                let Some((_, rest)) = function.split_once(&start) else {
                    continue;
                };
                let class = &classes[rest.split(',').next().unwrap()];
                let register = sp.trim_start_matches('$');
                let has_sp = class.split([',', ' ']).any(|r| r.trim() == register);
                assert!(!has_sp, "{isa}: {words:?}");
                copies += 1;
            }
        }
    }
    assert!(copies >= 6, "{copies} copies");
}

fn check_alignment(tester: &Tester, tools: &Tools) {
    let alignment = 2 * tester.model.abi.stack_alignment;
    let ret = format!("    {}\n", return_mir(tester.model));
    let source = tester.text("aligned", &[(4, alignment)], 0, false, false, &ret);
    let path = tools.write("aligned.mir", &source);
    let run = tools.llc(&["-start-before=prolog-epilog", "-o", "-"], &path);
    assert_error(
        &run,
        "in function 'aligned': a stack object needs more alignment than the stack has",
    );
    assert!(run.errors.contains("aligned"), "{}", run.errors);
}

/// Calls a function that returns the address of an aligned object.
fn check_calls(tester: &Tester, tools: &Tools) {
    let alignment = tester.model.abi.stack_alignment;
    let results = tester.results.iter();
    let addresses = results.map(|r| format!("    {r} = P_FRAME_ADDR %stack.0, 0\n"));
    let body = addresses.collect::<String>() + tester.return_results().as_str();
    let mut source = tester.text("callee", &[(4, alignment)], 0, false, false, &body);
    let body = [
        // Not a multiple of the alignment.
        tester.frame_setup("ADJCALLSTACKDOWN", 4),
        tester.call("CALL", "&callee"),
        tester.frame_setup("ADJCALLSTACKUP", 4),
        tester.return_results(),
    ]
    .concat();
    source += &tester.text("fixed", &[(4, 4)], 0, false, true, &body);
    let (register, sp) = (&tester.arguments[0], &tester.sp);
    let allocate =
        format!("    {register} = P_FRAME_ADDR %stack.0, -256\n    {sp} = COPY {register}\n");
    source += &tester.text(
        "dynamic",
        &[(4, alignment)],
        0,
        true,
        true,
        &(allocate + body.as_str()),
    );
    let program = compile(tools, "aligned.mir", &source, &FROM_FRAMES, &[]);
    for name in ["fixed", "dynamic"] {
        let address = call(&program, &mut program.caller(), name, &[])[0];
        assert!(address.is_multiple_of(alignment), "{name}: {address:#x}");
    }

    // LLVM could otherwise remove what restores the return address.
    if let Some(register) = &tester.return_address {
        let path = tools.write("return.mir", &source);
        let run = tools.llc(&["-run-pass=prolog-epilog", "-o", "-"], &path);
        run.succeeded();
        let returns = run.output.lines().filter(|l| l.contains("RETURN"));
        let read = format!("implicit {register}");
        let reads: Vec<_> = returns
            .map(|line| line.split(',').any(|operand| operand.ends_with(&read)))
            .collect();
        assert_eq!(reads, [false, true, true], "{}", run.output);
    }
}

/// Jumps that are too long for the ISA's instruction, forwards and backwards,
/// while every register is in use.
fn check_long_jumps(tester: &Tester, tools: &Tools) {
    let model = tester.model;
    let Some(reach) = reach(model, model.idioms.jump.form) else {
        println!("jumps reach too far to test long ones");
        return;
    };
    let registers = &tester.allocatable;
    let live = registers.join(", ");
    let mut source = String::new();
    for (index, result) in registers.iter().enumerate() {
        let define = registers.iter().enumerate();
        let define = define.map(|(n, r)| format!("    {r} = P_FRAME_ADDR %stack.0, {}\n", 4 * n));
        let define = define.collect::<String>();
        let copy = match &tester.results[0] {
            to if to == result => String::new(),
            to => format!("    {to} = COPY {result}\n"),
        };
        let returns = copy + tester.return_results().as_str();
        let gap = 2 * reach;
        let body = format!(
            "    successors: %bb.3\n{define}    JUMP %bb.3\n\
             \x20 bb.1:\n    liveins: {live}\n{returns}\
             \x20 bb.2 (align {gap}):\n    successors: %bb.3\n    liveins: {live}\n\
             \x20 bb.3:\n    successors: %bb.1\n    liveins: {live}\n    JUMP %bb.1\n"
        );
        let size = 4 * registers.len() as u32;
        source += &tester.text(&format!("far{index}"), &[(size, 4)], 0, false, false, &body);
    }
    let arguments = [&FROM_FRAMES[..], &["-O0"]].concat();
    let program = compile(tools, "long-jumps.mir", &source, &arguments, &[]);
    let mut caller = program.caller();
    let mut call = |index| call(&program, &mut caller, &format!("far{index}"), &[])[0];
    let first = call(0);
    for (index, register) in registers.iter().enumerate() {
        assert_eq!(call(index), first + 4 * index as u32, "{register}");
    }
    println!("long jumps keep {} registers", registers.len());
}

/// The flags that some rule changes.
fn changed_flags(isa: &str, model: &TargetModel) -> BTreeSet<String> {
    let rules = rule_files::read(isa, model).rules;
    let steps = rules.iter().flat_map(|rule| rule.steps());
    let implicit = steps.flat_map(|step| &model.instructions[step.form].implicit);
    let changed = implicit
        .filter(|(register, access)| register.width == 1 && access.write != model::Write::Never);
    changed.map(|(flag, _)| mir_reg_of(model, *flag)).collect()
}

/// The code that LLVM inserts before it expands pseudo-instructions can change
/// flags. So no instruction may read them until then.
fn check_early_flags(isa: &str, tester: &Tester, tools: &Tools) {
    for flag in changed_flags(isa, tester.model) {
        let end = format!("    {}, implicit {flag}\n", return_mir(tester.model));
        let end = end.replace("RETURN,", "RETURN");
        let mir = tester.text("early", &[], 0, false, false, &end);
        let live = tester.arguments.join(", ");
        let mir = mir.replacen(&live, &format!("{live}, {flag}"), 1);
        let path = tools.write("early-flags.mir", &mir);
        let run = tools.try_llc(&["-start-before=prolog-epilog", "-o", "-"], &path);
        assert_internal_error(run, "in function 'early': an instruction reads ");
    }
}

/// What a long jump changes where every register is in use, if flags are too, or
/// if the frame pointer is the base of the slots that save registers. Reads the
/// code instead of running it, because most ISAs jump very far.
fn check_changes_of_long_jumps(isa: &str, tester: &Tester, tools: &Tools) {
    let model = tester.model;
    let fp = mir_reg_of(model, model.abi.registers.frame_pointer);
    let flags = changed_flags(isa, model);
    let preferred = rule_files::prefer_flags(isa, model).into_iter();
    let mut options: Vec<_> = preferred.map(|(_, option)| option).collect();
    options.push("-O0".into());
    for option in &options {
        for (keeps_flags, is_dynamic) in [(false, false), (true, false), (false, true)] {
            let live = tester.allocatable.iter();
            let live = live.filter(|register| !is_dynamic || **register != fp);
            let live = live.chain(flags.iter().filter(|_| keeps_flags));
            let live = live.cloned().collect::<Vec<_>>().join(", ");
            let body = format!(
                "    successors: %bb.2\n    liveins: {live}\n    JUMP %bb.2\n\
                 \x20 bb.1 (align {}):\n    successors: %bb.2\n    liveins: {live}\n\
                 \x20 bb.2:\n    liveins: {live}\n{}",
                1 << 29,
                tester.return_results(),
            );
            let mir = tester.text("far", &[(4, 4)], 0, is_dynamic, false, &body);
            let mir = mir.replacen(
                &format!("    liveins: {}\n", tester.arguments.join(", ")),
                "",
                1,
            );
            let path = tools.write("changes-of-long-jumps.mir", &mir);
            let own = ["-O0", "-stop-after=branch-relaxation", option, "-o", "-"];
            let run = tools.try_llc(
                &[&["-start-before=prolog-epilog"], &own[..]].concat(),
                &path,
            );
            // A write that nobody reads, which has a mark, changes a flag too.
            let changes_flags = |text: &str| {
                let text = text.replace("implicit-def dead ", "implicit-def ");
                let mut flags = flags.iter();
                flags.any(|flag| text.contains(&format!("implicit-def {flag}")))
            };
            // No rule of this ISA loads an address without changing flags.
            if keeps_flags && isa == "toyflags" {
                let problem = "in function 'far': no rule can load the address of a long jump";
                assert_internal_error(run, problem);
                continue;
            }
            let run = run.unwrap_or_else(|error| panic!("{error}"));
            run.succeeded();
            // The code before the jump, and the block that restores registers.
            let blocks = run.output.split("\n  bb.").skip(1);
            let blocks = blocks.filter(|b| !["0", "1", "2"].iter().any(|n| b.starts_with(n)));
            let code = blocks.collect::<Vec<_>>().join("\n");
            if code.is_empty() {
                println!("jumps reach every address");
                return;
            }
            assert!(code.contains("JUMP_REGISTER"), "{code}");
            assert!(!(keeps_flags && changes_flags(&code)), "{code}");
            // The preferred rule for addresses is used where it does no harm.
            let is_preferred = option.ends_with("symbol_with_flags") && !keeps_flags;
            assert!(!is_preferred || changes_flags(&code), "{code}");
            assert!(
                !(is_dynamic && code.contains(&format!("{fp} = "))),
                "{code}"
            );
        }
    }
    println!("long jumps keep flags and the frame pointer");
}

/// An instruction in a delay slot must not change what the jump reads, which the
/// manual of OpenRISC forbids (section 6.3.1), nor access what the jump writes,
/// such as the return address. Returns how many slots have a useful instruction.
fn check_slots(model: &TargetModel, mut text: &[u8]) -> usize {
    let mut code = vec![];
    while !text.is_empty() {
        let (instruction, size) = decode(model, text).expect("is an instruction");
        code.push(instruction);
        text = &text[size..];
    }
    // The registers that an instruction reads and those that it writes.
    let accessed = |instruction: &AsmInstruction| {
        let facts = &model.instructions[instruction.form];
        let operands = facts.operands.iter().zip(&instruction.operands);
        let named = operands.filter_map(|(facts, value)| {
            let mut registers = facts.registers.iter();
            let (_, register) = registers.find(|(number, _)| number == value)?;
            Some((*register, facts.access))
        });
        let all: Vec<_> = named.chain(facts.implicit.iter().copied()).collect();
        let changeable = |register: &_| model.abi.registers.constant(*register).is_none();
        let those = |wanted: fn(&Access) -> bool| -> HashSet<_> {
            let some = all.iter().filter(|(_, access)| wanted(access));
            some.map(|(r, _)| *r).filter(changeable).collect()
        };
        [those(|a| a.read), those(|a| a.write != model::Write::Never)]
    };
    // Other instructions can have the same form, such as an addition of 0.
    let nop = nop(model);
    let mut used = 0;
    for (index, jump) in code.iter().enumerate() {
        let slots = usize::from(model.instructions[jump.form].delay_slots);
        let [jump_reads, jump_writes] = accessed(jump);
        for slot in &code[index + 1..][..slots] {
            let [reads, writes] = accessed(slot);
            assert!(
                writes.is_disjoint(&jump_reads)
                    && writes.is_disjoint(&jump_writes)
                    && reads.is_disjoint(&jump_writes),
                "{slot:?} is in a slot of {jump:?}"
            );
            used += usize::from(*slot != nop);
        }
    }
    used
}

/// The same functions with and without instructions in delay slots.
fn check_delay_slots(tester: &Tester, tools: &Tools, rng: &mut StdRng) {
    let model = tester.model;
    if model.machine.delay_slots == 0 {
        return;
    }
    let base = Shape {
        size: 16,
        count: 16,
        has_jumps: true,
        ..Shape::default()
    };
    let mut functions = vec![];
    for shape in call_shapes(60, base) {
        functions.push(tester.generate(rng, shape, &functions));
    }
    let texts = (0..functions.len())
        .map(|index| tester.function_text(&format!("f{index}"), &functions, index));
    let source: String = texts.collect();
    let path = tools.write("slots.mir", &source);
    let filler = format!("{}-delay-slot-filler", model.names.triple);
    let run = tools.llc(
        &[
            "-start-before=prolog-epilog",
            "-stop-before=branch-relaxation",
            "-o",
            "-",
        ],
        &path,
    );
    run.succeeded();
    let mut used = vec![];
    let [filled, unfilled] = [filler, format!("{}-asm-printer", model.names.triple)].map(|pass| {
        let start = format!("-start-before={pass}");
        let program = compile(tools, "slots.s.mir", &run.output, &[&start], &[]);
        let object = ElfFile::read(&tools.path("slots.s.mir.o")).unwrap();
        used.push(check_slots(model, &object.text));
        let mut rng = StdRng::seed_from_u64(1);
        tester.compare(&mut rng, &program, &functions)
    });
    assert!(filled < unfilled && used[0] > 0, "no delay slot was filled");
    println!(
        "delay slots: {} filled, {filled} instead of {unfilled} instructions ran",
        used[0]
    );
}

/// A call to an address that is loaded right before.
fn check_call_register(tester: &Tester, tools: &Tools) {
    let model = tester.model;
    let Some(steps) = &model.idioms.call_register else {
        return;
    };
    // The last step can name the register, and no step changes it.
    let last = steps.last().expect("has instructions");
    let operand = last
        .operands
        .iter()
        .position(|o| *o == IdiomOperand::Argument);
    let named = &model.instructions[last.form].operands[operand.unwrap()].registers;
    let mut named = named.iter().map(|(_, r)| mir_reg_of(model, *r));
    let [first, second] = &tester.arguments[..2] else {
        unreachable!()
    };
    assert!(named.any(|name| name == *second));
    let body = format!(
        "    P_FRAME_STORE32 {first}, %stack.0, 0\n    P_FRAME_STORE32 {second}, %stack.1, 0\n\
         {}    {first} = P_FRAME_LOAD32 %stack.1, 0\n    {second} = P_FRAME_LOAD32 %stack.0, 0\n\
         {}{}{}",
        tester.frame_setup("ADJCALLSTACKDOWN", 0),
        tester.call("CALL_REGISTER", second),
        tester.frame_setup("ADJCALLSTACKUP", 0),
        tester.return_results(),
    );
    let mut source = tester.text("caller", &[(4, 4), (4, 4)], 0, false, true, &body);
    let result = &tester.results[0];
    let mut callee = String::new();
    if result != first {
        writeln!(callee, "    {result} = COPY {first}").unwrap();
    }
    for other in &tester.results[1..] {
        writeln!(callee, "    {other} = COPY {result}").unwrap();
    }
    callee += &tester.return_results();
    source += &tester.text("callee", &[], 0, false, false, &callee);
    let program = compile(tools, "register.mir", &source, &FROM_FRAMES, &[]);
    let address = program.symbol("callee").expect("is in the program");
    assert_eq!(
        call(&program, &mut program.caller(), "caller", &[address, 77])[0],
        77
    );
}

/// The name of the constant if the rule adds one to a register.
pub fn offset_rule(rule: &Rule) -> Option<&str> {
    match &rule.pattern {
        Node::Operation(Operation::Binary(Binary::Add), operands) => match &operands[..] {
            [Node::Register(_), Node::Constant(name)] => Some(name),
            _ => None,
        },
        _ => None,
    }
}

/// Stack addresses at offsets whose rule needs registers that differ. LLVM looks
/// for these registers after register allocation.
fn check_distinct(isa: &str, model: &TargetModel, tools: &Tools) {
    let set = rule_files::read(isa, model);
    let result = mir_reg_of(model, model.abi.call.results[0]);
    for rule in &set.rules {
        let steps = rule.steps().iter();
        let forms = steps.map(|step| &model.syntax.forms[step.form]);
        let forms = forms.filter(|form| !form.distinct.is_empty());
        let opcodes: Vec<_> = forms.map(|form| names::opcode(form.form)).collect();
        let Some(name) = offset_rule(rule).filter(|_| !opcodes.is_empty()) else {
            continue;
        };
        let mut likely = (1..1 << 16).flat_map(|number| [number, -number]);
        let applies = |number: &i32| {
            let constants = [(name.to_owned(), i64::from(*number))].into();
            rule.applies(model, &constants).unwrap()
        };
        let constant = likely.find(applies).expect("the rule applies to a number");
        // The object is a few bytes from the stack or frame pointer.
        let addresses: String = (-64..=64)
            .map(|step| {
                let offset = constant + step;
                format!("    {result} = P_FRAME_ADDR %stack.0, {offset}\n")
            })
            .collect();
        let return_mir = return_mir(model);
        let mir = format!(
            "name: address\nstack:\n  - {{ id: 0, size: 4, alignment: 4 }}\n\
             body: |\n  bb.0:\n{addresses}    {return_mir}, implicit {result}\n...\n"
        );
        let mir = mir.replace("RETURN,", "RETURN");
        let path = tools.write("distinct.mir", &mir);
        let stop = format!("-stop-before={}-asm-printer", model.names.triple);
        // Another way can be cheaper. This is about the registers of this rule.
        let triple = &model.names.triple;
        let prefer = format!("-{triple}-test-preferred-rule={}", rule.name);
        let arguments = [&FROM_FRAMES[..], &[&prefer, &stop, "-o", "-"]].concat();
        let run = tools.llc(&arguments, &path);
        run.succeeded();
        for opcode in &opcodes {
            assert!(run.output.contains(opcode), "no {opcode} in {}", run.output);
        }
        // The encoder refuses equal registers.
        let object = tools.path("distinct.o");
        let output = [&prefer, "-filetype=obj", "-o", object.to_str().unwrap()];
        let arguments = [&FROM_FRAMES[..], &output].concat();
        tools.llc(&arguments, &path).succeeded();
        println!("stack addresses keep registers of {} apart", rule.name);
    }
}

pub fn check(isa: &str, model: &TargetModel, tools: &Tools) {
    let tester = Tester::new(model);
    let mut rng = StdRng::seed_from_u64(16);
    check_copies(&tester, tools);
    check_random(&tester, tools, &mut rng);
    check_alignment(&tester, tools);
    check_calls(&tester, tools);
    check_long_jumps(&tester, tools);
    check_changes_of_long_jumps(isa, &tester, tools);
    check_early_flags(isa, &tester, tools);
    check_call_register(&tester, tools);
    check_delay_slots(&tester, tools, &mut rng);
    check_distinct(isa, model, tools);
    check_small_frames(&tester, tools);
    check_stack_pointer(isa, &tester, tools);
    check_large_frames(tools);
    check_steps_without_registers(&tester, tools);
    check_no_renaming(tools);
    check_steps(isa, model, tools);
}

/// LLVM's scavenger saves registers in slots of its own when none is free. An
/// access to such a slot must not need another register, even if the first rule
/// that fits does. LLVM would look for one without knowing which slots are in use.
pub fn check_scavenger_slots(isa: &str, model: &TargetModel, tools: &Tools) {
    if !rule_files::has_test_rules(isa) {
        println!("only {} has a rule for this", test_rules::ISA);
        return;
    }
    let roles = model.abi.registers.roles.iter();
    let registers: Vec<_> = roles
        .filter(|role| model.is_allocatable(role.register))
        .map(|role| format!("${}", names::register(role).to_lowercase()))
        .collect();
    // No instruction reaches this far, so the address needs registers. All of
    // them are in use before and after.
    let store = |offset: i64, preferred: Option<&str>| {
        let mir = format!(
            "---\nname: slots\ntracksRegLiveness: true\nselected: true\n\
             stack:\n  - {{ id: 0, size: 8000, alignment: 4 }}\nbody: |\n\
             \x20 bb.0:\n    liveins: {}\n\
             \x20   P_FRAME_STORE32 {}, %stack.0, {offset}\n\
             \x20   RETURN implicit {}\n...\n",
            registers.join(", "),
            registers[0],
            registers.join(", implicit "),
        );
        let input = tools.write("scavenger-slots.mir", &mir);
        let mut options = vec![
            "-run-pass=prolog-epilog".to_owned(),
            "-verify-machineinstrs".into(),
            "-o".into(),
            "-".into(),
        ];
        let prefer = |rule| format!("-{}-test-preferred-rule={rule}", model.names.triple);
        options.extend(preferred.map(prefer));
        let options: Vec<_> = options.iter().map(String::as_str).collect();
        tools.try_llc(&options, &input)
    };
    let run = store(6000, Some(THROUGH_REGISTER)).unwrap();
    run.succeeded();
    // Otherwise the scavenger saved nothing, and this tests nothing.
    assert!(run.output.contains("(store (s32) into %stack.1)"));

    // The compiler has places for three new values. The work list refuses rules that need
    // more, see `frame_values.rs`. With such a rule, the compiler must stop, and never use
    // a place twice.
    let saved = |run: &Run| {
        (1..=4)
            .filter(|n| run.output.contains(&format!("into %stack.{n})")))
            .count()
    };
    let run = store(test_rules::FAR, Some(WITH_THREE)).unwrap();
    run.succeeded();
    assert_eq!(saved(&run), 3, "{}", run.output);
    let error = store(test_rules::FAR, Some(WITH_FOUR)).err().unwrap();
    let wanted = "Cannot scavenge register without an emergency spill slot";
    assert!(error.contains(wanted), "{error}");
    // Without the option, it takes a way that needs less.
    let run = store(test_rules::FAR, None).unwrap();
    run.succeeded();
    assert!(saved(&run) <= 3, "{}", run.output);
}
