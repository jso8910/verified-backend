//! Translates an instruction at one address into a flat list of steps with 64-bit
//! numbers, for [`Fast`](crate::fast::Fast).
//!
//! A list first calculates everything and only then writes, so that it can stop at any
//! unusual case with nothing changed. What it does not cover gives `None`, and isa-spec
//! runs the instruction.
use std::collections::HashMap;

use isa_spec::{
    evaluator::PreparedInstruction,
    instruction_semantics::{Effect, Expr, RegisterValue},
    semantic_matching::BitWord,
};

/// Where a number is: first the registers by identifier, then [`RESULTS`] places for
/// what the steps calculate, then the constants of all translated instructions.
/// No number has more bits than its expression.
pub type Place = u32;

const RESULTS: Place = 256;

/// Instead of an address, if an instruction does not jump. The PC has only 32 bits.
pub const NOWHERE: u64 = u64::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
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
    /// `c` is the width of `b`.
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
    /// `a` if `c` is 1, otherwise `b`.
    Select,
    Copy,
    /// From the address `a`. The width counts bytes.
    Load,
    /// Of `b` to the address `a`, after all steps. The width counts bytes.
    Store,
    /// Leaves out the next `b` steps if `a` is 0.
    Skip,
    /// Leaves the instruction to isa-spec if `a` is 1: the manual does not define it, or
    /// not what a register gets.
    Leave,
}

impl Op {
    fn is_calculation(self) -> bool {
        !matches!(self, Self::Load | Self::Store | Self::Skip | Self::Leave)
    }
}

/// Writes the result for `a`, `b` and `c` to `to`. An operation that does not need all
/// of them ignores the others.
#[derive(Clone, Copy, Debug)]
pub struct Step {
    pub op: Op,
    /// Of the result, or for comparisons and flags, of `a` and `b`.
    pub width: u8,
    pub to: Place,
    pub a: Place,
    pub b: Place,
    pub c: Place,
}

#[derive(Debug)]
pub struct Translation {
    pub steps: Box<[Step]>,
    /// Has the address that it jumps to, or [`NOWHERE`]. `None` if it never jumps.
    pub target: Option<Place>,
    pub cycles: Place,
}

/// The constants of all translated instructions, behind the registers and results.
pub struct Constants {
    first: Place,
    values: Vec<u64>,
    places: HashMap<u64, Place>,
}

impl Constants {
    pub fn new(registers: usize) -> Self {
        Self {
            first: registers as Place + RESULTS,
            values: vec![],
            places: HashMap::new(),
        }
    }

    /// Makes room for the results, and adds the constants that are not there yet.
    pub fn add_to(&self, values: &mut Vec<u64>) {
        let first = self.first as usize;
        values.resize(values.len().max(first), 0);
        values.extend_from_slice(&self.values[values.len() - first..]);
    }

    fn place(&mut self, value: u64) -> Place {
        *self.places.entry(value).or_insert_with(|| {
            self.values.push(value);
            self.first + self.values.len() as Place - 1
        })
    }

    fn value(&self, place: Place) -> Option<u64> {
        let index = place.checked_sub(self.first)?;
        Some(self.values[index as usize])
    }
}

fn mask(width: u8) -> u64 {
    u64::MAX >> (64 - width)
}

fn signed(value: u64, width: u8) -> i64 {
    let unused = 64 - width;
    (value << unused) as i64 >> unused
}

/// The result of an operation without memory, as isa-spec defines it.
#[inline(always)]
pub fn calculate(op: Op, width: u8, a: u64, b: u64, c: u64) -> u64 {
    let mask = mask(width);
    let sign = |value: u64| value >> (width - 1) & 1;
    let bits = u64::from(width);
    match op {
        Op::Add => a.wrapping_add(b) & mask,
        Op::Sub => a.wrapping_sub(b) & mask,
        Op::Mul => a.wrapping_mul(b) & mask,
        Op::Divide => a.checked_div(b).unwrap_or(mask),
        Op::Remainder => a.checked_rem(b).unwrap_or(a),
        Op::And => a & b,
        Op::Or => a | b,
        Op::Xor => a ^ b,
        Op::ShiftLeft | Op::ShiftRight if b >= bits => 0,
        Op::ShiftLeft => a << b & mask,
        Op::ShiftRight => a >> b,
        Op::ShiftRightSigned => (signed(a, width) >> b.min(63)) as u64 & mask,
        Op::Rotate => match b % bits {
            0 => a,
            by => (a >> by | a << (bits - by)) & mask,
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
        Op::Select if c == 1 => a,
        Op::Select => b,
        Op::Copy => a,
        Op::Load | Op::Store | Op::Skip | Op::Leave => unreachable!("not a calculation"),
    }
}

/// `None` if it needs more than 64 bits.
fn width(expr: &Expr) -> Option<u8> {
    let width = expr.expr_width().expect("the instruction is prepared");
    (width <= 64).then_some(width as u8)
}

/// The number of a register that depends on nothing.
fn register_number(expr: &Expr) -> Option<u128> {
    match *expr {
        Expr::Const { value, width } => Some(BitWord::new(value, width).value),
        _ => None,
    }
}

/// The operation, the width for [`calculate`], the operands, and `c` if it is a number
/// that belongs to the operation.
type Operation<'e> = (Op, u8, Vec<&'e Expr>, Option<u64>);

/// `None` for expressions that are not one operation, or need more than 64 bits.
fn operation(expr: &Expr) -> Option<Operation<'_>> {
    use Expr as E;
    let (op, operands, number) = match expr {
        E::Add(a, b) => (Op::Add, vec![a, b], None),
        E::Sub(a, b) => (Op::Sub, vec![a, b], None),
        E::Mul(a, b) => (Op::Mul, vec![a, b], None),
        E::UnsignedDivide(a, b) => (Op::Divide, vec![a, b], None),
        E::UnsignedRemainder(a, b) => (Op::Remainder, vec![a, b], None),
        E::And(a, b) => (Op::And, vec![a, b], None),
        E::Or(a, b) => (Op::Or, vec![a, b], None),
        E::Xor(a, b) => (Op::Xor, vec![a, b], None),
        E::ShiftLeft(a, b) => (Op::ShiftLeft, vec![a, b], None),
        E::LogicalShiftRight(a, b) => (Op::ShiftRight, vec![a, b], None),
        E::ArithmeticShiftRight(a, b) => (Op::ShiftRightSigned, vec![a, b], None),
        E::RotateRight(a, b) => (Op::Rotate, vec![a, b], None),
        E::Equal(a, b) => (Op::Equal, vec![a, b], None),
        E::UnsignedLessThan(a, b) => (Op::Less, vec![a, b], None),
        E::SignedLessThan(a, b) => (Op::LessSigned, vec![a, b], None),
        E::Not(a) => (Op::Not, vec![a], None),
        E::CountOnes(a) => (Op::CountOnes, vec![a], None),
        E::Extract { value, low, .. } => (Op::Extract, vec![value], Some((*low).into())),
        E::SignExtend { value, .. } => (Op::SignExtend, vec![value], Some(width(value)?.into())),
        E::AddCarryOut {
            lhs, rhs, carry_in, ..
        } => (Op::AddCarry, vec![lhs, rhs, carry_in], None),
        E::AddOverflow {
            lhs, rhs, carry_in, ..
        } => (Op::AddOverflow, vec![lhs, rhs, carry_in], None),
        E::SubCarryOut {
            lhs,
            rhs,
            borrow_in,
            ..
        } => (Op::SubCarry, vec![lhs, rhs, borrow_in], None),
        E::SubOverflow {
            lhs,
            rhs,
            borrow_in,
            ..
        } => (Op::SubOverflow, vec![lhs, rhs, borrow_in], None),
        _ => return None,
    };
    let operands: Vec<&Expr> = operands.into_iter().map(|operand| &**operand).collect();
    // For all others, this is also the width of the result.
    let measured = match op {
        Op::Extract | Op::SignExtend => expr,
        _ => operands[0],
    };
    Some((op, width(measured)?, operands, number))
}

fn reads_memory(expr: &Expr) -> bool {
    let mut reads = matches!(expr, Expr::ReadMemory { .. });
    expr.visit_children(|child| reads |= reads_memory(child));
    reads
}

struct Translator<'a> {
    pc: (u128, u64),
    /// By identifier.
    registers: &'a [Option<BitWord>],
    constants: &'a mut Constants,
    steps: Vec<Step>,
    results: Place,
    /// Expressions that are calculated already.
    known: Vec<(Expr, Place)>,
}

/// A register that gets the number at `from`, if the one at `guard` is not 0.
struct Move {
    to: Place,
    from: Place,
    guard: Option<Place>,
}

impl Translator<'_> {
    fn step(&mut self, op: Op, width: u8, [a, b, c]: [Place; 3]) -> Option<Place> {
        let values = [a, b, c].map(|place| self.constants.value(place));
        if let [Some(a), Some(b), Some(c)] = values
            && op.is_calculation()
        {
            return Some(self.constants.place(calculate(op, width, a, b, c)));
        }
        let to = self.registers.len() as Place + self.results;
        self.results += 1;
        (self.results <= RESULTS).then_some(())?;
        self.steps.push(Step {
            op,
            width,
            to,
            a,
            b,
            c,
        });
        Some(to)
    }

    /// A narrower address would wrap around differently.
    fn address(&mut self, expr: &Expr) -> Option<Place> {
        (width(expr)? == 32).then(|| self.expr(expr))?
    }

    fn expr(&mut self, expr: &Expr) -> Option<Place> {
        let bits = width(expr)?;
        match expr {
            Expr::Const { value, width } => {
                let value = BitWord::new(*value, *width).value;
                return Some(self.constants.place(value as u64));
            }
            // A register whose number depends on others is left to isa-spec.
            Expr::ReadRegister { register, .. } => {
                let value = register_number(register)?;
                if value == self.pc.0 {
                    return Some(self.constants.place(self.pc.1));
                }
                let first = self.registers.get(value as usize)?;
                return first.is_some().then_some(value as Place);
            }
            Expr::ZeroExtend { value, .. } => return self.expr(value),
            _ => {}
        }
        if let Some((_, place)) = self.known.iter().find(|(known, _)| known == expr) {
            return Some(*place);
        }
        let place = match expr {
            Expr::ReadMemory { address, width } => {
                let address = self.address(address)?;
                self.step(Op::Load, (width / 8) as u8, [address; 3])?
            }
            Expr::Concat(values) => {
                let mut values = values.iter();
                let mut all = self.expr(values.next()?)?;
                for value in values {
                    let by = self.constants.place(width(value)?.into());
                    let value = self.expr(value)?;
                    all = self.step(Op::Concat, bits, [all, value, by])?;
                }
                all
            }
            Expr::Select {
                condition,
                when_true,
                when_false,
            } => {
                // Both sides are calculated, but only one may be loaded.
                if reads_memory(when_true) || reads_memory(when_false) {
                    return None;
                }
                let c = self.expr(condition)?;
                let a = self.expr(when_true)?;
                let b = self.expr(when_false)?;
                self.step(Op::Select, bits, [a, b, c])?
            }
            _ => {
                let (op, width, operands, number) = operation(expr)?;
                // The constant 0 for unused operands.
                let mut places = [self.constants.place(number.unwrap_or(0)); 3];
                for (place, operand) in places.iter_mut().zip(operands) {
                    *place = self.expr(operand)?;
                }
                self.step(op, width, places)?
            }
        };
        self.known.push((expr.clone(), place));
        Some(place)
    }

    /// Adds a step that is a [`Op::Skip`] or a similar one without a result. No result
    /// has the place 0, so [`Self::write_registers`] never takes it for one.
    fn act(&mut self, op: Op, width: u8, a: Place, b: Place) {
        let (to, c) = (0, a);
        self.steps.push(Step {
            op,
            width,
            to,
            a,
            b,
            c,
        });
    }

    fn copy(&mut self, place: Place) -> Option<Place> {
        self.step(Op::Copy, 64, [place; 3])
    }

    /// Registers get their values together, as if all were read before.
    fn write_registers(
        &mut self,
        mut moves: Vec<Move>,
        read_later: [Option<Place>; 2],
    ) -> Option<()> {
        // The last step can write to the register itself.
        if let [
            Move {
                to,
                from,
                guard: None,
            },
        ] = moves[..]
            && let Some(last) = self.steps.last_mut()
            && last.to == from
            && from >= self.registers.len() as Place
            && !read_later.contains(&Some(from))
        {
            last.to = to;
            return Some(());
        }
        for index in 0..moves.len() {
            let (earlier, later) = moves.split_at_mut(index);
            let is_overwritten = |place: Place| earlier.iter().any(|m| m.to == place);
            let Move { from, guard, .. } = &mut later[0];
            for place in [Some(from), guard.as_mut()].into_iter().flatten() {
                if is_overwritten(*place) {
                    *place = self.copy(*place)?;
                }
            }
        }
        for Move { to, from, guard } in moves {
            let (op, c) = match guard {
                None => (Op::Copy, from),
                Some(guard) => (Op::Select, guard),
            };
            let (width, a, b) = (64, from, to);
            self.steps.push(Step {
                op,
                width,
                to,
                a,
                b,
                c,
            });
        }
        Some(())
    }
}

/// `pc` has the number of the PC, and what an instruction at this address reads from
/// it. `registers` are those that exist, by identifier.
pub fn translate(
    prepared: &PreparedInstruction,
    pc: (u128, u64),
    registers: &[Option<BitWord>],
    constants: &mut Constants,
) -> Option<Translation> {
    let mut t = Translator {
        pc,
        registers,
        constants,
        steps: vec![],
        results: 0,
        known: vec![],
    };
    for case in prepared.undefined_cases() {
        let a = t.expr(&case.condition)?;
        t.act(Op::Leave, 1, a, a);
    }
    let mut target = None;
    let mut moves: Vec<Move> = vec![];
    let mut guards = vec![];
    let mut always_has_effect = false;
    for effect in prepared.effects() {
        let (Effect::WriteRegister { guard, .. } | Effect::WriteMemory { guard, .. }) = effect;
        let guard = t.expr(guard)?;
        let guard = match t.constants.value(guard) {
            Some(0) => continue,
            Some(_) => None,
            None => Some(guard),
        };
        always_has_effect |= guard.is_none();
        guards.extend(guard);
        // What a guard protects is only calculated if it holds, because a load could
        // fail. So nothing else may use these results.
        let (known, skip) = (t.known.len(), t.steps.len());
        if let Some(guard) = guard {
            t.act(Op::Skip, 1, guard, guard);
        }
        let mut write = None;
        match effect {
            Effect::WriteRegister {
                register, value, ..
            } => {
                let to = register_number(register)?;
                let from = match value {
                    RegisterValue::Known(value) => t.expr(value)?,
                    RegisterValue::KnownIf { condition, value } => {
                        let is_known = t.expr(condition)?;
                        let zero = t.constants.place(0);
                        let is_unknown = t.step(Op::Equal, 1, [is_known, zero, zero])?;
                        t.act(Op::Leave, 1, is_unknown, is_unknown);
                        t.expr(value)?
                    }
                };
                write = Some((to, from));
            }
            Effect::WriteMemory {
                address,
                value,
                width,
                ..
            } => {
                let address = t.address(address)?;
                let value = t.expr(value)?;
                t.act(Op::Store, (width / 8) as u8, address, value);
            }
        }
        if guard.is_some() {
            let skipped = (t.steps.len() - skip - 1) as u64;
            t.steps[skip].b = t.constants.place(skipped);
            t.known.truncate(known);
        }
        match write {
            Some((to, from)) if to == pc.0 => {
                target.is_none().then_some(())?;
                // This instruction may also write a register that has the address.
                target = Some(match guard {
                    None if (from as usize) < registers.len() => t.copy(from)?,
                    None => from,
                    Some(guard) => {
                        let nowhere = t.constants.place(NOWHERE);
                        t.step(Op::Select, 64, [from, nowhere, guard])?
                    }
                });
            }
            Some((to, from)) => {
                let to = to as Place;
                let exists = registers.get(to as usize)?.is_some();
                (exists && moves.iter().all(|other| other.to != to)).then_some(())?;
                moves.push(Move { to, from, guard });
            }
            None => {}
        }
    }

    let cost = prepared.cost();
    let mut cycles = t.expr(&cost.cycles)?;
    if let Some(varying) = &cost.varying {
        // isa-spec does not load anything for the cost if there is no effect.
        (!reads_memory(&varying.cycles)).then_some(())?;
        let varying = t.expr(&varying.cycles)?;
        cycles = t.step(Op::Add, 64, [cycles, varying, cycles])?;
    }
    if let Some(without) = cost.without_effect
        && !always_has_effect
    {
        let mut any = t.constants.place(0);
        if let Some((first, others)) = guards.split_first() {
            any = *first;
            for guard in others {
                any = t.step(Op::Or, 1, [any, *guard, any])?;
            }
        }
        let without = t.constants.place(without.into());
        cycles = t.step(Op::Select, 64, [cycles, without, any])?;
    }
    t.write_registers(moves, [target, Some(cycles)])?;
    Some(Translation {
        steps: t.steps.into(),
        target,
        cycles,
    })
}

#[cfg(test)]
mod tests {
    use isa_spec::{
        evaluator::evaluate, instruction_semantics as s, semantic_matching::MachineState,
    };

    use super::*;

    /// All operands of up to 4 bits, and special ones of 32 and 64.
    #[test]
    fn operations_are_those_of_isa_spec() {
        type Build = fn(Expr, Expr, Expr, u16) -> Expr;
        let operations: [(&str, Build); 27] = [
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
            ("sign extend", |a, _, _, w| {
                s::sign_extend(a, (2 * w).min(64))
            }),
            ("zero extend", |a, _, _, w| {
                s::zero_extend(a, (2 * w).min(64))
            }),
            ("low half", |a, _, _, w| s::extract(a, w.div_ceil(2) - 1, 0)),
            ("high half", |a, _, _, w| s::extract(a, w - 1, w / 2)),
            ("concat", |a, _, c, w| {
                s::concat([s::extract(a, w.min(63) - 1, 0), c])
            }),
            ("select", |a, b, c, _| s::select(c, a, b)),
            ("add carry", s::add_carry_out),
            ("add overflow", s::add_overflow),
            ("sub carry", s::sub_carry_out),
            ("sub overflow", s::sub_overflow),
        ];
        let mut constants = Constants::new(0);
        let mut t = Translator {
            pc: (0, 0),
            registers: &[],
            constants: &mut constants,
            steps: vec![],
            results: 0,
            known: vec![],
        };
        for bits in [1, 2, 3, 4, 32, 64] {
            let top = 1u128 << (bits - 1);
            let all = (top << 1) - 1;
            let values: Vec<_> = match bits {
                32 | 64 => [
                    0,
                    1,
                    2,
                    31,
                    32,
                    33,
                    63,
                    64,
                    top - 1,
                    top,
                    top + 1,
                    all - 1,
                    all,
                ]
                .into(),
                _ => (0..=all).collect(),
            };
            let pairs = || {
                values
                    .iter()
                    .flat_map(|a| values.iter().map(move |b| (*a, *b)))
            };
            for (name, build) in operations {
                for ((a, b), c) in pairs().flat_map(|pair| [(pair, 0), (pair, 1)]) {
                    let constant = s::constant;
                    let expr = build(constant(a, bits), constant(b, bits), constant(c, 1), bits);
                    let expected = evaluate(&expr, &MachineState::default()).unwrap().value;
                    t.known.clear();
                    let place = t.expr(&expr).unwrap();
                    let found = t.constants.value(place).map(u128::from);
                    let case = format!("{name} of {a:#x}, {b:#x} and {c} with {bits} bits");
                    assert_eq!(found, Some(expected), "{case}");
                }
            }
        }
    }
}
