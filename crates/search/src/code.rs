//! Runs one instruction for many inputs at once.
//!
//! The evaluator of `isa-spec` is the definition of what an instruction does, but it
//! needs about a microsecond for each input, and pairs of instructions need billions
//! of them. So this turns the expressions of [`model::sequence`] into a list of simple
//! steps. A test compares both for every instruction of every ISA.
use std::collections::HashMap;

use isa_spec::{
    claim::Definition,
    instruction_semantics::{Expr, constant},
    isa_specification::ArchitecturalRegister,
    machine::Endianness,
    semantic_matching::BitWord,
};
use model::{
    TargetModel,
    places::selector,
    sequence::{RequirementKind, Semantics},
};
use rand::{RngExt, SeedableRng, rngs::StdRng};

/// How many inputs run at once.
pub const LANES: usize = 32;
/// One value for each input.
pub type Lanes = [u64; LANES];

/// What memory holds.
#[derive(Clone, Copy)]
pub enum Memory<'m> {
    /// Contents that depend only on the address.
    Any,
    /// The instruction only reads this word.
    Word(&'m Lanes),
}

/// The byte at an address. Neighbours have different ones, some with the highest bit.
pub fn byte(address: u32) -> u8 {
    (address.wrapping_mul(0x9e37_79b1) >> 23) as u8
}

type Slot = usize;

#[derive(Clone, Copy, Debug)]
enum Kind {
    Add,
    Sub,
    Mul,
    Divide,
    Remainder,
    And,
    Or,
    Xor,
    Not,
    ShiftLeft,
    ShiftRight,
    ShiftRightSigned,
    RotateRight,
    Equal,
    Less,
    LessSigned,
    /// The bits from this one on.
    Extract(u32),
    /// `b` has this many bits, and `a` stands above it.
    Concat(u32),
    SignExtend,
    CountOnes,
    /// The number of bytes.
    Load(u16),
    /// The arm for 1 is `b`, the other one `c`.
    Select,
    /// Of `a + b + c` or `a - b - c`.
    AddCarry,
    AddOverflow,
    SubBorrow,
    SubOverflow,
}

#[derive(Clone, Copy, Debug)]
struct Step {
    kind: Kind,
    /// Width of `a`.
    from: u32,
    /// Width of the result.
    width: u32,
    /// Unused ones are 0.
    parts: [Slot; 3],
    result: Slot,
}

/// A form of an instruction with chosen registers. All other operands are inputs.
#[derive(Default)]
pub struct Code {
    /// Of constants, inputs and results.
    slots: Vec<Lanes>,
    steps: Vec<Step>,
    /// Where each operand that is no register gets its raw value, with the number of
    /// the operand.
    fields: Vec<(usize, Slot)>,
    registers: Vec<(ArchitecturalRegister, Slot)>,
    /// Each value that the ISA does not say, with its bits.
    unknown: Vec<(Slot, u32)>,
    /// Each write to a register, with its condition and value.
    writes: Vec<(ArchitecturalRegister, Slot, Slot)>,
    /// Each write to memory, with its condition, address, value and bytes.
    stores: Vec<([Slot; 3], u16)>,
    /// All must be 1, or the ISA has no such instruction.
    encodable: Vec<Slot>,
    /// All must be 1, or nothing is known about what the instruction does.
    requirements: Vec<Slot>,
    endianness: Endianness,
}

fn mask(width: u32) -> u64 {
    u64::MAX >> (64 - width)
}

fn signed(value: u64, width: u32) -> i64 {
    ((value << (64 - width)) as i64) >> (64 - width)
}

/// Turns expressions into steps.
struct Builder<'b> {
    code: Code,
    defined: HashMap<BitWord, &'b Expr>,
    /// Results that exist already.
    known: HashMap<Expr, Slot>,
}

impl Builder<'_> {
    fn slot(&mut self, value: u64) -> Slot {
        self.code.slots.push([value; LANES]);
        self.code.slots.len() - 1
    }

    /// The slot with the value of an expression.
    fn compile(&mut self, expr: &Expr) -> Result<Slot, String> {
        if let Some(slot) = self.known.get(expr) {
            return Ok(*slot);
        }
        let slot = self.new_value(expr)?;
        self.known.insert(expr.clone(), slot);
        Ok(slot)
    }

    fn new_value(&mut self, expr: &Expr) -> Result<Slot, String> {
        let width = |expr: &Expr| {
            let width = expr.expr_width().ok_or("an expression without a width")?;
            match width {
                1..=64 => Ok(u32::from(width)),
                _ => Err(format!("a value with {width} bits")),
            }
        };
        let own = width(expr)?;
        let (kind, parts) = match expr {
            Expr::Const { value, .. } => return Ok(self.slot(*value as u64 & mask(own))),
            Expr::ReadRegister { register, .. } => {
                let Expr::Const { value, width } = **register else {
                    return Err("which register it reads depends on a value".into());
                };
                let name = BitWord::new(value, width);
                let value = *self
                    .defined
                    .get(&name)
                    .ok_or("it reads something unknown")?;
                return self.compile(value);
            }
            Expr::ReadMemory { address, width } => (Kind::Load(width / 8), vec![&**address]),
            Expr::Add(a, b) => (Kind::Add, vec![&**a, b]),
            Expr::Sub(a, b) => (Kind::Sub, vec![&**a, b]),
            Expr::Mul(a, b) => (Kind::Mul, vec![&**a, b]),
            Expr::UnsignedDivide(a, b) => (Kind::Divide, vec![&**a, b]),
            Expr::UnsignedRemainder(a, b) => (Kind::Remainder, vec![&**a, b]),
            Expr::And(a, b) => (Kind::And, vec![&**a, b]),
            Expr::Or(a, b) => (Kind::Or, vec![&**a, b]),
            Expr::Xor(a, b) => (Kind::Xor, vec![&**a, b]),
            Expr::Not(a) => (Kind::Not, vec![&**a]),
            Expr::ShiftLeft(a, b) => (Kind::ShiftLeft, vec![&**a, b]),
            Expr::LogicalShiftRight(a, b) => (Kind::ShiftRight, vec![&**a, b]),
            Expr::ArithmeticShiftRight(a, b) => (Kind::ShiftRightSigned, vec![&**a, b]),
            Expr::RotateRight(a, b) => (Kind::RotateRight, vec![&**a, b]),
            Expr::Equal(a, b) => (Kind::Equal, vec![&**a, b]),
            Expr::UnsignedLessThan(a, b) => (Kind::Less, vec![&**a, b]),
            Expr::SignedLessThan(a, b) => (Kind::LessSigned, vec![&**a, b]),
            Expr::Extract { value, low, .. } => (Kind::Extract((*low).into()), vec![&**value]),
            // The slots already have zeros above the value.
            Expr::ZeroExtend { value, .. } => return self.compile(value),
            Expr::SignExtend { value, .. } => (Kind::SignExtend, vec![&**value]),
            Expr::CountOnes(value) => (Kind::CountOnes, vec![&**value]),
            Expr::Concat(values) => {
                let (first, rest) = values.split_first().ok_or("an empty value")?;
                let (mut slot, mut from) = (self.compile(first)?, width(first)?);
                for part in rest {
                    let low = width(part)?;
                    let part = self.compile(part)?;
                    slot = self.step(Kind::Concat(low), from, from + low, [slot, part, 0]);
                    from += low;
                }
                return Ok(slot);
            }
            Expr::AddCarryOut {
                lhs, rhs, carry_in, ..
            } => (Kind::AddCarry, vec![&**lhs, rhs, carry_in]),
            Expr::AddOverflow {
                lhs, rhs, carry_in, ..
            } => (Kind::AddOverflow, vec![&**lhs, rhs, carry_in]),
            Expr::SubCarryOut {
                lhs,
                rhs,
                borrow_in,
                ..
            } => (Kind::SubBorrow, vec![&**lhs, rhs, borrow_in]),
            Expr::SubOverflow {
                lhs,
                rhs,
                borrow_in,
                ..
            } => (Kind::SubOverflow, vec![&**lhs, rhs, borrow_in]),
            Expr::Select {
                condition,
                when_true,
                when_false,
            } => (Kind::Select, vec![&**condition, when_true, when_false]),
            Expr::Operand(_) | Expr::DerivedValue(_) => {
                return Err("an expression that is not resolved".into());
            }
        };
        let from = width(parts[0])?;
        let mut slots = [0; 3];
        for (slot, part) in slots.iter_mut().zip(parts) {
            *slot = self.compile(part)?;
        }
        Ok(self.step(kind, from, own, slots))
    }

    fn step(&mut self, kind: Kind, from: u32, width: u32, parts: [Slot; 3]) -> Slot {
        let result = self.slot(0);
        self.code.steps.push(Step {
            kind,
            from,
            width,
            parts,
            result,
        });
        result
    }
}

impl Code {
    /// `registers` has the register of each register operand. An error says why the
    /// instruction cannot run here.
    pub fn new(
        semantics: &Semantics,
        model: &TargetModel,
        form: usize,
        registers: &[Option<ArchitecturalRegister>],
    ) -> Result<Self, String> {
        let syntax = &model.syntax.forms[form];
        let mut fields = vec![];
        let mut operands = vec![];
        for (index, register) in registers.iter().enumerate() {
            let operand = &syntax.operands[index];
            let width = operand.bits.len() as u16;
            operands.push(match register {
                Some(register) => {
                    let mut named = model.instructions[form].operands[index].registers.iter();
                    let value = named.find(|(_, known)| known == register);
                    let (value, _) = value.ok_or("an operand cannot name the register")?;
                    constant(operand.encode(*value)?.into(), width)
                }
                None => {
                    let field = semantics.unknown(index as u16, width);
                    fields.push((index, field.clone()));
                    field
                }
            });
        }
        let mut sequence = semantics.sequence();
        sequence.push(form, &operands)?;
        let writes = sequence.register_writes();
        let stores = sequence.memory_writes();
        let requirements = sequence.requirements();
        let unknown = sequence.unknown_writes().iter();
        let unknown: Vec<_> = unknown.map(|write| write.value.clone()).collect();

        let defined = sequence.definitions().iter();
        let mut builder = Builder {
            code: Self {
                endianness: model.machine.data_endianness,
                ..Self::default()
            },
            defined: defined.map(|d| (d.name, &d.value)).collect(),
            known: HashMap::new(),
        };
        // Slot 0 is what steps with fewer parts name.
        builder.slot(0);
        for (index, field) in fields {
            let slot = builder.slot(0);
            builder.known.insert(field, slot);
            builder.code.fields.push((index, slot));
        }
        for value in unknown {
            let width = value.expr_width().ok_or("an expression without a width")?;
            let slot = builder.slot(0);
            builder.known.insert(value, slot);
            builder.code.unknown.push((slot, width.into()));
        }
        // No right rule depends on them, so any value does. Different ones show that a rule
        // depends on them.
        let mut random = StdRng::seed_from_u64(1);
        builder.code.choose_unknown(|| random.random());
        let isa = &model.machine.isa;
        let all = || {
            isa.registers
                .iter()
                .filter(|r| **r != isa.pc)
                .chain([&isa.pc])
        };
        for register in all() {
            let slot = builder.slot(0);
            let read = Definition::read(selector(*register), register.width.into());
            builder.known.insert(read, slot);
            builder.code.registers.push((*register, slot));
        }
        for write in writes {
            let mut target = &write.register;
            while let Expr::ReadRegister { register, .. } = target
                && let Expr::Const { value, width } = **register
                && let Some(value) = builder.defined.get(&BitWord::new(value, width))
            {
                target = value;
            }
            let Expr::Const { value, width } = *target else {
                return Err("which register it writes depends on a value".into());
            };
            let register = all().find(|r| selector(**r) == BitWord::new(value, width));
            let register = register.ok_or("it writes an unknown register")?;
            let condition = builder.compile(&write.condition)?;
            let value = builder.compile(&write.value)?;
            builder.code.writes.push((*register, condition, value));
        }
        for store in stores {
            let condition = builder.compile(&store.condition)?;
            let address = builder.compile(&store.address)?;
            let parts = [condition, address, builder.compile(&store.value)?];
            builder.code.stores.push((parts, store.bytes));
        }
        for requirement in requirements {
            let holds = builder.compile(&requirement.holds)?;
            match requirement.kind {
                RequirementKind::Encodable => builder.code.encodable.push(holds),
                _ => builder.code.requirements.push(holds),
            }
        }
        Ok(builder.code)
    }

    /// Gives every lane other values where the ISA does not say what a register gets.
    fn choose_unknown(&mut self, mut value: impl FnMut() -> u64) {
        for (slot, width) in &self.unknown {
            self.slots[*slot] = [(); LANES].map(|()| value() & mask(*width));
        }
    }

    /// The number of the input with the raw value of an operand. `None` if it is a
    /// register.
    pub fn field(&self, operand: usize) -> Option<usize> {
        let mut fields = self.fields.iter();
        let found = fields.find(|(index, _)| *index == operand);
        found.map(|(_, slot)| *slot)
    }

    /// The number of the input with the value of a register. The PC has the address of
    /// the instruction.
    pub fn register(&self, register: ArchitecturalRegister) -> usize {
        let mut registers = self.registers.iter();
        let found = registers.find(|(known, _)| *known == register);
        found.expect("every register has a slot").1
    }

    pub fn input(&mut self, number: usize) -> &mut Lanes {
        &mut self.slots[number]
    }

    /// Calculates the first `count` lanes.
    pub fn run(&mut self, count: usize, memory: Memory) {
        for step in &self.steps {
            // Parts always have an earlier slot than the result.
            let (before, after) = self.slots.split_at_mut(step.result);
            let parts = step.parts.map(|slot| &before[slot]);
            step.run(parts, &mut after[0], count, memory, self.endianness);
        }
    }

    /// Whether the ISA has an instruction with these operands. A rule that needs
    /// another one does not apply, which is not undefined behavior.
    pub fn is_encodable(&self, lane: usize) -> bool {
        let mut encodable = self.encodable.iter();
        encodable.all(|slot| self.slots[*slot][lane] == 1)
    }

    /// Whether it is known what the instruction does.
    pub fn is_defined(&self, lane: usize) -> bool {
        let mut requirements = self.requirements.iter();
        requirements.all(|slot| self.slots[*slot][lane] == 1)
    }

    /// What it writes to a register, or `None` if it keeps its value.
    pub fn written(&self, register: ArchitecturalRegister, lane: usize) -> Option<u32> {
        let mut writes = self.writes.iter();
        let write = writes.find(|(r, on, _)| *r == register && self.slots[*on][lane] == 1);
        write.map(|(_, _, value)| self.slots[*value][lane] as u32)
    }

    /// Every byte that it writes to memory, sorted by address.
    pub fn stored(&self, lane: usize) -> Vec<(u32, u8)> {
        let mut all = vec![];
        for ([condition, address, value], count) in &self.stores {
            let [condition, address, value] =
                [condition, address, value].map(|slot| self.slots[*slot][lane]);
            if condition == 1 {
                all.extend(bytes(
                    address as u32,
                    value,
                    (*count).into(),
                    self.endianness,
                ));
            }
        }
        all.sort_unstable();
        all
    }
}

/// The bytes of a value in memory, each with its address.
pub fn bytes(
    address: u32,
    value: u64,
    count: usize,
    endianness: Endianness,
) -> impl Iterator<Item = (u32, u8)> {
    (0..count).map(move |index| {
        let position = endianness.byte_position(index, count);
        (
            address.wrapping_add(index as u32),
            (value >> (8 * position)) as u8,
        )
    })
}

impl Step {
    /// Calculates the first `count` results.
    fn run(
        &self,
        [a, b, c]: [&Lanes; 3],
        result: &mut Lanes,
        count: usize,
        memory: Memory,
        endianness: Endianness,
    ) {
        let (from, width) = (self.from, self.width);
        let sign = |value| signed(value, from);
        // A flag can need one more bit than its operands.
        let wide = |value: u64| u128::from(value);
        let has_sign = |value: u128| value >> (from - 1) & 1 == 1;
        // A loop of its own for each kind, so that the compiler can use vectors.
        macro_rules! each {
            (|$a:ident, $b:ident, $c:ident| $value:expr) => {
                for lane in 0..count {
                    let ($a, $b, $c) = (a[lane], b[lane], c[lane]);
                    let _ = ($b, $c);
                    result[lane] = $value & mask(width);
                }
            };
        }
        match self.kind {
            Kind::Add => each!(|a, b, c| a.wrapping_add(b)),
            Kind::Sub => each!(|a, b, c| a.wrapping_sub(b)),
            Kind::Mul => each!(|a, b, c| a.wrapping_mul(b)),
            Kind::Divide => each!(|a, b, c| a.checked_div(b).unwrap_or(u64::MAX)),
            Kind::Remainder => each!(|a, b, c| a.checked_rem(b).unwrap_or(a)),
            Kind::And => each!(|a, b, c| a & b),
            Kind::Or => each!(|a, b, c| a | b),
            Kind::Xor => each!(|a, b, c| a ^ b),
            Kind::Not => each!(|a, b, c| !a),
            Kind::ShiftLeft => {
                each!(|a, b, c| if b < from.into() { a << b } else { 0 })
            }
            Kind::ShiftRight => {
                each!(|a, b, c| if b < from.into() { a >> b } else { 0 })
            }
            Kind::ShiftRightSigned => {
                each!(|a, b, c| (sign(a) >> b.min(63)) as u64)
            }
            Kind::RotateRight => each!(|a, b, c| {
                let distance = b % u64::from(from);
                match distance {
                    0 => a,
                    _ => a >> distance | a << (u64::from(from) - distance),
                }
            }),
            Kind::Equal => each!(|a, b, c| u64::from(a == b)),
            Kind::Less => each!(|a, b, c| u64::from(a < b)),
            Kind::LessSigned => each!(|a, b, c| u64::from(sign(a) < sign(b))),
            Kind::Extract(low) => each!(|a, b, c| a >> low),
            Kind::Concat(low) => each!(|a, b, c| a << low | b),
            Kind::SignExtend => each!(|a, b, c| sign(a) as u64),
            Kind::CountOnes => each!(|a, b, c| u64::from(a.count_ones())),
            Kind::Select => each!(|a, b, c| if a == 1 { b } else { c }),
            Kind::AddCarry => {
                each!(|a, b, c| { u64::from((wide(a) + wide(b) + wide(c)) >> from != 0) })
            }
            Kind::AddOverflow => each!(|a, b, c| {
                let sum = wide(a) + wide(b) + wide(c);
                u64::from(has_sign(!(wide(a) ^ wide(b)) & (wide(a) ^ sum)))
            }),
            Kind::SubBorrow => each!(|a, b, c| u64::from(wide(a) >= wide(b) + wide(c))),
            Kind::SubOverflow => each!(|a, b, c| {
                let difference = wide(a).wrapping_sub(wide(b)).wrapping_sub(wide(c));
                u64::from(has_sign((wide(a) ^ wide(b)) & (wide(a) ^ difference)))
            }),
            Kind::Load(bytes) => {
                for lane in 0..count {
                    let address = a[lane] as u32;
                    result[lane] = match memory {
                        Memory::Any => load(address, bytes.into(), endianness, byte),
                        // The word is aligned.
                        Memory::Word(word) => {
                            let word = self::bytes(0, word[lane], 4, endianness);
                            let word: Vec<_> = word.map(|(_, byte)| byte).collect();
                            let byte = |address: u32| word[address as usize % 4];
                            load(address, bytes.into(), endianness, byte)
                        }
                    };
                }
            }
        }
    }
}

fn load(address: u32, count: usize, endianness: Endianness, byte: impl Fn(u32) -> u8) -> u64 {
    let bytes = (0..count).map(|index| {
        let position = endianness.byte_position(index, count);
        u64::from(byte(address.wrapping_add(index as u32))) << (8 * position)
    });
    bytes.sum()
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use isa_spec::{
        evaluator::{EvalError, Fault, PreparedInstruction, ReadState},
        machine::word_to_bits,
        syntax::OperandKind,
    };

    /// The registers, and the selectors of those that get an unknown value. Each bit of
    /// such a value is 1.
    struct State(Vec<(ArchitecturalRegister, u64)>, RefCell<Vec<BitWord>>);

    impl State {
        fn find(&self, name: BitWord) -> Result<(ArchitecturalRegister, u64), Fault> {
            let mut registers = self.0.iter();
            let found = registers.find(|(register, _)| selector(*register) == name);
            found.copied().ok_or(Fault::Unmapped)
        }
    }

    impl ReadState for State {
        fn read_register(&self, name: BitWord) -> Result<BitWord, Fault> {
            let (register, value) = self.find(name)?;
            Ok(BitWord::new(value.into(), register.width.into()))
        }

        fn register_width(&self, name: BitWord) -> Result<u16, Fault> {
            Ok(self.find(name)?.0.width.into())
        }

        fn unknown_value(&self, name: BitWord) -> Result<BitWord, Fault> {
            self.1.borrow_mut().push(name);
            Ok(BitWord::new(u128::MAX, self.register_width(name)?))
        }

        fn read_byte(&self, address: u128) -> Result<u8, Fault> {
            Ok(byte(address as u32))
        }

        fn check_store(&self, _address: u128) -> Result<(), Fault> {
            Ok(())
        }
    }

    /// Runs every form of every ISA with random operands, here and in the evaluator.
    #[test]
    fn does_the_same_as_the_evaluator() {
        let mut random = StdRng::seed_from_u64(1);
        for (machine, abi) in cli::targets() {
            let model = TargetModel::derive(&machine, &abi).unwrap();
            let semantics = Semantics::new(&model);
            let decoder = machine.isa.decode_index();
            let (mut compared, mut defined, mut unable) = (0, 0, vec![]);
            let mut unknown = 0;
            for (index, form) in model.syntax.forms.iter().enumerate() {
                let mut kinds = form.operands.iter().map(|o| &o.operand.kind);
                if kinds.any(|kind| matches!(kind, OperandKind::RegisterList)) {
                    continue;
                }
                let mut has_run = false;
                for _ in 0..12 {
                    let facts = &model.instructions[index].operands;
                    let registers = facts.iter().zip(&form.operands).map(|(facts, operand)| {
                        let is_register = operand.operand.kind == OperandKind::Register;
                        is_register.then(|| {
                            facts.registers[random.random_range(0..facts.registers.len())].1
                        })
                    });
                    let registers: Vec<_> = registers.collect();
                    let mut code = match Code::new(&semantics, &model, index, &registers) {
                        Ok(code) => code,
                        // The registers can be ones that the ISA does not allow.
                        Err(_) => continue,
                    };
                    let mut words = vec![];
                    let mut states = vec![];
                    for lane in 0..LANES {
                        let mut values = vec![];
                        for (position, operand) in form.operands.iter().enumerate() {
                            let raw = random.random::<u64>() & mask(operand.bits.len() as u32);
                            if let Some(field) = code.field(position) {
                                code.input(field)[lane] = raw;
                                values.push(operand.decode(raw).unwrap_or(0));
                            } else {
                                let mut named = facts[position].registers.iter();
                                let named = named.find(|(_, r)| Some(*r) == registers[position]);
                                values.push(named.unwrap().0);
                            }
                        }
                        words.push(form.encode(&values).ok());
                        let mut state = State(vec![], RefCell::default());
                        for register in machine.isa.registers.iter().chain([&machine.isa.pc]) {
                            if state.find(selector(*register)).is_ok() {
                                continue;
                            }
                            let small = random.random::<bool>();
                            let mut value: u64 = random.random_range(0..64);
                            if !small {
                                value = random.random::<u32>().into();
                            }
                            value &= mask(register.width.into());
                            let read = match *register == machine.isa.pc {
                                true => {
                                    value &= 0xffff_fff0;
                                    value.wrapping_add(machine.pc_read_offset.into()) & mask(32)
                                }
                                false => value,
                            };
                            if let Some(known) = abi.registers.constant(*register) {
                                value = known.into();
                                state.0.push((*register, value));
                            } else {
                                state.0.push((*register, read));
                            }
                            let input = code.register(*register);
                            code.input(input)[lane] = value;
                        }
                        states.push(state);
                    }
                    code.choose_unknown(|| 0);
                    code.run(LANES, Memory::Any);
                    let isa = &machine.isa;
                    let written = |code: &Code, lane| {
                        let all = isa.registers.iter().filter(|r| **r != isa.pc);
                        let written = all.chain([&isa.pc]).filter_map(|register| {
                            let value = code.written(*register, lane)?;
                            let value = BitWord::new(value.into(), register.width.into());
                            Some((selector(*register), value))
                        });
                        let mut written: Vec<_> = written.collect();
                        written.sort_by_key(|(register, _)| register.value);
                        written
                    };
                    let with_zeros: Vec<_> = (0..LANES).map(|lane| written(&code, lane)).collect();
                    code.choose_unknown(|| u64::MAX);
                    code.run(LANES, Memory::Any);
                    for lane in 0..LANES {
                        let Some(word) = words[lane] else { continue };
                        // Another form can have the same bits with these operands.
                        let bits = word_to_bits(word.into(), form.pattern.len());
                        let Some(decoded) = decoder.decode(&bits) else {
                            continue;
                        };
                        let Ok(prepared) = PreparedInstruction::for_machine(&decoded, &machine)
                        else {
                            continue;
                        };
                        let name = &form.form.name;
                        let writes = match prepared.writes(&states[lane]) {
                            Ok(writes) if writes.undefined().is_none() => writes,
                            Ok(_)
                            | Err(
                                EvalError::Memory { .. }
                                | EvalError::ConflictingMemoryWrite { .. }
                                | EvalError::ConflictingRegisterWrite { .. },
                            ) => {
                                assert!(
                                    !code.is_encodable(lane) || !code.is_defined(lane),
                                    "{name}"
                                );
                                compared += 1;
                                continue;
                            }
                            Err(error) => panic!("{name}: {error}"),
                        };
                        compared += 1;
                        // Some requirements are about more than the evaluator knows.
                        if !code.is_encodable(lane) || !code.is_defined(lane) {
                            continue;
                        }
                        defined += 1;
                        has_run = true;
                        let mut theirs = writes.registers().to_vec();
                        theirs.sort_by_key(|(register, _)| register.value);
                        assert_eq!(written(&code, lane), theirs, "{name}");
                        // Only an unknown value is another one now.
                        for ((register, value), (_, before)) in theirs.iter().zip(&with_zeros[lane])
                        {
                            let is_unknown = states[lane].1.borrow().contains(register);
                            unknown += usize::from(is_unknown);
                            let zero = BitWord::new(0, value.width);
                            let expected = if is_unknown { zero } else { *value };
                            assert_eq!(*before, expected, "{name}");
                        }
                        let bytes = writes.memory().iter();
                        let mut bytes: Vec<_> = bytes.map(|(a, b)| (*a as u32, *b)).collect();
                        bytes.sort_unstable();
                        assert_eq!(code.stored(lane), bytes, "{name}");
                    }
                }
                if !has_run {
                    unable.push(&form.form.name);
                }
            }
            println!(
                "{}: {compared} {defined} {unknown} {unable:?}",
                machine.name
            );
            // The only ISA whose manual leaves values open.
            assert_eq!(unknown > 0, machine.name == "lanai", "{}", machine.name);
            assert!(defined * 10 > compared * 3, "{}: {defined}", machine.name);
        }
    }
}
