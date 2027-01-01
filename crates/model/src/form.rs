//! One assembly form with its effects resolved: fixed fields are constants, and
//! operand fields are parts of virtual registers (see [`crate::context`]).
use std::collections::{BTreeMap, BTreeSet, HashSet};

use isa_spec::{
    bit::{Bit, BitPattern},
    evaluator::{PreparedInstruction, evaluate},
    instruction_semantics::{
        Effect, Expr, OperandRef, RegisterRef, RegisterValue, ValueName, add, and_expr, bool_const,
        concat, constant, equal, extract, mul, or_expr, read_register, rotate_right, select,
        sign_extend, sub, zero_extend,
    },
    isa_specification::{ArchitecturalRegister, DecodeMatch, DecodedInstruction, Undefined},
    machine::word_to_bits,
    semantic_matching::{BitWord, MachineState},
    syntax::{OperandKind, ResolvedForm, ResolvedOperand},
};

use crate::context::{
    Context, Sample, all, any, both, conjuncts, constant_value, either, is_bool, mix, negate,
    number, same_number, visit,
};

/// Enough to refute most false claims without the solver.
const SAMPLES: u64 = 64;

pub(crate) struct Form<'a> {
    pub context: &'a Context<'a>,
    pub syntax: &'a ResolvedForm<'a>,
    /// Without those whose guard is always false.
    pub effects: Vec<Effect>,
    /// Without those whose condition is always false.
    pub undefined: Vec<Undefined>,
    /// Raw operand values that the ISA allows, by operand. Which of them it
    /// allows together is in `syntax.distinct`.
    pub allowed: Vec<Expr>,
    /// For a register operand, the number of the register that it names.
    pub selectors: Vec<Option<Expr>>,
    /// For a register operand or list, as in [`crate::OperandModel`].
    pub registers: Vec<Vec<(i64, ArchitecturalRegister)>>,
    pub samples: Vec<Sample>,
}

/// A register that an effect accesses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Named {
    Fixed(ArchitecturalRegister),
    Operand(usize),
}

/// Something that an effect reads.
#[derive(Clone, Debug)]
pub(crate) enum Read {
    Register { selector: Expr, width: u16 },
    Memory { address: Expr, width: u16 },
}

/// A read, and when it happens.
#[derive(Clone, Debug)]
pub(crate) struct Reached {
    pub read: Read,
    /// It happens if all of these hold.
    pub path: Vec<Expr>,
    /// The effect that contains it, or `None` for an undefined case.
    pub effect: Option<usize>,
}

impl<'a> Form<'a> {
    pub fn new(context: &'a Context<'a>, syntax: &'a ResolvedForm<'a>) -> Result<Self, String> {
        let any_value = vec![None; syntax.operands.len()];
        let resolved = resolve(context, syntax, &any_value)?;
        let Resolved {
            effects,
            undefined,
            samples,
        } = resolved.ok_or("it has no encoding")?;
        // The evaluator checks widths and the registers that effects name.
        for sample in samples.iter().take(8) {
            prepared(context, syntax, sample)?;
        }
        let allowed = (0..syntax.operands.len()).map(|i| allowed(context, syntax, i));
        let mut form = Self {
            context,
            syntax,
            effects,
            undefined,
            allowed: allowed.collect(),
            selectors: vec![],
            registers: vec![],
            samples,
        };
        form.name_registers()?;
        Ok(form)
    }

    /// The form with some raw operand values chosen. `None` if the ISA does not
    /// allow them together.
    pub fn with_operands(&self, chosen: &[Option<u64>]) -> Result<Option<Self>, String> {
        let resolved = resolve(self.context, self.syntax, chosen)?;
        Ok(resolved.map(|resolved| Self {
            context: self.context,
            syntax: self.syntax,
            effects: resolved.effects,
            undefined: resolved.undefined,
            // What an operand names does not depend on the choice.
            allowed: self.allowed.clone(),
            selectors: self.selectors.clone(),
            registers: self.registers.clone(),
            samples: resolved.samples,
        }))
    }

    pub fn operand(&self, index: usize) -> &ResolvedOperand<'a> {
        &self.syntax.operands[index]
    }

    fn raw(&self, index: usize) -> Expr {
        self.context.operand(index, self.operand(index).bits.len())
    }

    /// Whether the effects or the undefined cases have a read of a flag anywhere, also one
    /// that never happens.
    pub fn mentions_flag(&self) -> bool {
        let reads = reads(self.context, &self.effects, &self.undefined);
        let mut reads = reads.iter().map(|reached| &reached.read);
        reads.any(|read| matches!(read, Read::Register { width: 1, .. }))
    }

    /// Whether the premises imply the conclusion for every allowed operand
    /// value and every state.
    pub fn implies(&self, premises: &[Expr], conclusion: &Expr) -> Result<bool, String> {
        let mut used = self.context.operands_in(conclusion);
        for premise in premises {
            used.extend(self.context.operands_in(premise));
        }
        let allowed = used.iter().map(|&i| self.allowed[i].clone());
        let distinct = self.syntax.distinct.iter();
        let distinct = distinct.filter(|pair| pair.iter().all(|i| used.contains(i)));
        let distinct = distinct.map(|&[a, b]| negate(equal(self.raw(a), self.raw(b))));
        let allowed: Vec<_> = allowed.chain(distinct).collect();
        let name = &self.syntax.form.name;
        let context = self.context;
        context.implies(name, premises, &allowed, conclusion, &self.samples)
    }

    pub fn possible(&self, conditions: &[Expr]) -> Result<bool, String> {
        Ok(!self.implies(conditions, &never())?)
    }

    /// Register writes as guard, register number and value.
    pub fn register_writes(&self) -> impl Iterator<Item = (&Expr, &Expr, &RegisterValue)> {
        register_writes(&self.effects)
    }

    /// Finds what every register operand names, from its use as a register
    /// number. An operand that is never used as one names itself.
    fn name_registers(&mut self) -> Result<(), String> {
        let mut numbers: Vec<Expr> = self.register_writes().map(|(_, r, _)| r.clone()).collect();
        for Reached { read, .. } in reads(self.context, &self.effects, &self.undefined) {
            if let Read::Register { selector, .. } = read {
                numbers.push(selector);
            }
        }
        let count = self.syntax.operands.len();
        let mut selectors: Vec<Option<Expr>> = vec![None; count];
        for number in numbers {
            if self.context.reads_state(&number) {
                return Err(
                    "it selects a register by a number that depends on the state, as \
                     register windows do, but every name must stand for one fixed register"
                        .into(),
                );
            }
            let operands = Vec::from_iter(self.context.operands_in(&number));
            let index = match operands[..] {
                [] => continue,
                [index] => index,
                _ => return Err("it combines several operands into one register number".into()),
            };
            let operand = self.operand(index);
            let name = &operand.operand.name;
            if operand.operand.kind != OperandKind::Register {
                return Err(format!(
                    "operand `{name}` selects a register but is not a register operand"
                ));
            }
            match &selectors[index] {
                Some(known) if !self.implies(&[], &same_number(known, &number))? => {
                    return Err(format!("operand `{name}` stands for several registers"));
                }
                _ => selectors[index] = Some(number),
            }
        }
        for (index, selector) in selectors.iter_mut().enumerate() {
            if self.operand(index).operand.kind == OperandKind::Register {
                selector.get_or_insert_with(|| self.raw(index));
            }
        }
        self.registers = (0..count)
            .map(|index| self.named_by(index, selectors[index].as_ref()))
            .collect::<Result<_, _>>()?;
        self.selectors = selectors;
        Ok(())
    }

    fn named_by(
        &self,
        index: usize,
        selector: Option<&Expr>,
    ) -> Result<Vec<(i64, ArchitecturalRegister)>, String> {
        let operand = self.operand(index);
        let (name, width) = (&operand.operand.name, operand.bits.len());
        let mut sample = self.samples[0].clone();
        let mut allowed = |raw: u64| {
            sample.operands[index] = BitWord::new(raw.into(), width as u16);
            let holds = self.context.all_hold(&self.allowed[index..=index], &sample);
            Ok::<_, String>(holds?.then(|| sample.clone()))
        };
        let unnamed = |value| format!("operand `{name}`: {value} is not a register of the ISA");
        let mut registers = vec![];
        if let Some(selector) = selector {
            if width > 8 {
                return Err(format!("operand `{name}` has more than 256 registers"));
            }
            for raw in 0..1 << width {
                let Some(sample) = allowed(raw)? else {
                    continue;
                };
                let number = self.context.evaluate(selector, &sample)?;
                let register = self.context.register(number).ok_or_else(|| unnamed(raw))?;
                registers.push((raw as i64, register));
            }
        } else if operand.operand.kind == OperandKind::RegisterList {
            let number_width = self.context.machine.isa.sp.register.identifier_width;
            for bit in 0..width {
                if !self.possible(&[self.listed(index, bit as i64)])? {
                    continue;
                }
                let number = BitWord::new(bit as u128, number_width.into());
                let register = self.context.register(number);
                registers.push((bit as i64, register.ok_or_else(|| unnamed(bit as u64))?));
            }
        }
        Ok(registers)
    }

    /// Whether a register list contains the register with this bit number.
    pub fn listed(&self, index: usize, bit: i64) -> Expr {
        extract(self.raw(index), bit as u16, bit as u16)
    }

    pub fn name(&self, selector: &Expr) -> Result<Named, String> {
        match constant_value(selector) {
            Some(number) => self
                .context
                .register(number)
                .map(Named::Fixed)
                .ok_or_else(|| format!("register number {} is not in the ISA", number.value)),
            // `name_registers` has checked that there is exactly one operand.
            None => Ok(Named::Operand(
                *self
                    .context
                    .operands_in(selector)
                    .first()
                    .expect("a register number is a constant or uses an operand"),
            )),
        }
    }

    /// The number of a register that [`Self::name`] returned.
    pub fn selector(&self, named: Named) -> Expr {
        match named {
            Named::Fixed(register) => number(register),
            Named::Operand(index) => self.selectors[index]
                .clone()
                .expect("only register operands are named"),
        }
    }

    /// Whether `register` is written, by any effect.
    pub fn writes(&self, selector: &Expr) -> Expr {
        any(self
            .register_writes()
            .map(|(guard, written, _)| both(guard.clone(), same_number(written, selector))))
    }

    /// The address of the instruction itself.
    pub fn own_address(&self) -> Expr {
        let machine = self.context.machine;
        let pc = self.context.read(number(machine.isa.pc), 32);
        offset(pc, -i64::from(machine.pc_read_offset))
    }

    /// What a numeric operand stands for, as a 32-bit number. `None` for
    /// registers, lists and names.
    pub fn value(&self, index: usize) -> Option<Expr> {
        let raw = self.raw(index);
        let ResolvedOperand { operand, bits, .. } = self.operand(index);
        let width = bits.len() as u16;
        let scaled = |value: Expr| match operand.low_zeros {
            0 => value,
            zeros => concat([value, constant(0, zeros.into())]),
        };
        // The first field of a kind that has two parts.
        let first = || {
            let split = width - self.operand(index).first_width as u16;
            (
                extract(raw.clone(), width - 1, split),
                extract(raw.clone(), split - 1, 0),
            )
        };
        Some(match &operand.kind {
            OperandKind::Immediate { signed: false } => zero_extend(scaled(raw), 32),
            OperandKind::Immediate { signed: true } => sign_extend(scaled(raw), 32),
            OperandKind::OnesElsewhere => {
                let field = ((1u64 << width) - 1) << operand.low_zeros;
                or_expr(
                    zero_extend(scaled(raw), 32),
                    constant((!(field as u32)).into(), 32),
                )
            }
            OperandKind::PcRelative { offset: base } => {
                offset(sign_extend(scaled(raw), 32), (*base).into())
            }
            OperandKind::SignMagnitude => {
                let (sign, magnitude) = first();
                let magnitude = zero_extend(scaled(magnitude), 32);
                select(sign, magnitude.clone(), sub(constant(0, 32), magnitude))
            }
            OperandKind::Rotated { step, .. } => {
                let (rotation, value) = first();
                let amount = mul(zero_extend(rotation, 32), constant((*step).into(), 32));
                rotate_right(zero_extend(value, 32), amount)
            }
            // The value of an explicit rotation is not the rotated number.
            OperandKind::Register
            | OperandKind::RegisterList
            | OperandKind::Names(_)
            | OperandKind::ExplicitRotation { .. } => return None,
        })
    }

    /// Delay slots that the evaluator gives this form, when no operand names
    /// the PC as a destination.
    pub fn delay_slots(&self) -> Result<u8, String> {
        let pc = self.context.machine.isa.pc;
        let names_pc = |sample: &&Sample| {
            (0..sample.operands.len()).any(|i| {
                self.registers[i].contains(&(sample.operands[i].value as i64, pc))
                    && self.operand(i).operand.kind == OperandKind::Register
            })
        };
        let sample = self.samples.iter().find(|s| !names_pc(s));
        let sample = sample.unwrap_or(&self.samples[0]);
        prepared(self.context, self.syntax, sample).map(|p| p.delay_slots())
    }

    /// Whether two lists of effects leave the same state, given the premises.
    /// If either list has several memory writes, the answer is no. A value that can be
    /// unknown is equal to nothing, not even to itself: each run gives another one.
    pub fn equivalent(
        &self,
        ours: &[Effect],
        premises: &[Expr],
        theirs: &[Effect],
    ) -> Result<bool, String> {
        for (from, to) in [(ours, theirs), (theirs, ours)] {
            for effect in from {
                let (guard, claim) = match effect {
                    Effect::WriteRegister {
                        guard,
                        register,
                        value,
                    } => {
                        let width = value.width().ok_or("a value has no width")?;
                        (guard, writes_register(to, register, value, width))
                    }
                    Effect::WriteMemory {
                        guard,
                        address,
                        value,
                        width,
                    } => (guard, writes_memory(to, address, value, *width)),
                };
                let premises = [premises, std::slice::from_ref(guard)].concat();
                if !self.implies(&premises, &claim)? {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }
}

/// The guard, the register's number and the new value of each.
fn register_writes(effects: &[Effect]) -> impl Iterator<Item = (&Expr, &Expr, &RegisterValue)> {
    effects.iter().filter_map(|effect| match effect {
        Effect::WriteRegister {
            guard,
            register,
            value,
        } => Some((guard, register, value)),
        Effect::WriteMemory { .. } => None,
    })
}

/// Whether the register certainly holds this after `effects`, and no value that nobody
/// knows is involved.
fn writes_register(effects: &[Effect], register: &Expr, value: &RegisterValue, width: u16) -> Expr {
    let value_of = |value: &RegisterValue| match value {
        RegisterValue::Known(value) | RegisterValue::KnownIf { value, .. } => value.clone(),
    };
    let writes = register_writes(effects).filter(|(.., value)| value.width() == Some(width));
    // The values, and whether each is known, which has one bit.
    let (values, known): (Vec<_>, Vec<_>) = writes
        .map(|(guard, register, value)| {
            let known = (guard, register, value.is_known());
            ((guard, register, value_of(value)), known)
        })
        .unzip();
    let after = |writes: &[(&Expr, &Expr, Expr)], width, old| {
        let writes = writes
            .iter()
            .map(|(guard, written, value)| (*guard, *written, value));
        written_value(writes, register, width, old)
    };
    let old = read_register(register.clone(), width);
    all([
        value.is_known(),
        after(&known, 1, bool_const(true)),
        equal(value_of(value), after(&values, width, old)),
    ])
}

/// Every read of the state in `effects`.
pub(crate) fn reads(
    context: &Context,
    effects: &[Effect],
    undefined: &[Undefined],
) -> Vec<Reached> {
    let mut reads = vec![];
    for case in undefined {
        reads_in(context, &case.condition, &mut vec![], &mut |read, path| {
            reads.push(Reached {
                read,
                path: path.to_vec(),
                effect: None,
            });
        });
    }
    for (index, effect) in effects.iter().enumerate() {
        let (guard, parts) = match effect {
            Effect::WriteRegister {
                guard,
                register,
                value,
            } => match value {
                RegisterValue::Known(value) => (guard, vec![(register, None), (value, None)]),
                // The value is calculated only if it counts.
                RegisterValue::KnownIf { condition, value } => {
                    let value = (value, Some(condition));
                    (guard, vec![(register, None), (condition, None), value])
                }
            },
            Effect::WriteMemory {
                guard,
                address,
                value,
                ..
            } => (guard, vec![(address, None), (value, None)]),
        };
        let mut add = |read, path: &[Expr]| {
            reads.push(Reached {
                read,
                path: path.to_vec(),
                effect: Some(index),
            });
        };
        // An encoding for which a part of the guard is false does not have this
        // effect, so it does not load the other parts.
        let mut decided = vec![];
        conjuncts(guard, &mut decided);
        decided.retain(|part| !context.reads_state(part));
        reads_in(context, guard, &mut decided, &mut add);
        for (part, condition) in parts {
            let mut path = vec![guard.clone()];
            path.extend(condition.cloned());
            reads_in(context, part, &mut path, &mut add);
        }
    }
    reads
}

/// Calls `found` with each register and memory read in `expr`, and with the
/// conditions for reaching it.
pub(crate) fn reads_in(
    context: &Context,
    expr: &Expr,
    path: &mut Vec<Expr>,
    found: &mut impl FnMut(Read, &[Expr]),
) {
    match expr {
        Expr::Select {
            condition,
            when_true,
            when_false,
        } => {
            reads_in(context, condition, path, found);
            let condition = (**condition).clone();
            for (condition, arm) in [
                (condition.clone(), when_true),
                (negate(condition), when_false),
            ] {
                path.push(condition);
                reads_in(context, arm, path, found);
                path.pop();
            }
            return;
        }
        // An operand is part of the instruction, not of the state.
        Expr::ReadRegister { .. } if !context.reads_state(expr) => {}
        Expr::ReadRegister { register, width } => found(
            Read::Register {
                selector: (**register).clone(),
                width: *width,
            },
            path,
        ),
        Expr::ReadMemory { address, width } => found(
            Read::Memory {
                address: (**address).clone(),
                width: *width,
            },
            path,
        ),
        _ => {}
    }
    expr.visit_children(|child| reads_in(context, child, path, found));
}

/// `value + distance` in 32 bits.
pub fn offset(value: Expr, distance: i64) -> Expr {
    match distance {
        0 => value,
        _ => add(value, constant(distance as u32 as u128, 32)),
    }
}

/// Value of a register after `writes`, which have a guard, a register number and
/// a value each. The last one counts. Without any, that is `old`.
pub(crate) fn written_value<'e>(
    writes: impl IntoIterator<Item = (&'e Expr, &'e Expr, &'e Expr)>,
    register: &Expr,
    width: u16,
    old: Expr,
) -> Expr {
    writes
        .into_iter()
        .fold(old, |old, (guard, written, value)| {
            if value.expr_width() != Some(width) {
                return old;
            }
            let here = both(guard.clone(), same_number(written, register));
            choose(here, value.clone(), old)
        })
}

/// A `Select`, unless the condition is known.
pub fn choose(condition: Expr, when_true: Expr, when_false: Expr) -> Expr {
    match constant_value(&condition) {
        Some(BitWord { value: 0, .. }) => when_false,
        Some(_) => when_true,
        None => select(condition, when_true, when_false),
    }
}

/// Whether the only memory write in `effects` is this one.
fn writes_memory(effects: &[Effect], address: &Expr, value: &Expr, width: u16) -> Expr {
    let mut writes = effects.iter().filter(|effect| effect.is_memory());
    match (writes.next(), writes.next()) {
        (
            Some(Effect::WriteMemory {
                guard,
                address: other_address,
                value: other_value,
                width: other_width,
            }),
            None,
        ) if *other_width == width => all([
            guard.clone(),
            equal(address.clone(), other_address.clone()),
            equal(value.clone(), other_value.clone()),
        ]),
        _ => never(),
    }
}

/// The part of an encoding that holds an operand, in the order of its fields.
fn pattern(syntax: &ResolvedForm, encoding: &BitPattern, index: usize) -> BitPattern {
    let last = encoding.len() - 1;
    let bits = syntax.operands[index].bits.iter().rev();
    BitPattern::new(bits.map(|bit| encoding.bits[last - bit]).collect())
}

/// Bits that a pattern requires, as a mask, and their values.
fn required(pattern: &BitPattern) -> (u64, u64) {
    pattern.bits.iter().fold((0, 0), |(mask, value), bit| {
        let is_high = *bit == Bit::High;
        (
            mask << 1 | u64::from(bit.is_concrete()),
            value << 1 | u64::from(is_high),
        )
    })
}

/// Raw values of an operand that some encoding has. Checking each operand on
/// its own can only allow more than [`encodable`], for example two equal
/// registers of `syntax.distinct`.
fn allowed(context: &Context, syntax: &ResolvedForm, index: usize) -> Expr {
    let width = syntax.operands[index].bits.len();
    matches_any(&context.operand(index, width), &patterns(syntax, index))
}

/// Patterns of the raw values of an operand that some encoding has.
fn patterns(syntax: &ResolvedForm, index: usize) -> HashSet<BitPattern> {
    let encodings = syntax.incomplete_patterns().iter();
    encodings.map(|e| pattern(syntax, e, index)).collect()
}

/// Whether some encoding has a raw value of an operand, whatever the others are.
pub(crate) fn is_allowed(syntax: &ResolvedForm, index: usize) -> impl Fn(u64) -> bool + use<> {
    let patterns = patterns(syntax, index);
    let required: Vec<_> = patterns.iter().map(required).collect();
    move |raw| required.iter().any(|(mask, value)| raw & mask == *value)
}

/// Whether an operand always has the same value, such as the number of a plain
/// no-operation.
pub(crate) fn has_one_value(syntax: &ResolvedForm, index: usize) -> bool {
    let patterns = patterns(syntax, index);
    patterns.len() == 1 && patterns.iter().all(|p| p.bits.iter().all(Bit::is_concrete))
}

/// Whether the form has an encoding with these raw operands together, for some
/// choice of those that are not given.
///
/// This says what [`ResolvedForm::is_encoding`] says of a word, but unknown
/// operands need an expression. So it uses the patterns and adds what they lack.
pub fn encodable(syntax: &ResolvedForm, raw: &[Option<Expr>]) -> Expr {
    matches_form(syntax, syntax.incomplete_patterns(), raw)
}

/// [`encodable`], but the linker has filled the operands in `linked`. It changes
/// only bits. So they can also have a value that the form leaves out because
/// the assembler writes it in another way, if the ISA has the same instruction
/// with it. For example, LLVM never writes Lanai's `or` with a high half of 0,
/// but the linker can put this 0 there.
pub(crate) fn encodable_after_linking(
    context: &Context,
    syntax: &ResolvedForm,
    raw: &[Expr],
    linked: &[usize],
) -> Expr {
    let mut patterns = syntax.incomplete_patterns().to_vec();
    for &index in linked {
        for value in left_out(context, syntax, index) {
            let others = patterns.iter().cloned();
            let others = others.map(|pattern| with_operand(syntax, pattern, index, value));
            let others: Vec<_> = others.collect();
            patterns.extend(others);
        }
    }
    let raw: Vec<_> = raw.iter().cloned().map(Some).collect();
    matches_form(syntax, &patterns, &raw)
}

/// Raw values of an operand that the ISA allows and the form does not. Only those
/// are found that are one value for the whole operand.
///
/// The ISA's conditions are about one field each, or say that two registers differ,
/// which [`matches_form`] adds. So one instruction with the value shows that it is
/// allowed with everything else that the form allows.
fn left_out(context: &Context, syntax: &ResolvedForm, index: usize) -> Vec<u64> {
    let fields = &syntax.operands[index].operand.fields;
    let except = syntax.form.except.iter();
    let values = except.filter(|(field, value)| {
        fields[..] == [field.clone()] && value.bits.iter().all(Bit::is_concrete)
    });
    let values = values.map(|(_, value)| value.to_int() as u64);
    let is_allowed = |value: &u64| {
        let samples = samples(context, syntax, &vec![None; syntax.operands.len()]);
        samples.into_iter().any(|mut sample| {
            let raw = &mut sample.operands[index];
            *raw = BitWord::new((*value).into(), raw.width);
            let bits = word_to_bits(word(syntax, &sample).into(), syntax.pattern.len());
            let found = context.machine.isa.decode(&bits);
            found.is_some_and(|found| {
                found.name == syntax.instruction.name && found.form == *syntax.encoding
            })
        })
    };
    values.filter(is_allowed).collect()
}

/// The pattern with one value for an operand.
fn with_operand(
    syntax: &ResolvedForm,
    mut encoding: BitPattern,
    index: usize,
    value: u64,
) -> BitPattern {
    let last = encoding.len() - 1;
    for (place, bit) in syntax.operands[index].bits.iter().enumerate() {
        encoding.bits[last - bit] = match value >> place & 1 {
            0 => Bit::Low,
            _ => Bit::High,
        };
    }
    encoding
}

/// [`encodable`], if `patterns` are the incomplete ones of the form.
fn matches_form(syntax: &ResolvedForm, patterns: &[BitPattern], raw: &[Option<Expr>]) -> Expr {
    let chosen: Vec<_> = raw
        .iter()
        .map(|raw| raw.as_ref().and_then(chosen))
        .collect();
    let encodings = patterns.iter();
    let encodings: Vec<_> = encodings.filter(|e| fits(syntax, e, &chosen)).collect();
    if encodings.is_empty() {
        return never();
    }
    // The patterns of several operands side by side, as if they were one.
    let together = |operands: &[usize]| -> HashSet<BitPattern> {
        let patterns = encodings.iter().map(|encoding| {
            let bits = operands
                .iter()
                .flat_map(|&i| pattern(syntax, encoding, i).bits);
            BitPattern::new(bits.collect())
        });
        patterns.collect()
    };
    let unknown = raw.iter().zip(&chosen).enumerate();
    let unknown = unknown.filter_map(|(index, (raw, chosen))| match chosen {
        Some(_) => None,
        None => Some((index, raw.as_ref()?)),
    });
    let unknown: BTreeMap<usize, &Expr> = unknown.collect();
    let mut related: Vec<usize> = unknown.keys().copied().collect();
    let mut conditions = vec![];
    // Most operands do not depend on others: each of their patterns occurs with
    // each pattern of the others. Asking about them alone needs far fewer cases.
    for index in related.clone() {
        let others: Vec<_> = related.iter().copied().filter(|i| *i != index).collect();
        let alone = together(&[index]);
        if alone.len() * together(&others).len() == together(&related).len() {
            conditions.push(matches_any(unknown[&index], &alone));
            related = others;
        }
    }
    if !related.is_empty() {
        let whole = concat(related.iter().map(|i| unknown[i].clone()));
        conditions.push(matches_any(&whole, &together(&related)));
    }
    // The patterns also match two equal registers where the ISA forbids them.
    let distinct = syntax.distinct.iter();
    conditions.extend(distinct.filter_map(|&[a, b]| {
        let (a, b) = (raw[a].as_ref()?, raw[b].as_ref()?);
        Some(negate(same_number(a, b)))
    }));
    all(conditions)
}

/// The raw bits of an operand, if they are constant.
pub(crate) fn chosen(raw: &Expr) -> Option<u64> {
    constant_value(raw).map(|raw| raw.value as u64)
}

/// Whether an incomplete pattern has the chosen raw operands.
fn fits(syntax: &ResolvedForm, encoding: &BitPattern, chosen: &[Option<u64>]) -> bool {
    chosen.iter().enumerate().all(|(i, raw)| {
        let (mask, value) = required(&pattern(syntax, encoding, i));
        raw.is_none_or(|raw| raw & mask == value)
    })
}

/// Whether the bits of `raw` match one of the patterns.
fn matches_any(raw: &Expr, patterns: &HashSet<BitPattern>) -> Expr {
    let width = raw.expr_width().expect("an operand has a width").into();
    // Sorted, because how many patterns are left depends on the order, and the
    // solver must always get the same question.
    let mut sorted: Vec<_> = patterns.iter().collect();
    sorted.sort_by_cached_key(|pattern| required(pattern));
    let refused = sorted
        .into_iter()
        .fold(HashSet::from([BitPattern::variable(width)]), |rest, p| {
            rest.iter().flat_map(|r| r.cube_subtract(p)).collect()
        });
    let matches = |patterns: &HashSet<BitPattern>| {
        let patterns: BTreeSet<_> = patterns.iter().map(required).collect();
        any(patterns.into_iter().map(|(mask, value)| {
            let constant = |value: u64| constant(value.into(), width as u16);
            let bits = match mask.count_ones() as usize {
                0 => return bool_const(true),
                all if all == width => raw.clone(),
                _ => and_expr(raw.clone(), constant(mask)),
            };
            equal(bits, constant(value))
        }))
    };
    // The solver is slow with many cases, and often few values are refused.
    if refused.len() <= patterns.len() {
        negate(matches(&refused))
    } else {
        matches(patterns)
    }
}

fn never() -> Expr {
    bool_const(false)
}

/// Encodings of the form with varied operands, always the same ones. Empty if
/// there are none with the chosen values.
fn samples(context: &Context, syntax: &ResolvedForm, chosen: &[Option<u64>]) -> Vec<Sample> {
    let registers = &context.abi.registers;
    let numbers = [registers.stack_pointer, context.machine.isa.pc]
        .into_iter()
        .chain(registers.constants.iter().map(|(r, _)| *r))
        .map(|r| u64::from(r.identifier));
    let numbers = Vec::from_iter(numbers);
    let encodings = syntax.incomplete_patterns().iter();
    let encodings: Vec<_> = encodings.filter(|e| fits(syntax, e, chosen)).collect();
    if encodings.is_empty() {
        return vec![];
    }
    // Few choices have equal operands where the ISA forbids it, so this finds
    // enough others.
    // Every sample fits a pattern, so only such an operand can make it invalid.
    // This is called very often, so skip the slow check for all other forms.
    let is_encoding =
        |sample: &Sample| syntax.distinct.is_empty() || syntax.is_encoding(word(syntax, sample));
    let seeds = match syntax.distinct.is_empty() {
        true => 0..SAMPLES,
        false => 0..64 * SAMPLES,
    };
    seeds
        .map(|seed| {
            let choice = mix(seed, 0);
            let encoding = encodings[choice as usize % encodings.len()];
            let mut previous = 0;
            let operands = (0..syntax.operands.len()).map(|i| {
                let random = mix(choice, i as u64);
                let wanted = match random >> 61 {
                    0 => 0,
                    1 => u64::MAX,
                    2 => previous,
                    3 => numbers[random as usize % numbers.len()],
                    _ => random,
                };
                let (mask, value) = required(&pattern(syntax, encoding, i));
                let raw = chosen[i].unwrap_or(wanted & !mask | value);
                let width = syntax.operands[i].bits.len();
                let word = BitWord::new(raw.into(), width as u16);
                previous = word.value as u64;
                word
            });
            Sample {
                seed,
                operands: operands.collect(),
            }
        })
        .filter(is_encoding)
        .take(SAMPLES as usize)
        .collect()
}

/// The word that a sample's operands encode.
fn word(syntax: &ResolvedForm, sample: &Sample) -> u64 {
    let fixed = BitPattern::new(
        syntax
            .pattern
            .bits
            .iter()
            .map(|&bit| match bit {
                Bit::High => Bit::High,
                _ => Bit::Low,
            })
            .collect(),
    );
    let operands = syntax.operands.iter().zip(&sample.operands);
    operands.fold(fixed.to_int() as u64, |word, (operand, raw)| {
        word | operand.insert(raw.value as u64)
    })
}

fn decoded(syntax: &ResolvedForm, sample: &Sample) -> DecodedInstruction {
    let word = word(syntax, sample);
    DecodeMatch {
        instruction: syntax.instruction,
        form: syntax.encoding,
    }
    .decode(&word_to_bits(word.into(), syntax.pattern.len()))
}

fn prepared(
    context: &Context,
    syntax: &ResolvedForm,
    sample: &Sample,
) -> Result<PreparedInstruction, String> {
    PreparedInstruction::for_machine(&decoded(syntax, sample), context.machine)
        .map_err(|error| error.to_string())
}

/// What the fields of [`Form`] with these names have.
pub(crate) struct Resolved {
    pub effects: Vec<Effect>,
    pub undefined: Vec<Undefined>,
    pub samples: Vec<Sample>,
}

/// A form with some raw operand values chosen. `None` if the ISA does not allow
/// them together.
pub(crate) fn resolve(
    context: &Context,
    syntax: &ResolvedForm,
    chosen: &[Option<u64>],
) -> Result<Option<Resolved>, String> {
    let samples = samples(context, syntax, chosen);
    if samples.is_empty() {
        return Ok(None);
    }
    let mut resolver = Resolver::new(context, syntax, chosen);
    let mut effects = vec![];
    for effect in &syntax.instruction.effects {
        effects.extend(resolver.effect(effect)?);
    }
    let mut undefined = vec![];
    for case in &syntax.encoding.undefined {
        let condition = resolver.resolve(&case.condition)?;
        if !is_bool(&condition, false) {
            undefined.push(Undefined {
                condition,
                reason: case.reason.clone(),
            });
        }
    }
    Ok(Some(Resolved {
        effects,
        undefined,
        samples,
    }))
}

pub(crate) struct Resolver<'a> {
    context: &'a Context<'a>,
    syntax: &'a ResolvedForm<'a>,
    chosen: &'a [Option<u64>],
    /// Conditions of the enclosing `Select` arms.
    known: Vec<Expr>,
    /// Derived values being resolved, to find one that uses itself.
    active: Vec<ValueName>,
}

impl<'a> Resolver<'a> {
    pub fn new(
        context: &'a Context<'a>,
        syntax: &'a ResolvedForm<'a>,
        chosen: &'a [Option<u64>],
    ) -> Self {
        Self {
            context,
            syntax,
            chosen,
            known: vec![],
            active: vec![],
        }
    }

    fn effect(&mut self, effect: &Effect) -> Result<Option<Effect>, String> {
        let (Effect::WriteRegister { guard, .. } | Effect::WriteMemory { guard, .. }) = effect;
        let guard = self.resolve(guard)?;
        // The evaluator drops an effect if any part of its guard is false in this
        // encoding. `fold` can keep such a guard, because it never drops a load.
        let mut parts = vec![];
        conjuncts(&guard, &mut parts);
        if parts.iter().any(|part| is_bool(part, false)) {
            return Ok(None);
        }
        Ok(Some(match effect {
            Effect::WriteRegister {
                register, value, ..
            } => Effect::WriteRegister {
                guard,
                register: self.resolve(register)?,
                value: value.try_map(|part| self.resolve(part))?,
            },
            Effect::WriteMemory {
                address,
                value,
                width,
                ..
            } => Effect::WriteMemory {
                guard,
                address: self.resolve(address)?,
                value: self.resolve(value)?,
                width: *width,
            },
        }))
    }

    /// Replaces fields and derived values, and folds what becomes constant.
    pub fn resolve(&mut self, expr: &Expr) -> Result<Expr, String> {
        match expr {
            Expr::Operand(
                OperandRef::ImmediateField(name)
                | OperandRef::RegisterField(RegisterRef::FromField(name)),
            ) => self.field(name),
            Expr::Operand(OperandRef::RegisterField(RegisterRef::Fixed {
                register,
                identifier_width,
            })) => Ok(constant(register.0.into(), *identifier_width)),
            Expr::DerivedValue(name) => {
                if self.active.contains(name) {
                    return Err(format!("derived value {} refers to itself", name.0));
                }
                let mut values = self.syntax.encoding.derived_values.iter();
                let derived = values
                    .find(|v| v.name == *name)
                    .ok_or_else(|| format!("no derived value {}", name.0))?;
                self.active.push(name.clone());
                let value = self.resolve(&derived.value);
                self.active.pop();
                value
            }
            Expr::Select {
                condition,
                when_true,
                when_false,
            } => {
                let condition = self.resolve(condition)?;
                let opposite = negate(condition.clone());
                let taken = match constant_value(&condition) {
                    Some(value) => Some(value.value == 1),
                    None if self.known.contains(&condition) => Some(true),
                    None if self.known.contains(&opposite) => Some(false),
                    None => None,
                };
                match taken {
                    Some(true) => self.resolve(when_true),
                    Some(false) => self.resolve(when_false),
                    None => {
                        let when_true = self.resolve_under(condition.clone(), when_true)?;
                        let when_false = self.resolve_under(opposite, when_false)?;
                        Ok(select(condition, when_true, when_false))
                    }
                }
            }
            Expr::ReadRegister { register, width } => {
                let selector = self.resolve(register)?;
                let possible = |named: &Expr| !self.known.contains(&negate(named.clone()));
                Ok(self.context.read_if(selector, *width, possible))
            }
            _ => {
                let mut error = None;
                let resolved = expr.clone().map_children(|child| {
                    self.resolve(&child).unwrap_or_else(|e| {
                        error.get_or_insert(e);
                        child
                    })
                });
                match error {
                    Some(error) => Err(error),
                    None => fold(resolved),
                }
            }
        }
    }

    fn resolve_under(&mut self, condition: Expr, arm: &Expr) -> Result<Expr, String> {
        self.known.push(condition);
        let arm = self.resolve(arm);
        self.known.pop();
        arm
    }

    fn field(&self, name: &str) -> Result<Expr, String> {
        let mut start = 0;
        let mut found = None;
        for field in &self.syntax.encoding.fields {
            if field.name.as_deref() == Some(name) {
                found = Some(start..start + field.width());
                break;
            }
            start += field.width();
        }
        let range = found.ok_or_else(|| format!("no field {name}"))?;
        let width = range.len() as u16;
        for (index, operand) in self.syntax.operands.iter().enumerate() {
            let fields = &operand.operand.fields;
            if !fields.iter().any(|f| f == name) {
                continue;
            }
            // The lowest bit of the field, as a bit of the instruction.
            let lowest = self.syntax.pattern.len() - range.end;
            let position = operand.bits.iter().position(|&bit| bit == lowest);
            let low = position.expect("an operand has all bits of its fields") as u16;
            let whole = operand.bits.len();
            return Ok(match self.chosen[index] {
                Some(raw) => constant(u128::from(raw >> low) & ((1 << width) - 1), width),
                None if usize::from(width) == whole => self.context.operand(index, whole),
                None => extract(self.context.operand(index, whole), low + width - 1, low),
            });
        }
        let bits = &self.syntax.pattern.bits[range];
        if !bits.iter().all(Bit::is_concrete) {
            return Err(format!("field {name} is neither fixed nor in an operand"));
        }
        Ok(constant(BitPattern::new(bits.to_vec()).to_int(), width))
    }
}

/// Evaluates an operator with constant operands, drops neutral conditions, and
/// drops comparisons of one bit with a constant. Equal conditions then look
/// the same, and most claims need no solver.
///
/// Never drops a load. The evaluator makes it even if the result does not
/// depend on it.
pub(crate) fn fold(expr: Expr) -> Result<Expr, String> {
    let mut constant_children = true;
    expr.visit_children(|child| constant_children &= matches!(child, Expr::Const { .. }));
    if constant_children && !matches!(expr, Expr::ReadMemory { .. }) {
        let value = evaluate(&expr, &MachineState::default()).map_err(|e| e.to_string())?;
        return Ok(constant(value.value, value.width));
    }
    Ok(match expr {
        Expr::And(a, b) if a.expr_width() == Some(1) && !hides_a_load(&a, &b, false) => {
            both(*a, *b)
        }
        Expr::Or(a, b) if a.expr_width() == Some(1) && !hides_a_load(&a, &b, true) => {
            either(*a, *b)
        }
        Expr::Not(a) if a.expr_width() == Some(1) => negate(*a),
        Expr::Equal(a, b) if a.expr_width() == Some(1) => {
            match (constant_value(&a), constant_value(&b)) {
                (Some(value), _) => is_bit(*b, value),
                (_, Some(value)) => is_bit(*a, value),
                _ => equal(*a, *b),
            }
        }
        Expr::Add(a, b) => match constant_value(&b) {
            Some(BitWord { value: 0, .. }) => *a,
            _ => Expr::Add(a, b),
        },
        expr => expr,
    })
}

/// Whether one side decides the result by having this value, and the other side
/// loads.
fn hides_a_load(a: &Expr, b: &Expr, deciding: bool) -> bool {
    let loads = |expr| {
        let mut found = false;
        visit(expr, &mut |part| {
            found |= matches!(part, Expr::ReadMemory { .. })
        });
        found
    };
    is_bool(a, deciding) && loads(b) || is_bool(b, deciding) && loads(a)
}

fn is_bit(expr: Expr, value: BitWord) -> Expr {
    match value.value {
        0 => negate(expr),
        _ => expr,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TargetModel;
    use isa_spec::instruction_semantics::{read_memory, register_field};

    /// Random encodings of three operands with two free bits each, which often
    /// depend on each other. The answer must agree with looking at every
    /// encoding, for all values and whichever operands are constant.
    #[test]
    fn encodable_agrees_with_the_list_of_encodings() {
        const BITS: usize = 2;
        let (machine, abi) = (isa_riscv::machine(), isa_riscv::abi::ilp32());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let context = Context::new(&machine, &abi, model.question_limit);
        let mut forms = model.syntax.forms.iter();
        let add = forms.find(|form| form.form.name == "ADD").unwrap();
        let word = |bits: &[Bit]| {
            let ones = bits.iter().map(|bit| u64::from(*bit == Bit::High));
            ones.fold(0, |word, bit| word << 1 | bit)
        };
        let mut answers = [0; 2];
        for seed in 0..300 {
            let mut form = add.clone();
            let encoding = |number: u64| {
                let mut pattern = form.pattern.clone();
                let last = pattern.len() - 1;
                let bits = form.operands.iter().flat_map(|o| o.bits.iter().enumerate());
                for (place, (index, bit)) in bits.enumerate() {
                    pattern.bits[last - bit] = match mix(seed, number * 100 + place as u64) >> 62 {
                        _ if index >= BITS => Bit::Low,
                        0 => Bit::Low,
                        1 => Bit::High,
                        _ => continue,
                    };
                }
                pattern
            };
            let patterns: Vec<_> = (0..1 + seed % 4).map(encoding).collect();
            // Every subset of the pairs.
            let pairs = [[0, 1], [0, 2], [1, 2]].into_iter().enumerate();
            let pairs = pairs.filter(|(i, _)| (seed / 4) >> i & 1 == 1);
            form.distinct = pairs.map(|(_, pair)| pair).collect();
            for constants in 0..8 {
                for values in 0..64 {
                    let values = [0, 1, 2].map(|i| values >> (i * BITS) & 3);
                    let is_constant = |i: usize| constants >> i & 1 == 1;
                    let chosen = [0, 1, 2].map(|i| is_constant(i).then_some(values[i]));
                    let raw = [0, 1, 2].map(|i| match chosen[i] {
                        Some(raw) => constant(raw.into(), 5),
                        None => context.operand(i, 5),
                    });
                    let operands = values.map(|value| BitWord::new(value.into(), 5));
                    let sample = Sample {
                        seed: 0,
                        operands: operands.to_vec(),
                    };
                    let is_encoding = |values: [u64; 3], hidden: Option<usize>| {
                        let operands = form.operands.iter().zip(values);
                        let bits = operands
                            .fold(word(&form.pattern.bits), |bits, (operand, value)| {
                                bits | operand.insert(value)
                            });
                        let bits = BitPattern::new(word_to_bits(bits.into(), 32));
                        let mut pairs = form.distinct.iter();
                        patterns.iter().any(|e| e.covers(&bits))
                            && pairs.all(|&[a, b]| {
                                [Some(a), Some(b)].contains(&hidden) || values[a] != values[b]
                            })
                    };
                    let shown = |hidden: Option<usize>| {
                        let shown = |i| (Some(i) != hidden).then(|| raw[i].clone());
                        let condition = matches_form(&form, &patterns, &[0, 1, 2].map(shown));
                        context.evaluate(&condition, &sample)
                    };
                    let expected = is_encoding(values, None);
                    let answer = shown(None);
                    assert_eq!(answer, Ok(BitWord::bool(expected)), "{chosen:?} {values:?}");
                    answers[usize::from(expected)] += 1;

                    // Some choice of an operand that is not given.
                    let hidden = (seed % 3) as usize;
                    let expected = (0..1 << BITS).any(|value| {
                        let mut values = values;
                        values[hidden] = value;
                        is_encoding(values, Some(hidden))
                    });
                    let answer = shown(Some(hidden));
                    assert_eq!(answer, Ok(BitWord::bool(expected)), "{chosen:?} {values:?}");
                }
            }
        }
        assert!(answers.iter().all(|count| *count > 1000), "{answers:?}");
    }

    /// Two runs of the same instruction leave different values.
    #[test]
    fn an_unknown_value_is_equal_to_nothing() {
        let (machine, abi) = (isa_riscv::machine(), isa_riscv::abi::ilp32());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let context = Context::new(&machine, &abi, model.question_limit);
        let mut forms = model.syntax.forms.iter();
        let add = forms.find(|form| form.form.name == "ADD").unwrap();
        let form = Form::new(&context, add).unwrap();
        let x5 = || constant(5, 5);
        let read = |number| read_register(constant(number, 5), 32);
        let is_known = || equal(read(6), constant(0, 32));
        let known = [Effect::write_register(x5(), read(7))];
        let always = bool_const(true);
        let maybe = [Effect::write_register_known_if(
            always.clone(),
            is_known(),
            x5(),
            read(7),
        )];
        let never = [Effect::WriteRegister {
            guard: always,
            register: x5(),
            value: RegisterValue::unknown(32),
        }];
        // The register keeps its value, which is known.
        let nothing = [];
        let all: [&[Effect]; 4] = [&known, &maybe, &never, &nothing];
        for (i, ours) in all.iter().enumerate() {
            for (j, theirs) in all.iter().enumerate() {
                let ask = |premises: &[Expr]| form.equivalent(ours, premises, theirs);
                let is_same = i == j && ![1, 2].contains(&i);
                assert_eq!(ask(&[]), Ok(is_same), "{i} {j}");
                // The condition says that it is known.
                let is_same = is_same || (i < 2 && j < 2);
                assert_eq!(ask(&[is_known()]), Ok(is_same), "{i} {j}");
            }
        }
    }

    /// The evaluator does not have such an effect at all, also if another part of
    /// the guard loads.
    #[test]
    fn an_encoding_can_rule_out_an_effect() {
        let (machine, abi) = (isa_riscv::machine(), isa_riscv::abi::ilp32());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let context = Context::new(&machine, &abi, model.question_limit);
        let mut forms = model.syntax.forms.iter();
        let mut add = forms.find(|form| form.form.name == "ADD").unwrap().clone();
        let is_odd = equal(extract(register_field("rs1"), 0, 0), constant(1, 1));
        let loads = equal(read_memory(constant(0, 32), 32), constant(0, 32));
        let mut instruction = add.instruction.clone();
        instruction.effects = vec![Effect::WriteRegister {
            guard: and_expr(is_odd, loads),
            register: register_field("rd"),
            value: constant(1, 32).into(),
        }];
        add.instruction = &instruction;
        let rs1 = add.form.operands.iter().position(|o| o.fields == ["rs1"]);
        for (raw, count) in [(Some(2), 0), (Some(3), 1), (None, 1)] {
            let mut chosen = [None; 3];
            chosen[rs1.unwrap()] = raw;
            let effects = resolve(&context, &add, &chosen).unwrap().unwrap().effects;
            assert_eq!(effects.len(), count, "{raw:?}");
        }
    }
}
