//! TRIAL, not meant to be kept: ways to make the simulator faster, to measure them.
//! `docs` and tests of the project do not know it. See
//! target/agent-tasks/next-steps/faster-simulator.md in the main checkout.
use std::collections::HashMap;

use isa_spec::{
    cost::Cost,
    evaluator::{PreparedInstruction, ReadState, WriteSet, evaluate},
    instruction_semantics::{Effect, Expr, OperandRef, RegisterRef, constant},
    isa_specification::DecodedInstruction,
    machine::{InstructionDecoder, Machine},
    semantic_matching::{BitWord, MachineState},
};

use crate::{Exit, Failure, Options, Program, Reason, interrupts::Interrupts, state::State};

/// Which parts are the fast ones.
#[derive(Clone, Copy, Debug)]
pub struct Variant {
    /// Decode each address once, instead of fetching its bytes and hashing them.
    pub by_address: bool,
    /// Keep the buffers of the writes. Only for `Evaluator::Isa`.
    pub reuse: bool,
    pub evaluator: Evaluator,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Evaluator {
    /// That of isa-spec: trees with numbers of 128 bits.
    Isa,
    /// Trees with numbers of 64 bits, and the registers' numbers filled in.
    Narrow,
    /// A flat list of steps with numbers of 64 bits.
    Steps,
}

/// The state, but the PC register reads as an instruction sees it.
struct WithPc<'a, 'b> {
    state: &'a State<'b>,
    pc: BitWord,
    value: BitWord,
}

type Checked<T> = Result<T, isa_spec::evaluator::Fault>;

impl ReadState for WithPc<'_, '_> {
    fn read_register(&self, selector: BitWord) -> Checked<BitWord> {
        match selector == self.pc {
            true => Ok(self.value),
            false => self.state.read_register(selector),
        }
    }
    fn register_width(&self, selector: BitWord) -> Checked<u16> {
        self.state.register_width(selector)
    }
    fn read_byte(&self, address: u128) -> Checked<u8> {
        self.state.read_byte(address)
    }
    fn check_store(&self, address: u128) -> Checked<()> {
        self.state.check_store(address)
    }
    fn check_access(&self, address: u128, bytes: u16) -> Checked<()> {
        self.state.check_access(address, bytes)
    }
}

/// An instruction that was decoded, at one address if `by_address`.
struct Ready {
    prepared: PreparedInstruction,
    bytes: u32,
    names_pc: bool,
    /// Slots if it transfers control, also if the encoding does not show it.
    transfer_slots: u8,
    code: Code,
}

enum Code {
    Isa,
    Narrow(Narrow),
    Steps(Steps),
}

struct Narrow {
    undefined: Vec<Node>,
    effects: Vec<NodeEffect>,
    cycles: Vec<Node>,
    without_effect: Option<u16>,
}

enum NodeEffect {
    Register { guard: Node, register: usize, value: Node },
    Memory { guard: Node, address: Node, value: Node, bytes: u8 },
}

/// Like `Expr`, with everything known filled in. The value has no more bits than
/// its width.
enum Node {
    Const(u64),
    Register(usize),
    Memory(Box<Node>, u8),
    Unary(Op, u8, u8, Box<Node>),
    Binary(Op, u8, Box<[Node; 2]>),
    Flag(Op, u8, Box<[Node; 3]>),
    Select(Box<[Node; 3]>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    Add,
    Sub,
    Mul,
    Divide,
    Remainder,
    And,
    Or,
    Xor,
    ShiftLeft,
    ShiftRight,
    ShiftRightSigned,
    Rotate,
    Equal,
    Less,
    LessSigned,
    /// `c` is the width of the second operand.
    Concat,
    Not,
    CountOnes,
    /// `c` is the lowest bit.
    Extract,
    /// `c` is the width before.
    SignExtend,
    AddCarry,
    AddOverflow,
    SubCarry,
    SubOverflow,
    /// Not in trees: `c` is the condition.
    Select,
    Copy,
    /// `a` is the address, `width` counts bytes.
    Load,
    /// Remembers a store of `b` to `a`.
    Store,
    /// Jumps forward to step `b` if `a` is 0.
    Skip,
    /// Leaves the instruction to isa-spec if `a` is not 0.
    Stop,
}

fn mask(width: u8) -> u64 {
    u64::MAX >> (64 - width)
}

fn signed(value: u64, width: u8) -> i64 {
    let unused = 64 - width;
    (value << unused) as i64 >> unused
}

/// The value of all operations without memory. `c` as described at [`Op`].
#[inline(always)]
fn calculate(op: Op, width: u8, a: u64, b: u64, c: u64) -> u64 {
    let mask = mask(width);
    let sign = |value: u64| value >> (width - 1) & 1;
    match op {
        Op::Add => a.wrapping_add(b) & mask,
        Op::Sub => a.wrapping_sub(b) & mask,
        Op::Mul => a.wrapping_mul(b) & mask,
        Op::Divide => a.checked_div(b).unwrap_or(mask),
        Op::Remainder => a.checked_rem(b).unwrap_or(a),
        Op::And => a & b,
        Op::Or => a | b,
        Op::Xor => a ^ b,
        Op::ShiftLeft if b >= width.into() => 0,
        Op::ShiftLeft => a << b & mask,
        Op::ShiftRight if b >= width.into() => 0,
        Op::ShiftRight => a >> b,
        Op::ShiftRightSigned => (signed(a, width) >> b.min(63)) as u64 & mask,
        Op::Rotate => match b % u64::from(width) {
            0 => a,
            by => (a >> by | a << (u64::from(width) - by)) & mask,
        },
        Op::Equal => (a == b).into(),
        Op::Less => (a < b).into(),
        Op::LessSigned => (signed(a, width) < signed(b, width)).into(),
        Op::Concat => a << c | b,
        Op::Not => !a & mask,
        Op::CountOnes => u64::from(a.count_ones()) & mask,
        Op::Extract => a >> c & mask,
        Op::SignExtend => signed(a, c as u8) as u64 & mask,
        Op::AddCarry => (u128::from(a) + u128::from(b) + u128::from(c) > mask.into()).into(),
        Op::SubCarry => (u128::from(a) >= u128::from(b) + u128::from(c)).into(),
        Op::AddOverflow => {
            let sum = a.wrapping_add(b).wrapping_add(c);
            sign(!(a ^ b) & (a ^ sum))
        }
        Op::SubOverflow => {
            let difference = a.wrapping_sub(b).wrapping_sub(c);
            sign((a ^ b) & (a ^ difference))
        }
        Op::Select => {
            if c == 1 {
                a
            } else {
                b
            }
        }
        Op::Copy => a,
        Op::Load | Op::Store | Op::Skip | Op::Stop => unreachable!("not a calculation"),
    }
}

/// Fills in fields, derived values and the PC, and calculates what does not depend
/// on the state. (isa-spec has the same function for itself, without the PC.)
fn resolve(expr: Expr, instruction: &DecodedInstruction, pc: Option<(u128, BitWord)>) -> Expr {
    let expr = match expr {
        Expr::Const { .. } => return expr,
        Expr::Operand(
            OperandRef::ImmediateField(name)
            | OperandRef::RegisterField(RegisterRef::FromField(name)),
        ) => {
            let field = instruction.field_value(&name).expect("is prepared");
            return constant(field.to_int(), field.len() as u16);
        }
        Expr::Operand(OperandRef::RegisterField(RegisterRef::Fixed {
            register,
            identifier_width,
        })) => return constant(register.0.into(), identifier_width),
        Expr::DerivedValue(name) => {
            let mut values = instruction.form.derived_values.iter();
            let value = values.find(|value| value.name == name).unwrap();
            return resolve(value.value.clone(), instruction, pc);
        }
        Expr::Select {
            condition,
            when_true,
            when_false,
        } => match resolve(*condition, instruction, pc) {
            Expr::Const { value: 1, .. } => return resolve(*when_true, instruction, pc),
            Expr::Const { .. } => return resolve(*when_false, instruction, pc),
            condition => Expr::Select {
                condition: Box::new(condition),
                when_true: Box::new(resolve(*when_true, instruction, pc)),
                when_false: Box::new(resolve(*when_false, instruction, pc)),
            },
        },
        expr => expr.map_children(|child| resolve(child, instruction, pc)),
    };
    if let (Expr::ReadRegister { register, .. }, Some((number, value))) = (&expr, pc)
        && matches!(**register, Expr::Const { value, .. } if value == number)
    {
        return constant(value.value, value.width);
    }
    let mut foldable = !matches!(expr, Expr::ReadRegister { .. } | Expr::ReadMemory { .. });
    expr.visit_children(|child| foldable &= matches!(child, Expr::Const { .. }));
    if !foldable {
        return expr;
    }
    let value = evaluate(&expr, &MachineState::default()).expect("is prepared");
    constant(value.value, value.width)
}

fn is_false(guard: &Expr) -> bool {
    match guard {
        Expr::Const { value, .. } => value & 1 == 0,
        Expr::And(a, b) => is_false(a) || is_false(b),
        _ => false,
    }
}

/// `None` if it needs more than 64 bits.
fn width(expr: &Expr) -> Option<u8> {
    let width = expr.expr_width().expect("is prepared");
    (width <= 64).then_some(width as u8)
}

/// An operation, its width as in [`calculate`], its operands and the number `c`.
fn operation(expr: &Expr) -> Option<(Op, u8, Vec<&Expr>, u64)> {
    use Expr as E;
    let binary = |op, a, b| Some((op, width(a)?, vec![a, b], 0));
    let flag = |op, a, b, c, bits: u16| {
        width(a)?;
        Some((op, bits as u8, vec![a, b, c], 0))
    };
    match expr {
        E::Add(a, b) => binary(Op::Add, a, b),
        E::Sub(a, b) => binary(Op::Sub, a, b),
        E::Mul(a, b) => binary(Op::Mul, a, b),
        E::UnsignedDivide(a, b) => binary(Op::Divide, a, b),
        E::UnsignedRemainder(a, b) => binary(Op::Remainder, a, b),
        E::And(a, b) => binary(Op::And, a, b),
        E::Or(a, b) => binary(Op::Or, a, b),
        E::Xor(a, b) => binary(Op::Xor, a, b),
        E::ShiftLeft(a, b) => binary(Op::ShiftLeft, a, b),
        E::LogicalShiftRight(a, b) => binary(Op::ShiftRight, a, b),
        E::ArithmeticShiftRight(a, b) => binary(Op::ShiftRightSigned, a, b),
        E::RotateRight(a, b) => binary(Op::Rotate, a, b),
        E::Equal(a, b) => binary(Op::Equal, a, b),
        E::UnsignedLessThan(a, b) => binary(Op::Less, a, b),
        E::SignedLessThan(a, b) => binary(Op::LessSigned, a, b),
        E::Not(a) => Some((Op::Not, width(a)?, vec![a], 0)),
        E::CountOnes(a) => Some((Op::CountOnes, width(a)?, vec![a], 0)),
        E::Extract { value, high, low } => {
            width(value)?;
            Some((Op::Extract, (high - low + 1) as u8, vec![value], u64::from(*low)))
        }
        E::SignExtend { value, .. } => {
            let before = width(value)?;
            Some((Op::SignExtend, width(expr)?, vec![value], before.into()))
        }
        E::AddCarryOut { lhs, rhs, carry_in, width } => flag(Op::AddCarry, lhs, rhs, carry_in, *width),
        E::AddOverflow { lhs, rhs, carry_in, width } => flag(Op::AddOverflow, lhs, rhs, carry_in, *width),
        E::SubCarryOut { lhs, rhs, borrow_in, width } => flag(Op::SubCarry, lhs, rhs, borrow_in, *width),
        E::SubOverflow { lhs, rhs, borrow_in, width } => flag(Op::SubOverflow, lhs, rhs, borrow_in, *width),
        _ => None,
    }
}

/// The parts of an instruction, resolved.
struct Parts {
    undefined: Vec<Expr>,
    /// Without those that never happen.
    effects: Vec<Effect>,
    cycles: Vec<Expr>,
    without_effect: Option<u16>,
}

fn parts(
    machine: &Machine,
    instruction: &DecodedInstruction,
    pc: Option<(u128, BitWord)>,
) -> Parts {
    let resolve = |expr: &Expr| resolve(expr.clone(), instruction, pc);
    let form = &instruction.form;
    let mut definitions = machine.isa.instructions.iter();
    let definition = definitions.find(|i| i.name == instruction.name).unwrap();
    let mut effects = vec![];
    for effect in &definition.effects {
        let (Effect::WriteRegister { guard, .. } | Effect::WriteMemory { guard, .. }) = effect;
        let guard = resolve(guard);
        if is_false(&guard) {
            continue;
        }
        effects.push(match effect {
            Effect::WriteRegister { register, value, .. } => Effect::WriteRegister {
                guard,
                register: resolve(register),
                value: resolve(value),
            },
            Effect::WriteMemory { address, value, width, .. } => Effect::WriteMemory {
                guard,
                address: resolve(address),
                value: resolve(value),
                width: *width,
            },
        });
    }
    let undefined = form.undefined.iter().map(|case| resolve(&case.condition));
    let cost = match machine.costs.first() {
        None => Cost::from(isa_spec::cost::cycles(1)),
        Some(table) => {
            let find = |name: &str| {
                let mut rows = table.rows.iter();
                rows.find(|(names, _)| names.iter().any(|n| n == name))
            };
            let own = find(&format!("{}/{}", instruction.name, form.name));
            own.or_else(|| find(&instruction.name)).unwrap().1.clone()
        }
    };
    let varying = cost.varying.as_ref().map(|varying| resolve(&varying.cycles));
    Parts {
        undefined: undefined.filter(|case| !is_false(case)).collect(),
        effects,
        cycles: [resolve(&cost.cycles)].into_iter().chain(varying).collect(),
        without_effect: cost.without_effect,
    }
}

fn node(expr: &Expr) -> Option<Node> {
    width(expr)?;
    let boxed = |expr| Some(Box::new(node(expr)?));
    if let Some((op, width, operands, c)) = operation(expr) {
        return Some(match operands[..] {
            [a] => Node::Unary(op, width, c as u8, boxed(a)?),
            [a, b] => Node::Binary(op, width, Box::new([node(a)?, node(b)?])),
            [a, b, c] => Node::Flag(op, width, Box::new([node(a)?, node(b)?, node(c)?])),
            _ => unreachable!(),
        });
    }
    Some(match expr {
        Expr::Const { value, width } => Node::Const(BitWord::new(*value, *width).value as u64),
        Expr::ReadRegister { register, .. } => match **register {
            Expr::Const { value, .. } => Node::Register(value as usize),
            _ => return None,
        },
        Expr::ReadMemory { address, width } => Node::Memory(boxed(address)?, (width / 8) as u8),
        Expr::ZeroExtend { value, .. } => node(value)?,
        Expr::Concat(values) => {
            let mut values = values.iter();
            let mut all = node(values.next()?)?;
            for value in values {
                let bits = Node::Const(width(value)?.into());
                all = Node::Flag(Op::Concat, 64, Box::new([all, node(value)?, bits]));
            }
            all
        }
        Expr::Select { condition, when_true, when_false } => {
            Node::Select(Box::new([node(condition)?, node(when_true)?, node(when_false)?]))
        }
        _ => return None,
    })
}

fn narrow(parts: &Parts) -> Option<Narrow> {
    let nodes = |exprs: &[Expr]| exprs.iter().map(node).collect::<Option<Vec<_>>>();
    let effect = |effect: &Effect| {
        Some(match effect {
            Effect::WriteRegister { guard, register, value } => NodeEffect::Register {
                guard: node(guard)?,
                register: match register {
                    Expr::Const { value, .. } => *value as usize,
                    _ => return None,
                },
                value: node(value)?,
            },
            Effect::WriteMemory { guard, address, value, width } => NodeEffect::Memory {
                guard: node(guard)?,
                address: node(address)?,
                value: node(value)?,
                bytes: (width / 8) as u8,
            },
        })
    };
    Some(Narrow {
        undefined: nodes(&parts.undefined)?,
        effects: parts.effects.iter().map(effect).collect::<Option<_>>()?,
        cycles: nodes(&parts.cycles)?,
        without_effect: parts.without_effect,
    })
}

/// Operands are places in [`Fast::values`]: first the registers, then the
/// results of steps, then constants.
#[derive(Clone, Copy, Debug)]
struct Step {
    op: Op,
    width: u8,
    to: u16,
    a: u16,
    b: u16,
    c: u16,
}

struct Steps {
    steps: Box<[Step]>,
    /// The place of the cycles, or their number.
    cycles: Result<u16, u32>,
    /// Whether it changes the stack pointer, or may do so.
    writes_sp: bool,
    /// Whether it may write the PC.
    writes_pc: bool,
    stores: bool,
}

const REGISTERS: u16 = 256;
const RESULTS: u16 = 256;
/// Where a write to the PC goes. `NOWHERE` if there is none.
const TARGET: u16 = REGISTERS + RESULTS - 1;
const NOWHERE: u64 = u64::MAX;

struct Translator<'a> {
    values: &'a mut Vec<u64>,
    constants: &'a mut HashMap<u64, u16>,
    steps: Vec<Step>,
    next: u16,
    /// Expressions that have a value already.
    known: Vec<(Expr, u16)>,
}

impl Translator<'_> {
    fn constant(&mut self, value: u64) -> Option<u16> {
        if let Some(place) = self.constants.get(&value) {
            return Some(*place);
        }
        let place = u16::try_from(self.values.len()).ok()?;
        self.values.push(value);
        self.constants.insert(value, place);
        Some(place)
    }

    fn step(&mut self, op: Op, width: u8, [a, b, c]: [u16; 3]) -> Option<u16> {
        let to = self.next;
        self.next += 1;
        (self.next < TARGET).then_some(())?;
        self.steps.push(Step { op, width, to, a, b, c });
        Some(to)
    }

    fn expr(&mut self, expr: &Expr) -> Option<u16> {
        let bits = width(expr)?;
        match expr {
            Expr::Const { value, width } => {
                return self.constant(BitWord::new(*value, *width).value as u64);
            }
            Expr::ReadRegister { register, .. } => match **register {
                Expr::Const { value, .. } => return Some(value as u16),
                _ => return None,
            },
            Expr::ZeroExtend { value, .. } => return self.expr(value),
            _ => {}
        }
        if let Some((_, place)) = self.known.iter().find(|(known, _)| known == expr) {
            return Some(*place);
        }
        let place = if let Some((op, bits, operands, c)) = operation(expr) {
            let mut places = [0; 3];
            for (place, operand) in places.iter_mut().zip(&operands) {
                *place = self.expr(operand)?;
            }
            if operands.len() == 1 {
                // A small number, not a place.
                places[2] = c as u16;
            }
            self.step(op, bits, places)?
        } else {
            match expr {
                Expr::ReadMemory { address, width } => {
                    let address = self.expr(address)?;
                    self.step(Op::Load, (width / 8) as u8, [address, 0, 0])?
                }
                Expr::Concat(values) => {
                    let mut values = values.iter();
                    let mut all = self.expr(values.next()?)?;
                    for value in values {
                        let by = width(value)?.into();
                        let value = self.expr(value)?;
                        all = self.step(Op::Concat, bits, [all, value, by])?;
                    }
                    all
                }
                Expr::Select { condition, when_true, when_false } => {
                    // Both sides are calculated, so none may fail.
                    if reads_memory(when_true) || reads_memory(when_false) {
                        return None;
                    }
                    let c = self.expr(condition)?;
                    let a = self.expr(when_true)?;
                    let b = self.expr(when_false)?;
                    self.step(Op::Select, bits, [a, b, c])?
                }
                _ => return None,
            }
        };
        self.known.push((expr.clone(), place));
        Some(place)
    }
}

fn reads_memory(expr: &Expr) -> bool {
    let mut reads = matches!(expr, Expr::ReadMemory { .. });
    expr.visit_children(|child| reads |= reads_memory(child));
    reads
}

/// `None` for what only isa-spec can do.
fn translate(
    parts: &Parts,
    pc: u16,
    sp: u16,
    values: &mut Vec<u64>,
    constants: &mut HashMap<u64, u16>,
) -> Option<Steps> {
    let mut t = Translator {
        values,
        constants,
        steps: vec![],
        next: REGISTERS,
        known: vec![],
    };
    for case in &parts.undefined {
        let a = t.expr(case)?;
        t.step(Op::Stop, 1, [a, 0, 0])?;
    }
    let mut written = vec![];
    let mut guards = vec![];
    let mut moves = vec![];
    let mut stores = false;
    let register_effects = parts.effects.iter().filter(|e| !e.is_memory()).count();
    for effect in &parts.effects {
        let (Effect::WriteRegister { guard, .. } | Effect::WriteMemory { guard, .. }) = effect;
        let always = matches!(guard, Expr::Const { .. });
        let guard = t.expr(guard)?;
        if !always {
            guards.push(guard);
        }
        // What a guard protects is only calculated if it holds.
        let known = t.known.len();
        let skip = t.steps.len();
        if !always {
            t.step(Op::Skip, 1, [guard, 0, 0])?;
        }
        match effect {
            Effect::WriteRegister { register, value, .. } => {
                let Expr::Const { value: register, .. } = register else {
                    return None;
                };
                let register = *register as u16;
                if written.contains(&register) {
                    return None;
                }
                written.push(register);
                let to = if register == pc { TARGET } else { register };
                let steps = t.steps.len();
                let a = t.expr(value)?;
                // The last step can write the register itself, if nothing reads it
                // afterwards.
                if register_effects == 1
                    && parts.effects.len() == 1
                    && parts.cycles.len() == 1
                    && t.steps.len() > steps
                {
                    t.steps.last_mut().unwrap().to = to;
                } else {
                    moves.push((always, guard, a, to));
                }
            }
            Effect::WriteMemory { address, value, width, .. } => {
                stores = true;
                let address = t.expr(address)?;
                let value = t.expr(value)?;
                t.step(Op::Store, (width / 8) as u8, [address, value, 0])?;
            }
        }
        if !always {
            t.steps[skip].b = t.steps.len() as u16;
            t.known.truncate(known);
        }
    }
    let mut cycles = match parts.cycles[..] {
        [Expr::Const { value, .. }] => Err(value as u32),
        [ref fixed, ref varying] => {
            let places = [t.expr(fixed)?, t.expr(varying)?, 0];
            Ok(t.step(Op::Add, 64, places)?)
        }
        _ => return None,
    };
    if let Some(without) = parts.without_effect
        && guards.len() == parts.effects.len()
    {
        let mut any = guards[0];
        for guard in &guards[1..] {
            any = t.step(Op::Or, 1, [any, *guard, 0])?;
        }
        let with = match cycles {
            Ok(place) => place,
            Err(number) => t.constant(number.into())?,
        };
        let without = t.constant(without.into())?;
        cycles = Ok(t.step(Op::Select, 64, [with, without, any])?);
    }
    for (always, guard, from, to) in moves {
        t.steps.push(match always {
            true => Step { op: Op::Copy, width: 64, to, a: from, b: 0, c: 0 },
            false => Step { op: Op::Select, width: 64, to, a: from, b: to, c: guard },
        });
    }
    Some(Steps {
        steps: t.steps.into(),
        cycles,
        writes_sp: written.contains(&sp),
        writes_pc: written.contains(&pc),
        stores,
    })
}

/// How many instructions of each kind there were.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub translated: u64,
    /// Instructions that ran with isa-spec, because the translation refused them.
    pub slow: u64,
    /// The length of all lists of steps that ran.
    pub steps: u64,
}

struct Fast<'a> {
    program: &'a Program,
    variant: Variant,
    decoder: InstructionDecoder<'a>,
    by_bytes: HashMap<Vec<u8>, u32>,
    all: Vec<Ready>,
    /// One for each instruction address of the region with the entry point.
    by_address: Vec<u32>,
    code: std::ops::Range<u32>,
    /// Bits to shift an address, for its place in `by_address`.
    shift: u32,
    writes: WriteSet,
    /// Slots that still run, and the target.
    transfer: (u8, Option<u64>),
    /// For the narrow evaluators, all registers. For `Steps`, also the rest.
    values: Vec<u64>,
    constants: HashMap<u64, u16>,
    stores: Vec<(u64, u64, u8)>,
    register_writes: Vec<(usize, u64)>,
    pub counts: Counts,
}

/// The slow version must run this instruction.
struct Leave;

impl<'a> Fast<'a> {
    fn new(program: &'a Program, variant: Variant, state: &State) -> Self {
        let machine = &program.machine;
        let entry = u64::from(program.entry);
        let mut regions = program.regions.iter();
        // Code that can change is not kept.
        let region = regions.find(|r| !r.writable && r.range().contains(&entry));
        let code = region.map_or(0..0, |r| r.start as u32..r.range().end as u32);
        let shift = machine.instruction_alignment.trailing_zeros();
        let mut values = vec![0; usize::from(REGISTERS + RESULTS)];
        for register in machine.isa.registers.iter().chain([&machine.isa.pc]) {
            values[usize::from(register.identifier)] = state.get(*register).into();
        }
        let places = if variant.by_address { code.len() >> shift } else { 0 };
        Self {
            program,
            variant,
            decoder: machine.decoder().unwrap(),
            by_bytes: HashMap::new(),
            all: vec![],
            by_address: vec![u32::MAX; places],
            code,
            shift,
            writes: WriteSet::default(),
            transfer: (0, None),
            values,
            constants: HashMap::new(),
            stores: vec![],
            register_writes: vec![],
            counts: Counts::default(),
        }
    }

    fn ready(&mut self, all: &mut Vec<Ready>, state: &State, address: u32) -> Option<usize> {
        let machine = &self.program.machine;
        if address & ((1 << self.shift) - 1) != 0 {
            return None;
        }
        let place = (address.wrapping_sub(self.code.start) >> self.shift) as usize;
        if let Some(ready) = self.by_address.get(place)
            && *ready != u32::MAX
        {
            return Some(*ready as usize);
        }
        // As the runner does it, byte by byte into a new buffer.
        let mut bytes = Vec::with_capacity(self.decoder.max_bytes());
        for offset in 0..self.decoder.max_bytes() {
            match state.read_byte(u128::from(address) + offset as u128) {
                Ok(byte) => bytes.push(byte),
                Err(_) => break,
            }
        }
        let is_kept = place < self.by_address.len();
        if !is_kept && let Some(ready) = self.by_bytes.get(&bytes) {
            return Some(*ready as usize);
        }
        let decoded = self.decoder.decode(&bytes).ok()?;
        let prepared = PreparedInstruction::for_machine(&decoded, machine).ok()?;
        self.counts.translated += 1;
        let pc = machine.isa.pc;
        let known_pc = is_kept.then(|| {
            let value = address.wrapping_add(machine.pc_read_offset);
            (pc.identifier.into(), BitWord::new(value.into(), pc.width.into()))
        });
        let code = match self.variant.evaluator {
            Evaluator::Isa => None,
            Evaluator::Narrow => narrow(&parts(machine, &decoded, known_pc)).map(Code::Narrow),
            Evaluator::Steps => translate(
                &parts(machine, &decoded, known_pc),
                pc.identifier.into(),
                self.program.abi.registers.stack_pointer.identifier.into(),
                &mut self.values,
                &mut self.constants,
            )
            .map(Code::Steps),
        };
        if code.is_none() && std::env::var_os("VB_TRIAL_REFUSED").is_some() {
            println!("no translation: {} {}", decoded.name, decoded.form.name);
        }
        let mut exceptions = machine.delay_slot_exceptions.iter();
        let slots = exceptions.find(|(name, _)| *name == decoded.name);
        let ready = all.len() as u32;
        all.push(Ready {
            bytes: (decoded.bits.len() / 8) as u32,
            names_pc: prepared.is_control_transfer(),
            transfer_slots: slots.map_or(machine.delay_slots, |(_, slots)| *slots),
            prepared,
            code: code.unwrap_or(Code::Isa),
        });
        match is_kept {
            true => self.by_address[place] = ready,
            false => {
                self.by_bytes.insert(bytes, ready);
            }
        }
        Some(ready as usize)
    }

    /// The registers of `state` are only right for `Evaluator::Isa`, and otherwise
    /// only before and after this function.
    fn isa(&mut self, ready: &Ready, state: &mut State, pc: u32) -> Result<(Option<u64>, u32), Leave> {
        let machine = &self.program.machine;
        let id = machine.isa.pc;
        let view = WithPc {
            state,
            pc: BitWord::new(id.identifier.into(), id.identifier_width.into()),
            value: BitWord::new(pc.wrapping_add(machine.pc_read_offset).into(), id.width.into()),
        };
        if !self.variant.reuse {
            self.writes = WriteSet::default();
        }
        let done = ready.prepared.writes_into(&view, &mut self.writes);
        if done.is_err() || self.writes.undefined().is_some() {
            return Err(Leave);
        }
        self.writes.commit(state);
        Ok((self.writes.pc().map(|pc| pc as u64), self.writes.cycles()))
    }

    fn load(&self, state: &State, address: u64, bytes: u8) -> Result<u64, Leave> {
        let machine = &self.program.machine;
        if machine.strict_alignment && address & (u64::from(bytes) - 1) != 0 {
            return Err(Leave);
        }
        let bytes = usize::from(bytes);
        let found = state.load(address as u32, bytes).ok_or(Leave)?;
        let mut all = [0; 8];
        Ok(match machine.data_endianness {
            isa_spec::machine::Endianness::Little => {
                all[..bytes].copy_from_slice(found);
                u64::from_le_bytes(all)
            }
            isa_spec::machine::Endianness::Big => {
                all[8 - bytes..].copy_from_slice(found);
                u64::from_be_bytes(all)
            }
        })
    }

    /// Whether a store works. Those to devices are left to isa-spec.
    fn check_store(&self, state: &State, address: u64, bytes: u8) -> Result<(), Leave> {
        let strict = self.program.machine.strict_alignment;
        if strict && address & (u64::from(bytes) - 1) != 0 {
            return Err(Leave);
        }
        let end = |(a, _, bytes): &(u64, u64, u8)| a + u64::from(*bytes);
        let mut others = self.stores.iter();
        if others.any(|other| address < end(other) && other.0 < address + u64::from(bytes)) {
            return Err(Leave);
        }
        match state.is_writable(address as u32, bytes.into()) {
            true => Ok(()),
            false => Err(Leave),
        }
    }

    fn commit_stores(&mut self, state: &mut State) {
        for (address, value, bytes) in self.stores.drain(..) {
            let bytes = usize::from(bytes);
            let to = state.bytes_at_mut(address as u32, bytes);
            match self.program.machine.data_endianness {
                isa_spec::machine::Endianness::Little => {
                    to.copy_from_slice(&value.to_le_bytes()[..bytes]);
                }
                isa_spec::machine::Endianness::Big => {
                    to.copy_from_slice(&value.to_be_bytes()[8 - bytes..]);
                }
            }
        }
    }

    fn node(&self, state: &State, node: &Node) -> Result<u64, Leave> {
        let get = |n: &Node| self.node(state, n);
        Ok(match node {
            Node::Const(value) => *value,
            Node::Register(register) => self.values[*register],
            Node::Memory(address, bytes) => self.load(state, get(address)?, *bytes)?,
            Node::Unary(op, width, c, a) => calculate(*op, *width, get(a)?, 0, (*c).into()),
            Node::Binary(op, width, both) => {
                calculate(*op, *width, get(&both[0])?, get(&both[1])?, 0)
            }
            Node::Flag(op, width, all) => {
                calculate(*op, *width, get(&all[0])?, get(&all[1])?, get(&all[2])?)
            }
            Node::Select(all) => get(&all[if get(&all[0])? == 1 { 1 } else { 2 }])?,
        })
    }

    fn narrow(&mut self, code: &Narrow, state: &mut State, pc: u32) -> Result<(Option<u64>, u32), Leave> {
        self.stores.clear();
        self.register_writes.clear();
        let machine = &self.program.machine;
        let own = usize::from(machine.isa.pc.identifier);
        self.values[own] = pc.wrapping_add(machine.pc_read_offset).into();
        for case in &code.undefined {
            if self.node(state, case)? == 1 {
                return Err(Leave);
            }
        }
        for effect in &code.effects {
            match effect {
                NodeEffect::Register { guard, register, value } => {
                    if self.node(state, guard)? == 1 {
                        let value = self.node(state, value)?;
                        if self.register_writes.iter().any(|(r, _)| r == register) {
                            return Err(Leave);
                        }
                        self.register_writes.push((*register, value));
                    }
                }
                NodeEffect::Memory { guard, address, value, bytes } => {
                    if self.node(state, guard)? == 1 {
                        let address = self.node(state, address)?;
                        let value = self.node(state, value)?;
                        self.check_store(state, address, *bytes)?;
                        self.stores.push((address, value, *bytes));
                    }
                }
            }
        }
        let cycles = match code.without_effect {
            Some(count) if self.stores.is_empty() && self.register_writes.is_empty() => {
                count.into()
            }
            _ => {
                let mut sum = 0;
                for part in &code.cycles {
                    sum += self.node(state, part)?;
                }
                sum as u32
            }
        };
        let mut target = None;
        for &(register, value) in &self.register_writes {
            match register == own {
                true => target = Some(value),
                false => self.values[register] = value,
            }
        }
        self.commit_stores(state);
        Ok((target, cycles))
    }

    fn steps(&mut self, code: &Steps, state: &mut State, pc: u32) -> Result<(Option<u64>, u32), Leave> {
        if !self.variant.by_address {
            let machine = &self.program.machine;
            let own = usize::from(machine.isa.pc.identifier);
            self.values[own] = pc.wrapping_add(machine.pc_read_offset).into();
        }
        if code.stores {
            self.stores.clear();
        }
        if code.writes_pc {
            self.values[usize::from(TARGET)] = NOWHERE;
        }
        if cfg!(feature = "count") {
            self.counts.steps += code.steps.len() as u64;
        }
        let mut index = 0;
        while let Some(step) = code.steps.get(index) {
            index += 1;
            let a = self.values[usize::from(step.a)];
            let value = match step.op {
                Op::Not | Op::CountOnes | Op::Extract | Op::SignExtend => {
                    calculate(step.op, step.width, a, 0, step.c.into())
                }
                Op::Concat => {
                    let b = self.values[usize::from(step.b)];
                    calculate(step.op, step.width, a, b, step.c.into())
                }
                Op::Load => self.load(state, a, step.width)?,
                Op::Store => {
                    let b = self.values[usize::from(step.b)];
                    self.check_store(state, a, step.width)?;
                    self.stores.push((a, b, step.width));
                    continue;
                }
                Op::Skip => {
                    if a == 0 {
                        index = step.b.into();
                    }
                    continue;
                }
                Op::Stop => {
                    if a != 0 {
                        return Err(Leave);
                    }
                    continue;
                }
                op => {
                    let b = self.values[usize::from(step.b)];
                    let c = self.values[usize::from(step.c)];
                    calculate(op, step.width, a, b, c)
                }
            };
            self.values[usize::from(step.to)] = value;
        }
        if code.stores {
            self.commit_stores(state);
        }
        let target = code.writes_pc.then(|| self.values[usize::from(TARGET)]);
        let cycles = match code.cycles {
            Ok(place) => self.values[usize::from(place)] as u32,
            Err(number) => number,
        };
        Ok((target.filter(|target| *target != NOWHERE), cycles))
    }

    fn copy_registers_to(&self, state: &mut State) {
        let isa = &self.program.machine.isa;
        for register in isa.registers.iter().chain([&isa.pc]) {
            state.set(*register, self.values[usize::from(register.identifier)] as u32);
        }
    }

    fn copy_registers_from(&mut self, state: &State) {
        let isa = &self.program.machine.isa;
        for register in isa.registers.iter().chain([&isa.pc]) {
            self.values[usize::from(register.identifier)] = state.get(*register).into();
        }
    }

    /// Runs the instruction at `pc`. Returns the next address, the cycles and
    /// whether the stack pointer or a device may have changed.
    fn step(&mut self, state: &mut State, pc: u32) -> Result<(u32, u32, bool), Leave> {
        // Taken out for a moment, so that the rest can change.
        let mut all = std::mem::take(&mut self.all);
        let index = self.ready(&mut all, state, pc);
        let done = index.ok_or(Leave).and_then(|index| self.step_ready(&all[index], state, pc));
        self.all = all;
        done
    }

    #[inline(always)]
    fn step_ready(&mut self, ready: &Ready, state: &mut State, pc: u32) -> Result<(u32, u32, bool), Leave> {
        let mut look = true;
        let (target, cycles) = match &ready.code {
            Code::Isa => {
                self.counts.slow += 1;
                let has_own = self.variant.evaluator != Evaluator::Isa;
                if has_own {
                    self.copy_registers_to(state);
                }
                let done = self.isa(ready, state, pc)?;
                if has_own {
                    self.copy_registers_from(state);
                }
                done
            }
            Code::Narrow(code) => match self.narrow(code, state, pc) {
                Err(Leave) => self.leave(ready, state, pc)?,
                done => done?,
            },
            Code::Steps(code) => match self.steps(code, state, pc) {
                Err(Leave) => self.leave(ready, state, pc)?,
                done => {
                    look = code.writes_sp;
                    done?
                }
            },
        };
        // As in isa-spec's runner. Errors are left to it.
        let after = pc.wrapping_add(ready.bytes);
        if self.transfer.0 == 0 && ready.transfer_slots == 0 {
            return Ok((target.map_or(after, |target| target as u32), cycles, look));
        }
        let (slots, target) = if self.transfer.0 > 0 {
            if ready.names_pc || target.is_some() {
                return Err(Leave);
            }
            (self.transfer.0 - 1, self.transfer.1)
        } else {
            if !ready.names_pc && target.is_some() {
                return Err(Leave);
            }
            (if ready.names_pc { ready.transfer_slots } else { 0 }, target)
        };
        self.transfer = (slots, target);
        let next = target.filter(|_| slots == 0);
        Ok((next.map_or(after, |target| target as u32), cycles, look))
    }

    /// An instruction that the fast version did not finish, such as a store to a
    /// device. It has not changed anything.
    fn leave(&mut self, ready: &Ready, state: &mut State, pc: u32) -> Result<(Option<u64>, u32), Leave> {
        self.counts.slow += 1;
        self.copy_registers_to(state);
        let done = self.isa(ready, state, pc)?;
        self.copy_registers_from(state);
        Ok(done)
    }
}

impl Program {
    fn start<'a>(&'a self) -> State<'a> {
        let mut state = State::new(self);
        state.set(self.machine.isa.pc, self.entry);
        let registers = &self.abi.registers;
        let sp = self.stack_top - registers.return_address.pushed_bytes();
        state.set(registers.stack_pointer, sp);
        self.set_constants(&mut state);
        state
    }

    /// Like [`Program::run_with`]. An error of the program gives only `None`.
    pub fn run_trial(&self, options: Options, variant: Variant) -> Option<(Exit, Counts)> {
        let mut state = self.start();
        let mut interrupts = options.interrupts.then(|| Interrupts::new(self, &state));
        let mut fast = Fast::new(self, variant, &state);
        let is_isa = variant.evaluator == Evaluator::Isa;
        let sp = self.abi.registers.stack_pointer;
        let sp_place = usize::from(sp.identifier);
        let mut last_sp = state.get(sp);
        let mut pc = self.entry;
        for steps in 0..options.max_steps {
            let (next, cycles, look) = fast.step(&mut state, pc).ok()?;
            pc = next;
            state.cycles += u64::from(cycles);
            if look {
                let now = if is_isa { state.get(sp) } else { fast.values[sp_place] as u32 };
                std::hint::black_box(self.unaligned_stack(last_sp, now));
                last_sp = now;
                if let Some(status) = state.exit_status() {
                    let counts = fast.counts;
                    return Some((
                        Exit {
                            status,
                            output: state.output,
                            steps: steps + 1,
                            cycles: state.cycles,
                            executed: None,
                        },
                        counts,
                    ));
                }
            }
            if let Some(interrupts) = &mut interrupts
                && (look || !interrupts.is_quiet())
            {
                if !is_isa {
                    state.set(sp, last_sp);
                }
                interrupts.step(self, &mut state).ok()?;
            }
        }
        None
    }

    /// Runs both versions, and compares all registers, memory and cycles after every
    /// instruction. Returns how many ran.
    pub fn compare(&self, max_steps: u64, variant: Variant) -> Result<(u64, Counts), Failure> {
        let mut states = [self.start(), self.start()];
        let mut fast = Fast::new(self, variant, &states[1]);
        let mut runner = self.runner();
        let isa = &self.machine.isa;
        let mut pc = self.entry;
        for steps in 0..max_steps {
            let [slow_state, fast_state] = &mut states;
            if slow_state.exit_status().is_some() {
                assert_eq!(slow_state.exit_status(), fast_state.exit_status());
                assert_eq!(slow_state.output, fast_state.output);
                assert!(slow_state.same_memory(fast_state));
                return Ok((steps, fast.counts));
            }
            let at = pc;
            let step = runner.step(slow_state);
            let step = step.map_err(|error| self.failure(self.reason(error), &self.start(), steps));
            let step = step.map(|step| (step.cycles, step.undefined));
            let done = fast.step(fast_state, pc);
            if let Ok((_, Some(case))) = &step {
                assert!(done.is_err());
                return Err(self.failure(Reason::Undefined(case.clone()), slow_state, steps));
            }
            let (cycles, _) = step?;
            let Ok((next, fast_cycles, _)) = done else {
                panic!("only the slow version ran {at:#x}");
            };
            pc = next;
            assert_eq!(cycles, fast_cycles, "cycles at {at:#x}");
            assert_eq!(slow_state.get(isa.pc), pc, "pc after {at:#x}");
            for register in isa.registers.iter().filter(|r| **r != isa.pc) {
                let fast = match variant.evaluator {
                    Evaluator::Isa => fast_state.get(*register),
                    _ => fast.values[usize::from(register.identifier)] as u32,
                };
                assert_eq!(slow_state.get(*register), fast, "{register:?} after {at:#x}");
            }
            // All of the memory takes long, so only what was stored last.
            if steps.is_multiple_of(100_000) {
                assert!(slow_state.same_memory(fast_state), "memory after {at:#x}");
            }
        }
        Ok((max_steps, fast.counts))
    }
}

/// Runs `count` random instructions of each form with special and random values, and
/// compares both versions. Returns how many worked, and how many both refused.
pub fn compare_instructions(
    machine: &Machine,
    abi: &isa_abi::Abi,
    count: usize,
    variant: Variant,
) -> (u64, u64) {
    use isa_spec::bit::Bit;
    use rand::{prelude::*, rngs::StdRng};
    const CODE: u32 = 0x10000;
    const DATA: u32 = 0x40000;
    let mut rng = StdRng::seed_from_u64(2);
    let decoder = machine.decoder().unwrap();
    let mut code = vec![];
    let mut addresses = vec![];
    for form in machine.isa.instructions.iter().flat_map(|i| &i.forms) {
        let mut found = 0;
        for _ in 0..100 * count {
            let mut bits: Vec<Bit> = vec![];
            for bit in form.fields.iter().flat_map(|field| &field.pattern.bits) {
                bits.push(match (bit.is_concrete(), rng.random()) {
                    (true, _) => *bit,
                    (false, true) => Bit::High,
                    (false, false) => Bit::Low,
                });
            }
            let bytes = machine.instruction_endianness.bytes_from_bits(&bits).unwrap();
            if found < count && decoder.decode(&bytes).is_ok_and(|d| d.form.name == form.name) {
                found += 1;
                addresses.push(CODE + code.len() as u32);
                code.extend(bytes);
            }
        }
        if found == 0 {
            println!("no instruction for {}", form.name);
        }
    }
    let region = |start, writable, data| crate::load::Region { start, writable, data };
    let program = Program {
        machine: machine.clone(),
        abi: abi.clone(),
        entry: CODE,
        regions: vec![region(CODE.into(), false, code), region(DATA.into(), true, vec![0; 256])],
        symbols: HashMap::new(),
        places: vec![],
        devices: vec![],
        stack_top: DATA + 256,
        first: Default::default(),
    };
    let fresh = program.runner();
    let mut runner = fresh.clone();
    let mut states = [State::new(&program), State::new(&program)];
    let mut fast = Fast::new(&program, variant, &states[1]);
    let [slow_state, fast_state] = &mut states;
    let (mut worked, mut refused) = (0, 0);
    for round in 0..8 {
        for &address in &addresses {
            for register in &machine.isa.registers {
                let special = [0, 1, 2, 31, 32, 33, 0x7fff_ffff, 0x8000_0000, u32::MAX];
                let value = match rng.random_range(0..4) {
                    0 => rng.random(),
                    1 => *special.choose(&mut rng).unwrap(),
                    _ if round % 2 == 0 => DATA + 4 * rng.random_range(0..64),
                    _ => DATA + rng.random_range(0..256),
                };
                for state in [&mut *slow_state, &mut *fast_state] {
                    state.set(*register, value);
                }
            }
            let pc = machine.isa.pc;
            slow_state.set(pc, address);
            fast_state.set(pc, address);
            fast.copy_registers_from(fast_state);
            let step = runner.step(slow_state).map(|step| (step.cycles, step.undefined));
            let done = fast.step(fast_state, address);
            let name = || {
                let bytes = slow_state.bytes_at(address);
                decoder.decode(&bytes[..bytes.len().min(decoder.max_bytes())]).unwrap().name
            };
            match (step, done) {
                (Ok((cycles, None)), Ok((next, fast_cycles, _))) => {
                    assert_eq!(cycles, fast_cycles, "cycles of {}", name());
                    assert_eq!(slow_state.get(pc), next, "next after {}", name());
                    for register in machine.isa.registers.iter().filter(|r| **r != pc) {
                        let found = fast.values[usize::from(register.identifier)] as u32;
                        assert_eq!(slow_state.get(*register), found, "{register:?} of {}", name());
                    }
                    assert!(slow_state.same_memory(fast_state), "memory of {}", name());
                    worked += 1;
                }
                (Ok((_, Some(_))) | Err(_), Err(Leave)) => {
                    refused += 1;
                    // The runner commits also if the case is not defined.
                    fast_state.copy_memory_from(slow_state);
                }
                (step, done) => {
                    panic!("{}: {step:?}, but the fast one works: {}", name(), done.is_ok())
                }
            }
            if runner.in_delay_slot() {
                runner = fresh.clone();
            }
            fast.transfer = (0, None);
        }
    }
    (worked, refused)
}

/// Compares [`calculate`] with isa-spec for all operands of up to 4 bits, and for
/// special ones of 32 and 64 bits. Returns how many cases there were.
pub fn compare_operations() -> u64 {
    use isa_spec::instruction_semantics as s;
    type Build = fn(Expr, Expr, Expr, u16) -> Expr;
    let operations: [(&str, Build); 22] = [
        ("add", |a, b, _, _| s::add(a, b)),
        ("sub", |a, b, _, _| s::sub(a, b)),
        ("mul", |a, b, _, _| s::mul(a, b)),
        ("divide", |a, b, _, _| s::unsigned_divide(a, b)),
        ("remainder", |a, b, _, _| s::unsigned_remainder(a, b)),
        ("and", |a, b, _, _| s::and_expr(a, b)),
        ("or", |a, b, _, _| s::or_expr(a, b)),
        ("xor", |a, b, _, _| s::xor_expr(a, b)),
        ("left", |a, b, _, _| s::shift_left(a, b)),
        ("right", |a, b, _, _| s::logical_shift_right(a, b)),
        ("signed right", |a, b, _, _| s::arithmetic_shift_right(a, b)),
        ("rotate", |a, b, _, _| s::rotate_right(a, b)),
        ("equal", |a, b, _, _| s::equal(a, b)),
        ("less", |a, b, _, _| s::unsigned_less_than(a, b)),
        ("signed less", |a, b, _, _| s::signed_less_than(a, b)),
        ("not", |a, _, _, _| s::not_expr(a)),
        ("ones", |a, _, _, _| s::count_ones(a)),
        ("sign extend", |a, _, _, w| s::sign_extend(a, (2 * w).min(64))),
        ("add carry", s::add_carry_out),
        ("add overflow", s::add_overflow),
        ("sub carry", s::sub_carry_out),
        ("sub overflow", s::sub_overflow),
    ];
    let mut cases = 0;
    for bits in [1, 2, 3, 4, 32, 64] {
        let top = 1u128 << (bits - 1);
        let all = (top << 1) - 1;
        let values: Vec<_> = match bits {
            32 | 64 => [0, 1, 2, 31, 32, 33, 63, 64, top - 1, top, top + 1, all - 1, all].into(),
            _ => (0..=all).collect(),
        };
        for (name, build) in operations {
            for (&a, &b) in values.iter().flat_map(|a| values.iter().map(move |b| (a, b))) {
                for c in 0..2 {
                    let expr = build(constant(a, bits), constant(b, bits), constant(c, 1), bits);
                    let expected = evaluate(&expr, &MachineState::default()).unwrap().value;
                    let (op, width, operands, number) = operation(&expr).unwrap();
                    let c = if operands.len() == 1 { number } else { c as u64 };
                    let found = calculate(op, width, a as u64, b as u64, c);
                    assert_eq!(found, expected as u64, "{name} of {a:#x} {b:#x} {c}, {bits} bits");
                    cases += 1;
                }
            }
        }
    }
    cases
}
