//! Runs a linked ELF program on the ISA specification.
//!
//! A program needs three symbols, which the linker script normally defines:
//!
//! - `vb_output`: a 1-byte store here appends to the output.
//! - `vb_exit`: a 4-byte store here ends the program with that status.
//! - `vb_stack_top`: the end of the stack, which has 1 MiB.
//!
//! The simulator uses the same specification as the generator, so it finds
//! mistakes of the generator but not of the specification.
mod engine;
mod fast;
mod interrupts;
mod load;
mod state;
mod translate;

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    fmt,
    time::{Duration, Instant},
};

use isa_abi::{
    Abi,
    registers::{Preservation, ReturnAddress},
};
use isa_spec::{
    evaluator::{EvalError, Fault, Runner, State as _, StepError},
    machine::{InstructionDecoder, Machine, word_to_bits},
    semantic_matching::BitWord,
    syntax::{OperandNames, ResolvedSyntax},
};

use engine::Engine;
use interrupts::Interrupts;
use load::Region;
use state::{State, number};

/// A machine and an ABI that are checked, for any number of programs. Checking a
/// large machine takes as long as 100,000 instructions or more.
#[derive(Clone)]
pub struct Simulator<'a> {
    machine: &'a Machine,
    abi: Abi,
    /// It has not run anything. Each run gets a copy, because making a new one
    /// would check the machine again.
    runner: Runner<'a>,
    decoder: InstructionDecoder<'a>,
    syntax: Option<&'a ResolvedSyntax<'a>>,
}

/// A program in memory. Each run starts from the same state.
pub struct Program<'a> {
    machine: &'a Machine,
    abi: Abi,
    /// See [`Simulator`].
    runner: Runner<'a>,
    decoder: InstructionDecoder<'a>,
    syntax: Option<&'a ResolvedSyntax<'a>>,
    entry: u32,
    /// The first value of each register, by identifier.
    registers: Vec<Option<BitWord>>,
    /// Memory before the first instruction. The stack is the last one.
    regions: Vec<Region>,
    symbols: HashMap<String, u32>,
    /// Symbols that are places in the program, sorted.
    places: Vec<(u32, String)>,
    devices: Vec<(u32, Device)>,
    stack_top: u32,
}

/// Calls functions of a program. It keeps the instructions that it has decoded,
/// so it is faster than [`Program::call`] for many calls.
pub struct Caller<'a> {
    engine: Engine<'a>,
    program: &'a Program<'a>,
    are_interrupts: bool,
}

/// Memory-mapped, and accepts only stores of its own size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Device {
    Output,
    Exit,
}

impl Device {
    pub fn symbol(self) -> &'static str {
        match self {
            Self::Output => "vb_output",
            Self::Exit => "vb_exit",
        }
    }

    pub fn bytes(self) -> u8 {
        match self {
            Self::Output => 1,
            Self::Exit => 4,
        }
    }
}

/// A program that stored a status to `vb_exit`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exit {
    pub status: u32,
    pub output: Vec<u8>,
    pub steps: u64,
    /// The cost of all instructions that ran, on the machine's default processor.
    pub cycles: u64,
    /// The addresses of all instructions that ran, if they are wanted.
    pub executed: Option<HashSet<u32>>,
}

/// How a program runs.
#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub max_steps: u64,
    pub max_time: Duration,
    /// Whether to collect the addresses of the instructions that run.
    pub records_executed: bool,
    /// Whether to act as [`Program::run_with_interrupts`] does.
    pub has_interrupts: bool,
}

impl Options {
    /// Only a limit for the number of instructions.
    pub fn steps(max_steps: u64) -> Self {
        Self {
            max_steps,
            max_time: Duration::MAX,
            records_executed: false,
            has_interrupts: false,
        }
    }
}

/// A function that returned and kept what the ABI says it must.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    /// Contents of every result register, used or not.
    pub results: Vec<u32>,
    pub output: Vec<u8>,
    pub steps: u64,
    /// Like [`Exit::cycles`].
    pub cycles: u64,
    /// The address and the size in bytes of each load and store, in order.
    pub accesses: Vec<(u32, u16)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub reason: Reason,
    pub pc: u32,
    /// The last symbol at or before the PC, and the distance from it.
    pub location: Option<(String, u32)>,
    /// Assembly at the PC, if it is an instruction.
    pub instruction: Option<String>,
    pub output: Vec<u8>,
    pub steps: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reason {
    Memory {
        address: u32,
        fault: Fault,
    },
    /// A load from a device, or a store of another size.
    Device(Device),
    /// The specification cannot run the instruction.
    Step(String),
    /// The manual does not define the instruction if this holds, as it does.
    Undefined(String),
    StepLimit,
    TimeLimit,
    /// An [interrupt](Program::run_with_interrupts) found this stack pointer.
    OutsideStack(u32),
    /// An instruction left the stack pointer at an address that is not aligned as
    /// the ABI requires, and that no call can leave.
    UnalignedStack(u32),
    /// A called function ended the program.
    Exited(u32),
    /// A called function returned with another value in this register.
    Register(String),
    /// A called function changed its caller's stack at this address.
    Stack(u32),
}

/// Stack that belongs to the caller of [`Program::call`].
const CALLER_BYTES: u32 = 256;

/// How many instructions run between two looks at the clock.
const STEPS_PER_CHECK: u64 = 100_000;

impl Caller<'_> {
    /// Calls functions as [`Program::run_with_interrupts`] runs a program.
    pub fn with_interrupts(mut self) -> Self {
        self.are_interrupts = true;
        self
    }

    /// Like [`Program::call`].
    pub fn call(
        &mut self,
        address: u32,
        arguments: &[u32],
        max_steps: u64,
    ) -> Result<Call, Failure> {
        let program = self.program;
        let engine = &mut self.engine;
        program.call_with(engine, self.are_interrupts, address, arguments, max_steps)
    }
}

impl<'a> Simulator<'a> {
    /// Fails if the machine or the ABI is not valid.
    pub fn new(machine: &'a Machine, abi: &Abi) -> Result<Self, String> {
        let runner = Runner::new(machine)?;
        abi.validate(&machine.isa)?;
        Ok(Self {
            machine,
            abi: abi.clone(),
            runner,
            decoder: machine.decoder()?,
            syntax: None,
        })
    }

    /// Takes the syntax of this machine from the caller. Only the messages of
    /// failures need it, and otherwise each of them prepares it again, which takes
    /// seconds for a large machine. Nothing checks that it is of this machine: a
    /// wrong one only makes the assembly in these messages wrong or missing.
    pub fn with_syntax(self, syntax: &'a ResolvedSyntax<'a>) -> Self {
        Self {
            syntax: Some(syntax),
            ..self
        }
    }

    pub fn load(&self, file: &[u8]) -> Result<Program<'a>, String> {
        load::load(self, file)
    }
}

impl<'a> Program<'a> {
    /// For a single program. [`Simulator::load`] is faster for more of them.
    pub fn load(machine: &'a Machine, abi: &Abi, file: &[u8]) -> Result<Self, String> {
        Simulator::new(machine, abi)?.load(file)
    }

    pub fn symbol(&self, name: &str) -> Option<u32> {
        self.symbols.get(name).copied()
    }

    /// Runs from the entry point until the program exits.
    pub fn run(&self, max_steps: u64) -> Result<Exit, Failure> {
        self.run_with(Options::steps(max_steps))
    }

    /// Like [`Self::run`], but as if interrupts came again and again, which overwrite
    /// the memory below the stack pointer. A correct program does the same as without
    /// them.
    pub fn run_with_interrupts(&self, max_steps: u64) -> Result<Exit, Failure> {
        self.run_with(Options {
            has_interrupts: true,
            ..Options::steps(max_steps)
        })
    }

    pub fn run_with(&self, options: Options) -> Result<Exit, Failure> {
        let mut state = State::new(self);
        state.set(self.machine.isa.pc, self.entry);
        // As after a call, so that the entry point can be a compiled function.
        let registers = &self.abi.registers;
        let sp = self.stack_top - registers.return_address.pushed_bytes();
        state.set(registers.stack_pointer, sp);
        self.set_constants(&mut state);
        let (status, steps) = self.steps(&mut Engine::new(self), &mut state, None, options)?;
        Ok(Exit {
            status: status.expect("only an exit stops the program"),
            output: state.output,
            steps,
            cycles: state.cycles,
            executed: state.executed,
        })
    }

    /// Only the registers that always have the same value by convention, such as
    /// OpenRISC's `r0`, get it. Startup code in C cannot set them.
    fn set_constants(&self, state: &mut State) {
        for &(register, value) in &self.abi.registers.constants {
            state.set(register, value);
        }
    }

    pub fn caller(&self) -> Caller<'_> {
        Caller {
            engine: Engine::new(self),
            program: self,
            are_interrupts: false,
        }
    }

    /// Calls the function at `address` with arguments in registers. Also checks
    /// callee-saved registers, the stack pointer and the caller's stack.
    ///
    /// The program's startup code does not run.
    ///
    /// Panics if there are more arguments than argument registers.
    pub fn call(&self, address: u32, arguments: &[u32], max_steps: u64) -> Result<Call, Failure> {
        self.caller().call(address, arguments, max_steps)
    }

    fn call_with(
        &self,
        engine: &mut Engine,
        are_interrupts: bool,
        address: u32,
        arguments: &[u32],
        max_steps: u64,
    ) -> Result<Call, Failure> {
        let registers = &self.abi.registers;
        let mut state = State::new(self);
        state.accesses = Some(RefCell::default());
        assert!(arguments.len() <= self.abi.call.arguments.len());
        for (&register, &value) in self.abi.call.arguments.iter().zip(arguments) {
            state.set(register, value);
        }
        self.set_constants(&mut state);
        state.set(self.machine.isa.pc, address);
        let reserved = CALLER_BYTES.next_multiple_of(self.abi.stack_alignment);
        // The stack pointer is aligned before the call pushes anything.
        let return_sp = self.stack_top - reserved;
        let entry_sp = return_sp - registers.return_address.pushed_bytes();
        state.set(registers.stack_pointer, entry_sp);
        let return_address = self.unused_address();
        match registers.return_address {
            ReturnAddress::Register(register) => {
                state.set(register, return_address);
            }
            ReturnAddress::Stack { offset } => {
                let slot = entry_sp.wrapping_add_signed(offset);
                let bits = word_to_bits(return_address.into(), 32);
                let bytes = self.machine.data_endianness.bytes_from_bits(&bits);
                for (address, byte) in (slot..).zip(bytes.expect("four bytes")) {
                    state.write_byte(address.into(), byte);
                }
            }
        };

        let mut kept: Vec<_> = registers
            .with(Preservation::Callee)
            .filter(|role| role.register != registers.stack_pointer)
            .map(|role| (role.register, state.get(role.register)))
            .collect();
        kept.push((registers.stack_pointer, return_sp));
        let stack = state.bytes_at(return_sp).to_vec();

        let options = Options {
            has_interrupts: are_interrupts,
            ..Options::steps(max_steps)
        };
        let (status, steps) = self.steps(engine, &mut state, Some(return_address), options)?;
        let fail = |reason| Err(self.failure(reason, &state, steps));
        if let Some(status) = status {
            return fail(Reason::Exited(status));
        }
        for (register, value) in kept {
            if state.get(register) != value {
                let role = registers.get(register).expect("the ABI is valid");
                return fail(Reason::Register(role.name.clone()));
            }
        }
        let mut bytes = (return_sp..).zip(stack.iter().zip(state.bytes_at(return_sp)));
        if let Some((address, _)) = bytes.find(|(_, (before, after))| before != after) {
            return fail(Reason::Stack(address));
        }
        let results = self.abi.call.results.iter();
        let results = results.map(|&register| state.get(register)).collect();
        let accesses = state.accesses.expect("they are wanted").into_inner();
        Ok(Call {
            results,
            accesses: accesses
                .into_iter()
                .map(|(_, a, bytes)| (a, bytes))
                .collect(),
            output: state.output,
            steps,
            cycles: state.cycles,
        })
    }

    /// Runs until the program exits, which returns the status, or reaches the
    /// instruction at `stop`.
    fn steps(
        &self,
        engine: &mut Engine,
        state: &mut State,
        stop: Option<u32>,
        options: Options,
    ) -> Result<(Option<u32>, u64), Failure> {
        let Options { max_steps, .. } = options;
        let start = Instant::now();
        engine.prepare(state);
        state.executed = options.records_executed.then(HashSet::new);
        let mut interrupts = options.has_interrupts.then(|| Interrupts::new(self, state));
        let mut last_sp = state.get(self.abi.registers.stack_pointer);
        for steps in 0..=max_steps {
            if let Some(status) = state.exit_status() {
                return Ok((Some(status), steps));
            }
            if stop == Some(state.get(self.machine.isa.pc)) {
                return Ok((None, steps));
            }
            if steps == max_steps {
                break;
            }
            // Asking for the time at every step would be slow.
            if steps.is_multiple_of(STEPS_PER_CHECK) && start.elapsed() >= options.max_time {
                return Err(self.failure(Reason::TimeLimit, state, steps));
            }
            state.step = steps;
            let pc = state.get(self.machine.isa.pc);
            let reason = match engine.step(state) {
                Ok(cycles) => {
                    if let Some(executed) = &mut state.executed {
                        executed.insert(pc);
                    }
                    state.cycles += u64::from(cycles);
                    None
                }
                Err(reason) => Some(reason),
            };
            let sp = state.get(self.abi.registers.stack_pointer);
            let reason = reason.or_else(|| self.unaligned_stack(last_sp, sp));
            last_sp = sp;
            let interrupted = || interrupts.as_mut()?.step(self, state).err();
            if let Some(reason) = reason.or_else(interrupted) {
                state.set(self.machine.isa.pc, pc);
                return Err(self.failure(reason, state, steps));
            }
        }
        Err(self.failure(Reason::StepLimit, state, max_steps))
    }

    /// Whether an instruction that changed the stack pointer from `last` to `sp` broke
    /// its alignment. Every step keeps it, not only a finished frame, because an
    /// interrupt can come between two steps.
    ///
    /// If a call pushes the return address, the stack pointer is that far below an
    /// aligned address, until the called function moves it to an aligned one.
    fn unaligned_stack(&self, last: u32, sp: u32) -> Option<Reason> {
        let is_aligned = |sp: u32| sp.is_multiple_of(self.abi.stack_alignment);
        let pushed = self.abi.registers.return_address.pushed_bytes();
        let is_after_push = is_aligned(sp.wrapping_add(pushed)) && (sp == last || is_aligned(last));
        (!is_aligned(sp) && !is_after_push).then_some(Reason::UnalignedStack(sp))
    }

    fn reason(&self, error: StepError) -> Reason {
        match error {
            StepError::Eval(EvalError::Memory { address, fault }) => {
                let address = address as u32;
                match self.device_at(address) {
                    Some((_, device)) => Reason::Device(device),
                    None => Reason::Memory { address, fault },
                }
            }
            error => Reason::Step(error.to_string()),
        }
    }

    /// The device that contains `address`, and where it starts.
    fn device_at(&self, address: u32) -> Option<(u32, Device)> {
        let contains = |&(start, device): &(u32, Device)| {
            address
                .checked_sub(start)
                .is_some_and(|offset| offset < device.bytes().into())
        };
        self.devices.iter().copied().find(contains)
    }

    /// An aligned address with nothing at it, for a function to return to.
    fn unused_address(&self) -> u32 {
        let alignment = self.machine.instruction_alignment.max(16);
        let used = |address: u32| {
            let address = u64::from(address);
            self.regions.iter().any(|r| r.range().contains(&address))
        };
        let mut candidates = (0..u32::MAX / alignment).rev().map(|n| n * alignment);
        let unused = candidates.find(|&a| !used(a) && self.device_at(a).is_none());
        unused.expect("a program does not fill memory")
    }

    fn failure(&self, reason: Reason, state: &State, steps: u64) -> Failure {
        let pc = state.get(self.machine.isa.pc);
        Failure {
            reason,
            pc,
            location: self.location(pc),
            instruction: self.instruction(pc, state),
            output: state.output.clone(),
            steps,
        }
    }

    fn location(&self, address: u32) -> Option<(String, u32)> {
        let next = self.places.partition_point(|(start, _)| *start <= address);
        let (start, name) = self.places.get(next.checked_sub(1)?)?;
        Some((name.clone(), address - start))
    }

    fn instruction(&self, address: u32, state: &State) -> Option<String> {
        let bytes = state.bytes_at(address);
        let decoder = self.machine.decoder().ok()?;
        let bytes = &bytes[..bytes.len().min(decoder.max_bytes())];
        let bits = decoder.decode(bytes).ok()?.bits;
        let resolved;
        let syntax = match self.syntax {
            Some(syntax) => syntax,
            None => {
                resolved = self.machine.syntax.resolve(&self.machine.isa).ok()?;
                &resolved
            }
        };
        let instruction = syntax.decode(number(&bits), bits.len()).ok()?;
        let register = |number: u32| {
            let mut roles = self.abi.registers.roles.iter();
            let role = roles.find(|role| u32::from(role.register.identifier) == number)?;
            Some(role.name.clone())
        };
        let target = |distance: i64| {
            let target = address.wrapping_add(distance as u32);
            match self.location(target) {
                Some(place) => format!("{target:#x} <{}>", Place(&place)),
                None => format!("{target:#x}"),
            }
        };
        let names = OperandNames {
            register: &register,
            target: &target,
        };
        syntax.format(&instruction, &names).ok()
    }
}

/// Written `name` or `name+0x10`.
struct Place<'a>(&'a (String, u32));

impl fmt::Display for Place<'_> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self.0 {
            (name, 0) => f.write_str(name),
            (name, offset) => write!(f, "{name}+{offset:#x}"),
        }
    }
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Memory { address, fault } => write!(f, "memory at {address:#x}: {fault}"),
            Self::Device(device) => {
                let (name, bytes) = (device.symbol(), device.bytes());
                write!(f, "`{name}` accepts only stores of {bytes} bytes")
            }
            Self::Step(message) => f.write_str(message),
            Self::Undefined(case) => {
                write!(f, "the manual does not define the instruction if {case}")
            }
            Self::StepLimit => f.write_str("the program did not finish"),
            Self::TimeLimit => f.write_str("the program needs too much time"),
            Self::OutsideStack(sp) => write!(f, "the stack pointer {sp:#x} is outside the stack"),
            Self::UnalignedStack(sp) => write!(f, "the stack pointer {sp:#x} is not aligned"),
            Self::Exited(status) => write!(f, "the function exited with status {status}"),
            Self::Register(name) => write!(f, "the function did not restore {name}"),
            Self::Stack(address) => {
                write!(f, "the function changed its caller's stack at {address:#x}")
            }
        }
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}\n  at {:#x}", self.reason, self.pc)?;
        if let Some(place) = &self.location {
            write!(f, " <{}>", Place(place))?;
        }
        if let Some(instruction) = &self.instruction {
            write!(f, ": {instruction}")?;
        }
        write!(f, "\n  after {} steps", self.steps)?;
        if !self.output.is_empty() {
            write!(f, "\n  output: {:?}", String::from_utf8_lossy(&self.output))?;
        }
        Ok(())
    }
}

impl std::error::Error for Failure {}
