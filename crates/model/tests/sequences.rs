//! Runs random sequences of instructions, and compares each run with what the
//! expressions for the sequence say about it.
mod common;

use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    thread,
    time::Duration,
};

use common::{Checker, TestState, decoded, form_index, toys::*};
use isa_abi::Abi;
use isa_spec::{
    claim::{Answer, Claim, Defined},
    evaluator::{EvalError, Fault, PreparedInstruction, ReadState, evaluate_with_endianness},
    instruction_semantics::*,
    isa_specification::{ArchitecturalRegister, DecodedInstruction},
    machine::{Endianness, Machine},
    semantic_matching::BitWord,
    syntax::OperandKind,
};
use model::{
    TargetModel, Write,
    sequence::{RequirementKind, Semantics, Sequence},
};
use rand::{RngExt, SeedableRng, rngs::StdRng, seq::IndexedRandom};

const THREADS: usize = 4;
const LIMIT: Duration = Duration::from_secs(20);
/// Numbers of the unknown values that are not operands.
const REGISTER: u16 = 1000;
const ADDRESS: u16 = 1001;

/// A state before a sequence, and the caller's unknown values.
struct Before<'s, 'm> {
    state: &'s TestState<'m>,
    pc: BitWord,
    own_address: u32,
    unknown: BTreeMap<(u16, u128), BitWord>,
}

impl ReadState for Before<'_, '_> {
    fn read_register(&self, selector: BitWord) -> Result<BitWord, Fault> {
        // Between instructions, the PC is an address without an offset.
        if selector == self.pc {
            return Ok(BitWord::new(self.own_address.into(), 32));
        }
        match self.unknown.get(&(selector.width, selector.value)) {
            Some(value) => Ok(*value),
            None => self.state.read_register(selector),
        }
    }

    fn register_width(&self, selector: BitWord) -> Result<u16, Fault> {
        self.read_register(selector).map(|value| value.width)
    }

    fn read_byte(&self, address: u128) -> Result<u8, Fault> {
        Ok(self.state.byte(address as u32))
    }

    fn check_store(&self, _address: u128) -> Result<(), Fault> {
        Ok(())
    }
}

impl Before<'_, '_> {
    fn set(&mut self, unknown: &Expr, value: u128) {
        let Expr::ReadRegister { register, width } = unknown else {
            panic!("{unknown:?} is not an unknown value");
        };
        let selector = known(register);
        let key = (selector.width, selector.value);
        self.unknown.insert(key, BitWord::new(value, *width));
    }
}

fn known(selector: &Expr) -> BitWord {
    match selector {
        Expr::Const { value, width } => BitWord::new(*value, *width),
        _ => panic!("{selector:?} is not a constant"),
    }
}

fn number(register: ArchitecturalRegister) -> Expr {
    constant(register.identifier.into(), register.identifier_width.into())
}

/// How often each interesting case came up.
#[derive(Debug, Default)]
struct Seen {
    finished: usize,
    /// A register operand that names the same register as an earlier one.
    same_register: usize,
    /// Loads of bytes that the sequence has stored: all of them, or only some.
    loads_after_stores: usize,
    partly_after_stores: usize,
    /// Accesses that wrap around to address 0.
    wrapped: usize,
    broken: HashSet<RequirementKind>,
}

impl Seen {
    fn add(&mut self, other: Self) {
        self.finished += other.finished;
        self.same_register += other.same_register;
        self.loads_after_stores += other.loads_after_stores;
        self.partly_after_stores += other.partly_after_stores;
        self.wrapped += other.wrapped;
        self.broken.extend(other.broken);
    }
}

struct Tester<'m> {
    model: &'m TargetModel<'m>,
    semantics: &'m Semantics<'m>,
    checker: Checker<'m>,
    rng: StdRng,
    seen: Seen,
}

/// An instruction with the raw bits of its operands.
#[derive(Clone, Debug)]
struct Step {
    form: usize,
    raw: Vec<u64>,
}

impl<'m> Tester<'m> {
    fn new(model: &'m TargetModel<'m>, semantics: &'m Semantics<'m>, seed: u64) -> Self {
        Self {
            model,
            semantics,
            checker: Checker::new(model),
            rng: StdRng::seed_from_u64(seed),
            seen: Seen::default(),
        }
    }

    /// The instruction, if these operands encode one.
    fn decoded(&self, step: &Step) -> Option<DecodedInstruction> {
        decoded(&self.model.syntax.forms[step.form], &step.raw)
    }

    /// Random operands, often with registers that are used before. Small numbers
    /// are mostly multiples of `unit`.
    fn step(&mut self, form: usize, pool: &[u64], unit: i64) -> Step {
        let operands = &self.model.syntax.forms[form].operands;
        let valid: Vec<u64> = {
            let values = self.checker.operands(form);
            let raw = operands.iter().zip(values);
            raw.map(|(operand, value)| operand.encode(value).unwrap())
                .collect()
        };
        let is_wrong = self.rng.random_ratio(1, 30);
        for _ in 0..10 {
            let mut step = Step {
                form,
                raw: valid.clone(),
            };
            for (operand, raw) in operands.iter().zip(&mut step.raw) {
                let mask = (1 << operand.bits.len()) - 1;
                let number = match operand.operand.kind {
                    _ if is_wrong => self.rng.random(),
                    _ if self.rng.random_ratio(1, 4) => continue,
                    OperandKind::Register => *pool.choose(&mut self.rng).unwrap(),
                    OperandKind::Immediate { .. } | OperandKind::SignMagnitude => {
                        // Small distances, so that addresses overlap.
                        (self.rng.random_range(-3..=3) * unit) as u64
                    }
                    _ => continue,
                };
                *raw = number & mask;
            }
            if is_wrong || self.decoded(&step).is_some() {
                return step;
            }
        }
        Step { form, raw: valid }
    }

    /// A state in which many addresses are close to each other or to 0, with
    /// distances that are multiples of `unit`.
    fn state(&mut self, unit: i64) -> TestState<'m> {
        let mut state = TestState::new(self.model.machine, &mut self.rng);
        let base = [0, 0xffff_fffc, self.rng.random::<u32>() & !3];
        let base = *base.choose(&mut self.rng).unwrap();
        let isa = &self.model.machine.isa;
        for &register in &isa.registers {
            if let Some(value) = self.model.abi.registers.constant(register) {
                state.set(register, value);
            } else if register.width == 1 {
                state.set(register, self.rng.random_range(0..2));
            } else if register != isa.pc && self.rng.random_ratio(4, 5) {
                let distance = self.rng.random_range(-2..=2) * unit;
                state.set(register, base.wrapping_add(distance as u32));
            }
        }
        state
    }

    /// Runs a random sequence that contains `form`.
    fn check(&mut self, form: usize, others: &[usize]) {
        let length = self.rng.random_range(1..=5);
        let position = self.rng.random_range(0..length);
        let pool: [u64; 3] = self.rng.random();
        let unit = *[1, 4, 4].choose(&mut self.rng).unwrap();
        let steps = (0..length).map(|index| {
            let other = others.choose(&mut self.rng);
            let form = if index == position {
                &form
            } else {
                other.unwrap_or(&form)
            };
            self.step(*form, &pool, unit)
        });
        let steps: Vec<_> = steps.collect();
        let state = self.state(unit);
        self.compare(&steps, state);
    }

    fn compare(&mut self, steps: &[Step], state: TestState<'m>) {
        let machine = self.model.machine;
        let names = steps.iter().map(|step| {
            let name = &self.model.syntax.forms[step.form].form.name;
            format!("{name} {:x?}", step.raw)
        });
        let text = names.collect::<Vec<_>>().join("; ");
        let pc = BitWord::new(
            machine.isa.pc.identifier.into(),
            machine.isa.pc.identifier_width.into(),
        );
        let mut before = Before {
            state: &state,
            pc,
            own_address: state.own_address(),
            unknown: BTreeMap::new(),
        };
        let semantics = self.semantics;
        let mut sequence = semantics.sequence();

        // Some operands are constants. The others are unknown, and equal ones
        // sometimes share an unknown value.
        let mut unknown: Vec<(u64, u16, Expr)> = vec![];
        let mut registers = BTreeSet::new();
        for step in steps {
            let form = &self.model.syntax.forms[step.form];
            let mut operands = vec![];
            for (operand, &raw) in form.operands.iter().zip(&step.raw) {
                let width = operand.bits.len() as u16;
                if operand.operand.kind == OperandKind::Register && !registers.insert(raw) {
                    self.seen.same_register += 1;
                }
                let known = unknown.iter().find(|(r, w, _)| (*r, *w) == (raw, width));
                operands.push(match (self.rng.random_range(0..4), known) {
                    (0 | 1, _) => constant(raw.into(), width),
                    (2, Some((_, _, value))) => value.clone(),
                    _ => {
                        let value = semantics.unknown(unknown.len() as u16, width);
                        before.set(&value, raw.into());
                        unknown.push((raw, width, value.clone()));
                        value
                    }
                });
            }
            if let Err(error) = sequence.push(step.form, &operands) {
                // Only constants can be refused at once.
                assert!(self.decoded(step).is_none(), "{text}: {error}");
                return;
            }
        }
        let register = semantics.unknown(
            REGISTER,
            u16::from(machine.isa.sp.register.identifier_width),
        );
        let address = semantics.unknown(ADDRESS, 32);
        let isa = &machine.isa;
        let finals: Vec<_> = isa
            .registers
            .iter()
            .chain([&isa.pc])
            .map(|r| (*r, sequence.register(&number(*r), r.width.into()).unwrap()))
            .collect();
        let selected = sequence.register(&register, 32).unwrap();
        let [byte, word] = [1, 4].map(|bytes| sequence.memory(&address, bytes).unwrap());
        before.set(&register, isa.sp.register.identifier.into());
        before.set(&address, 0);

        let Some(after) = self.run(steps, &sequence, &before, &text) else {
            return;
        };
        self.seen.finished += 1;
        let order = machine.data_endianness;
        let values = |before: &Before, exprs: &[&Expr]| -> Vec<u32> {
            let defined = Defined::new(before, sequence.definitions(), order).unwrap();
            let value = |expr: &&Expr| evaluate_with_endianness(expr, &defined, order).unwrap();
            exprs.iter().map(|expr| value(expr).value as u32).collect()
        };
        let exprs: Vec<_> = finals.iter().map(|(_, expr)| expr).collect();
        for ((register, _), actual) in finals.iter().zip(values(&before, &exprs)) {
            let expected = match *register == isa.pc {
                true => after.own_address(),
                false => after.get(*register),
            };
            assert_eq!(actual, expected, "{text}: {register:?}");
        }
        // A register that only the state of the claim names.
        let width = isa.sp.register.identifier_width;
        let alike = isa.registers.iter();
        let alike = alike.filter(|r| (r.identifier_width, r.width) == (width, 32) && **r != isa.pc);
        let named = *alike.collect::<Vec<_>>().choose(&mut self.rng).unwrap();
        before.set(&register, named.identifier.into());
        assert_eq!(
            values(&before, &[&selected]),
            [after.get(*named)],
            "{text}: {named:?}"
        );
        // Every byte that changed, and those around it.
        let near = after
            .stored()
            .keys()
            .flat_map(|a| [-3, -1, 0, 1].map(|d| a.wrapping_add_signed(d)));
        let near: BTreeSet<u32> = near.chain([self.rng.random()]).collect();
        for start in near {
            before.set(&address, start.into());
            let expected = [after.byte(start).into(), after.word(start)];
            assert_eq!(
                values(&before, &[&byte, &word]),
                expected,
                "{text}: {start:#x}"
            );
        }
    }

    /// Runs the instructions in the evaluator, and compares every read, write and
    /// requirement on the way. `None` if the run breaks a requirement.
    fn run(
        &mut self,
        steps: &[Step],
        sequence: &Sequence,
        before: &Before<'_, 'm>,
        text: &str,
    ) -> Option<TestState<'m>> {
        let machine = self.model.machine;
        let order = machine.data_endianness;
        let defined = Defined::new(before, sequence.definitions(), order).unwrap();
        let value = |expr: &Expr| evaluate_with_endianness(expr, &defined, order).unwrap();
        let holds = |instruction, kind| {
            let all = sequence.requirements().iter();
            let mut all = all.filter(|r| (r.instruction, r.kind) == (instruction, kind));
            let holds = all.next().is_none_or(|r| value(&r.holds).value == 1);
            assert!(all.next().is_none(), "{text}: {kind:?} is there twice");
            holds
        };
        let mut state = before.state.clone();
        for (index, step) in steps.iter().enumerate() {
            let decoded = self.decoded(step);
            let is_encodable = holds(index, RequirementKind::Encodable);
            assert_eq!(is_encodable, decoded.is_some(), "{text}: {index}");
            let Some(decoded) = decoded else {
                self.seen.broken.insert(RequirementKind::Encodable);
                return None;
            };
            let prepared = PreparedInstruction::for_machine(&decoded, machine).unwrap();
            state.take_loads();
            let writes = prepared.writes(&state);
            let broken = match &writes {
                Ok(_) => None,
                Err(EvalError::Memory {
                    fault: Fault::Misaligned,
                    ..
                }) => Some(RequirementKind::Aligned),
                Err(
                    EvalError::ConflictingRegisterWrite { .. }
                    | EvalError::ConflictingMemoryWrite { .. },
                ) => Some(RequirementKind::DistinctWrites),
                Err(error) => panic!("{text}: {error}"),
            };
            if let Some(broken) = broken {
                assert!(!holds(index, broken), "{text}: {index} breaks {broken:?}");
                self.seen.broken.insert(broken);
                return None;
            }
            for kind in [RequirementKind::Aligned, RequirementKind::DistinctWrites] {
                assert!(holds(index, kind), "{text}: {index} keeps {kind:?}");
            }

            let writes = writes.unwrap();
            let bytes_at = |address: &Expr, bytes: u16| {
                let start = value(address).value as u32;
                (0..u32::from(bytes)).map(move |i| start.wrapping_add(i))
            };
            let reads = sequence.memory_reads().iter();
            let reads = reads.filter(|r| r.instruction == index && value(&r.condition).value == 1);
            let reads: Vec<Vec<u32>> = reads
                .map(|read| bytes_at(&read.address, read.bytes).collect())
                .collect();
            let all: BTreeSet<_> = reads.iter().flatten().copied().collect();
            assert_eq!(all, state.take_loads(), "{text}: loads of {index}");
            for read in &reads {
                let known = read.iter().filter(|a| state.stored().contains_key(a));
                match known.count() {
                    0 => {}
                    all if all == read.len() => self.seen.loads_after_stores += 1,
                    _ => self.seen.partly_after_stores += 1,
                }
            }
            let registers = sequence.register_writes().iter();
            let registers = registers
                .filter(|w| w.instruction == index && value(&w.condition).value == 1)
                .map(|write| (value(&write.register), value(&write.value)));
            assert_eq!(
                registers.collect::<Vec<_>>(),
                writes.registers(),
                "{text}: {index}"
            );
            let memory = sequence.memory_writes().iter();
            let memory = memory
                .filter(|w| w.instruction == index && value(&w.condition).value == 1)
                .flat_map(|write| {
                    let word = value(&write.value).value;
                    let count = usize::from(write.bytes);
                    let byte = move |i| (word >> (8 * order.byte_position(i, count))) as u8;
                    let addresses = bytes_at(&write.address, write.bytes);
                    addresses
                        .enumerate()
                        .map(move |(i, a)| (u128::from(a), byte(i)))
                });
            let memory: Vec<_> = memory.collect();
            assert_eq!(memory, writes.memory(), "{text}: {index}");
            let accessed = reads
                .into_iter()
                .chain([memory.iter().map(|(a, _)| *a as u32).collect()]);
            for bytes in accessed {
                self.seen.wrapped += usize::from(bytes.contains(&0) && bytes.contains(&u32::MAX));
            }

            let own = state.own_address();
            state.commit(&writes);
            let next = own.wrapping_add(self.model.instructions[step.form].size.into());
            if index + 1 == steps.len() {
                let target = writes.pc().map_or(next, |target| target as u32);
                state.set_own_address(target);
            } else {
                let continues = holds(index, RequirementKind::Continues);
                assert_eq!(continues, writes.pc().is_none(), "{text}: {index}");
                if !continues {
                    self.seen.broken.insert(RequirementKind::Continues);
                    return None;
                }
                state.set_own_address(next);
            }
        }
        Some(state)
    }
}

/// Puts every form in at least `runs` sequences, and requires that the
/// interesting cases came up.
fn check(machine: Machine, abi: Abi, runs: usize) -> Seen {
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let seen = thread::scope(|scope| {
        let model = &model;
        let threads = (0..THREADS).map(|start| scope.spawn(move || check_some(model, start, runs)));
        let threads: Vec<_> = threads.collect();
        let mut seen = Seen::default();
        for thread in threads {
            seen.add(thread.join().unwrap());
        }
        seen
    });
    assert!(seen.finished > 1000, "{seen:?}");
    assert!(seen.same_register > 1000, "{seen:?}");
    let has = |kind| seen.broken.contains(&kind);
    assert!(has(RequirementKind::Continues), "{seen:?}");
    assert_eq!(machine.strict_alignment, has(RequirementKind::Aligned));
    let accesses = model.instructions.iter().flat_map(|form| &form.memory);
    if accesses.clone().any(|access| access.write) {
        assert!(seen.loads_after_stores > 20, "{seen:?}");
        // Aligned accesses of one size are the same or do not overlap.
        let sizes: HashSet<_> = accesses.map(|access| access.bytes).collect();
        let can_overlap = !machine.strict_alignment || sizes.len() > 1;
        assert!(!can_overlap || seen.partly_after_stores > 5, "{seen:?}");
    }
    // One aligned access cannot wrap around.
    assert!(machine.strict_alignment || seen.wrapped > 5, "{seen:?}");
    seen
}

/// Checks the forms that belong to one thread.
fn check_some(model: &TargetModel, start: usize, runs: usize) -> Seen {
    let semantics = Semantics::new(model);
    let mut tester = Tester::new(model, &semantics, start as u64);
    let pc = model.machine.isa.pc;
    let forms = (0..model.syntax.forms.len()).filter(|&f| !model.syntax.forms[f].form.side_effects);
    let forms: Vec<_> = forms.collect();
    // Few sequences are left if any of them can jump.
    let straight = forms.iter().copied().filter(|&form| {
        let facts = &model.instructions[form];
        let mut operands = facts.operands.iter();
        facts.transfer.is_none()
            && !operands.any(|operand| {
                operand.access.write != Write::Never
                    && operand.registers.iter().any(|(_, r)| *r == pc)
            })
    });
    let straight: Vec<_> = straight.collect();
    let accesses = |form: &usize| !model.instructions[*form].memory.is_empty();
    let memory: Vec<_> = straight.iter().copied().filter(accesses).collect();
    for form in forms.iter().skip(start).step_by(THREADS) {
        let runs = if accesses(form) { 5 * runs } else { runs };
        for run in 0..runs {
            let others = match run % 3 {
                0 | 1 if accesses(form) => &memory,
                2 => &forms,
                _ => &straight,
            };
            tester.check(*form, others);
        }
    }
    tester.seen
}

#[test]
fn rv32im() {
    check(isa_riscv::machine(), isa_riscv::abi::ilp32(), 100);
}

#[test]
fn or1k() {
    check(isa_or1k::machine(), isa_or1k::abi::abi(), 100);
}

#[test]
fn lanai() {
    check(isa_lanai::machine(), isa_lanai::abi::abi(), 50);
}

#[test]
fn arm() {
    check(isa_arm::machine(), isa_arm::abi::aapcs32(), 6);
}

#[test]
fn shared_toys() {
    for (machine, abi) in toy_isas::all() {
        check(machine, abi, 200);
    }
}

#[test]
fn toys_with_rare_features() {
    for Target { machine, abi } in [stack16(), slots2()] {
        check(machine, abi, 200);
    }
}

/// `stack16` with one more instruction, which has 20 bits for its fields.
fn with_extra(name: &str, fields: &str, last: &str, effects: Vec<Effect>) -> Target {
    let mut target = stack16();
    let fields = format!("{fields} 0000 0010 {last} 0111");
    target.replace(&[], [toy(name, &fields, effects)]);
    target
}

/// Three stores in one instruction, the second only in some states. Any two can
/// overlap, for which the ISA has no meaning.
#[test]
fn stores_of_one_instruction_can_clash() {
    for order in [Endianness::Little, Endianness::Big] {
        let is_enabled = unsigned_less_than(field("rs"), fixed(SP));
        let half = extract(field("rs"), 15, 0);
        let effects = vec![
            Effect::write_memory(field("ra"), field("rs"), 32),
            Effect::write_memory_if(is_enabled, field("rb"), half, 16),
            Effect::write_memory(field("rc"), extract(field("rs"), 7, 0), 8),
        ];
        let mut target = with_extra("store_three", "%ra:4 %rb:4 %rc:4 0000", "%rs:4", effects);
        target.machine.data_endianness = order;
        let seen = check(target.machine, target.abi, 100);
        assert!(seen.broken.contains(&RequirementKind::DistinctWrites));
    }
}

/// Three destinations in one instruction. Any two can be the same register.
#[test]
fn register_writes_of_one_instruction_can_clash() {
    let effects = vec![
        set("ra", field("rs")),
        set("rb", add(field("rs"), constant(1, 32))),
        Effect::write_register_if(read_flag(C), register_field("rc"), field("ra")),
    ];
    let target = with_extra("set_three", "%ra:4 %rb:4 %rc:4 0000", "%rs:4", effects);
    let seen = check(target.machine, target.abi, 100);
    assert!(seen.broken.contains(&RequirementKind::DistinctWrites));
}

/// A load happens only if the conditions of all arms around it say so.
#[test]
fn loads_in_nested_arms_are_conditional() {
    let load = |name| read_memory(field(name), 32);
    let inner = select(read_flag(C), load("ra"), load("rb"));
    let is_small = unsigned_less_than(field("rc"), fixed(SP));
    let effects = vec![set("rd", select(is_small, inner, field("rc")))];
    let target = with_extra("load_one", "%ra:4 %rb:4 %rc:4 0000", "%rd:4", effects);
    check(target.machine, target.abi, 100);
}

/// The evaluator loads both sides of an `And`, also if an operand is 0 and the
/// result does not depend on the load.
#[test]
fn an_operand_cannot_hide_a_load() {
    let on = || equal(extract(immediate_field("on"), 0, 0), constant(1, 1));
    let load = |name| equal(read_memory(field(name), 32), constant(0, 32));
    let effects = vec![
        set_flag(Z, and_expr(on(), load("ra"))),
        set_flag(C, or_expr(on(), load("rb"))),
        // An encoding without `on` does not have this effect at all.
        Effect::write_register_if(
            and_expr(on(), load("rc")),
            register_field("rd"),
            constant(1, 32),
        ),
    ];
    let mut target = with_extra("probe", "on:4 %ra:4 %rb:4 %rc:4", "%rd:4", effects);
    target.machine.strict_alignment = true;
    let Target { machine, abi } = target;
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let semantics = Semantics::new(&model);
    for (on, loads) in [
        (constant(0, 4), 2),
        (constant(1, 4), 3),
        (semantics.unknown(0, 4), 3),
    ] {
        let mut sequence = semantics.sequence();
        let registers = [1, 2, 3, 4].map(|number| constant(number, 4));
        let operands = [&[on.clone()], &registers[..]].concat();
        push(&model, &mut sequence, "PROBE", &operands);
        assert_eq!(sequence.memory_reads().len(), loads, "{on:?}");
        let kinds: Vec<_> = sequence.requirements().iter().map(|r| r.kind).collect();
        assert_eq!(kinds, [RequirementKind::Aligned], "{on:?}");
    }
    check(machine, abi, 100);
}

/// The flag's number has as many bits as those of the general registers. No
/// operand can name it.
#[test]
fn a_flag_can_be_numbered_like_a_register() {
    let Target { machine, abi } = shared_numbers();
    check(machine, abi, 200);
}

/// Whatever the state before has in them, and also if an instruction names one
/// as its destination.
#[test]
fn hard_wired_registers_keep_their_value() {
    let (machine, abi) = (isa_riscv::machine(), isa_riscv::abi::ilp32());
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let semantics = Semantics::new(&model);
    let mut sequence = semantics.sequence();
    let [written, read] = [0, 1].map(|number| semantics.unknown(number, 5));
    let [zero, other] = [0, 7].map(|number| constant(number, 5));
    push(
        &model,
        &mut sequence,
        "ADD",
        &[written, other.clone(), other],
    );
    let is_zero = |value| equal(value, constant(0, 32));
    let fixed = is_zero(sequence.register(&zero, 32).unwrap());
    assert_eq!(ask(&model, &sequence, &[], &fixed), Answer::AlwaysTrue);
    let unknown = is_zero(sequence.register(&read, 32).unwrap());
    let answer = ask(&model, &sequence, &[equal(read, zero)], &unknown);
    assert_eq!(answer, Answer::AlwaysTrue);
    assert!(is_refuted(&ask(&model, &sequence, &[], &unknown)));
}

/// Adds an instruction by the name of its form, with raw operands.
fn push(model: &TargetModel, sequence: &mut Sequence, name: &str, operands: &[Expr]) {
    sequence.push(form_index(model, name), operands).unwrap();
}

/// Asks whether a claim holds if the sequence meets its requirements.
fn ask(model: &TargetModel, sequence: &Sequence, assumed: &[Expr], conclusion: &Expr) -> Answer {
    let requirements = sequence.requirements().iter().map(|r| r.holds.clone());
    let assumptions: Vec<_> = requirements.chain(assumed.iter().cloned()).collect();
    let claim = Claim {
        definitions: sequence.definitions(),
        assumptions: &assumptions,
        conclusion,
        data_endianness: model.machine.data_endianness,
    };
    claim.check(LIMIT).unwrap()
}

fn is_refuted(answer: &Answer) -> bool {
    matches!(answer, Answer::Counterexample(_))
}

/// A byte of a word that the sequence stores, in both byte orders, for unknown
/// registers that can also be the same.
#[test]
fn a_load_gets_what_a_store_left() {
    let targets = [
        (isa_riscv::machine(), isa_riscv::abi::ilp32(), "LBU", 0),
        (isa_or1k::machine(), isa_or1k::abi::abi(), "LBZ", 24),
    ];
    for (machine, abi, load, low) in targets {
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let semantics = Semantics::new(&model);
        let mut sequence = semantics.sequence();
        let [stored, base, loaded, offset] =
            [(0, 5), (1, 5), (2, 5), (3, 12)].map(|(n, width)| semantics.unknown(n, width));
        let word = sequence.register(&stored, 32).unwrap();
        let zero = |width| constant(0, width);
        // The two ISAs write their operands in different orders.
        let (store, load_operands) = match machine.data_endianness {
            Endianness::Little => (
                [stored.clone(), offset.clone(), base.clone()],
                [loaded.clone(), offset, base.clone()],
            ),
            Endianness::Big => (
                [zero(16), base.clone(), stored.clone()],
                [loaded.clone(), zero(16), base.clone()],
            ),
        };
        push(&model, &mut sequence, "SW", &store);
        push(&model, &mut sequence, load, &load_operands);
        let byte = zero_extend(extract(word, low + 7, low), 32);
        let result = sequence.register(&loaded, 32).unwrap();
        let is_byte = equal(result, byte);
        // Register 0 is hard-wired only in RISC-V.
        let is_zero = equal(loaded, zero(5));
        let right = or_expr(is_zero.clone(), is_byte.clone());
        let answer = ask(&model, &sequence, &[], &right);
        assert_eq!(answer, Answer::AlwaysTrue, "{}", machine.name);
        let always = ask(&model, &sequence, &[], &is_byte) == Answer::AlwaysTrue;
        assert_eq!(always, abi.registers.constants.is_empty());
        assert!(is_refuted(&ask(&model, &sequence, &[], &is_zero)));
    }
}

/// Two words at unknown addresses are the same or do not overlap, but only
/// because the machine requires aligned accesses.
#[test]
fn stores_can_overlap_in_part() {
    for strict in [true, false] {
        let mut machine = isa_riscv::machine();
        machine.strict_alignment = strict;
        let abi = isa_riscv::abi::ilp32();
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let semantics = Semantics::new(&model);
        let mut sequence = semantics.sequence();
        let register = |number| constant(number, 5);
        let none = || constant(0, 12);
        push(
            &model,
            &mut sequence,
            "SW",
            &[register(5), none(), register(6)],
        );
        push(
            &model,
            &mut sequence,
            "SW",
            &[register(7), none(), register(8)],
        );
        push(
            &model,
            &mut sequence,
            "LW",
            &[register(9), none(), register(6)],
        );
        let [first, a, second, b, loaded] =
            [5, 6, 7, 8, 9].map(|number| sequence.register(&register(number), 32).unwrap());
        let is_first = equal(loaded.clone(), first);
        let differ = not_expr(equal(a.clone(), b.clone()));
        let answer = ask(&model, &sequence, &[differ], &is_first);
        assert_eq!(answer == Answer::AlwaysTrue, strict, "{answer:?}");
        let is_second = equal(loaded, second);
        let answer = ask(&model, &sequence, &[equal(a, b)], &is_second);
        assert_eq!(answer, Answer::AlwaysTrue);
    }
}

/// [`Z3EquivalenceManager`](isa_spec::semantic_matching::Z3EquivalenceManager)
/// ignores some stores below the stack pointer.
#[test]
fn stores_to_the_stack_count() {
    let (machine, abi) = (isa_riscv::machine(), isa_riscv::abi::ilp32());
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let semantics = Semantics::new(&model);
    let mut sequence = semantics.sequence();
    let sp = constant(machine.isa.sp.register.identifier.into(), 5);
    let below = constant(0xffc, 12);
    push(
        &model,
        &mut sequence,
        "SW",
        &[constant(5, 5), below, sp.clone()],
    );
    assert_eq!(sequence.memory_writes().len(), 1);
    let address = semantics.unknown(0, 32);
    let before = read_memory(address.clone(), 8);
    let unchanged = equal(sequence.memory(&address, 1).unwrap(), before);
    assert!(is_refuted(&ask(&model, &sequence, &[], &unchanged)));
    // It changes nothing else.
    let start = sub(sequence.register(&sp, 32).unwrap(), constant(4, 32));
    let outside = not_expr(unsigned_less_than(sub(address, start), constant(4, 32)));
    let answer = ask(&model, &sequence, &[outside], &unchanged);
    assert_eq!(answer, Answer::AlwaysTrue);
}

/// Every instruction reads the PC at its own address, plus the offset of the
/// machine.
#[test]
fn the_pc_moves_on() {
    let (machine, abi) = (isa_arm::machine(), isa_arm::abi::aapcs32());
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let semantics = Semantics::new(&model);
    let mut sequence = semantics.sequence();
    let start = sequence.next_address();
    let register = |number| constant(number, 4);
    let source = semantics.unknown(0, 4);
    push(
        &model,
        &mut sequence,
        "MOV_R",
        &[register(0), source.clone()],
    );
    push(
        &model,
        &mut sequence,
        "MOV_R",
        &[register(1), source.clone()],
    );
    let is_pc = equal(source, register(15));
    for (number, distance) in [(0, 8), (1, 12)] {
        let value = sequence.register(&register(number), 32).unwrap();
        let address = equal(value, add(start.clone(), constant(distance, 32)));
        let answer = ask(&model, &sequence, std::slice::from_ref(&is_pc), &address);
        assert_eq!(answer, Answer::AlwaysTrue);
        assert!(is_refuted(&ask(&model, &sequence, &[], &address)));
    }
    let after = equal(sequence.next_address(), add(start, constant(8, 32)));
    assert_eq!(ask(&model, &sequence, &[], &after), Answer::AlwaysTrue);
}

/// Without names, the last value would have 2^100 parts.
#[test]
fn long_sequences_stay_small() {
    let (machine, abi) = (isa_riscv::machine(), isa_riscv::abi::ilp32());
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let semantics = Semantics::new(&model);
    let mut sequence = semantics.sequence();
    let unknown = semantics.unknown(0, 5);
    let register = |number| constant(number, 5);
    for _ in 0..100 {
        let operands = [unknown.clone(), unknown.clone(), unknown.clone()];
        push(&model, &mut sequence, "ADD", &operands);
    }
    // 100 times a multiplication by 2, or register 0.
    let value = sequence.register(&unknown, 32).unwrap();
    let is_zero = equal(value, constant(0, 32));
    assert_eq!(ask(&model, &sequence, &[], &is_zero), Answer::AlwaysTrue);
    // Every store can be the one that the last load reads.
    for number in 1..20 {
        let operands = [register(number), constant(0, 12), register(number + 1)];
        push(&model, &mut sequence, "SW", &operands);
    }
    push(
        &model,
        &mut sequence,
        "LW",
        &[register(31), constant(0, 12), register(20)],
    );
    let [loaded, stored] = [31, 19].map(|number| sequence.register(&register(number), 32).unwrap());
    let same = equal(loaded, stored);
    assert_eq!(ask(&model, &sequence, &[], &same), Answer::AlwaysTrue);
    let size: usize = sequence.definitions().iter().map(|d| parts(&d.value)).sum();
    assert!(size < 100_000, "{size} parts");
}

fn parts(expr: &Expr) -> usize {
    let mut count = 1;
    expr.visit_children(|child| count += parts(child));
    count
}

#[test]
fn a_refused_instruction_changes_nothing() {
    let (machine, abi) = (isa_arm::machine(), isa_arm::abi::aapcs32());
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let semantics = Semantics::new(&model);
    let mut sequence = semantics.sequence();
    let refuse = |form: &model::sequence::Sequence, index: usize, operands: &[Expr], why: &str| {
        let mut sequence = form.clone();
        let error = sequence.push(index, operands).unwrap_err();
        assert!(error.contains(why), "{error}");
        assert!(sequence.definitions().is_empty());
        assert_eq!(sequence.next_address(), form.next_address());
    };
    let forms = &model.syntax.forms;
    let with_effects = forms
        .iter()
        .position(|form| form.form.side_effects)
        .unwrap();
    refuse(&sequence, with_effects, &[], "does not describe");
    let copy = form_index(&model, "MOV_R");
    refuse(&sequence, copy, &[constant(0, 4)], "widths of its fields");
    refuse(
        &sequence,
        copy,
        &[constant(0, 5), constant(0, 4)],
        "widths of its fields",
    );
    // Another form has the PC as its destination.
    refuse(
        &sequence,
        copy,
        &[constant(15, 4), constant(0, 4)],
        "does not allow",
    );
    sequence
        .push(copy, &[constant(0, 4), constant(0, 4)])
        .unwrap();
}

/// Nothing would have written such a register or address, so it would seem to
/// keep its value.
#[test]
fn a_state_with_a_wrong_width_is_an_error() {
    let (machine, abi) = (isa_riscv::machine(), isa_riscv::abi::ilp32());
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let semantics = Semantics::new(&model);
    let mut sequence = semantics.sequence();
    let [a, b, c] = [5, 6, 7].map(|number| constant(number, 5));
    push(&model, &mut sequence, "ADD", &[a.clone(), b.clone(), c]);
    push(
        &model,
        &mut sequence,
        "SW",
        &[a.clone(), constant(0, 12), b],
    );
    for (selector, width) in [
        (a.clone(), 16),
        (a.clone(), 1),
        (constant(5, 8), 32),
        (semantics.unknown(0, 8), 32),
        (semantics.unknown(1, 32), 32),
        (semantics.unknown(2, 5), 16),
    ] {
        let error = sequence.register(&selector, width).unwrap_err();
        assert!(error.contains("names no register"), "{error}");
    }
    for (width, bytes, message) in [
        (8, 1, "32 bits"),
        (16, 1, "32 bits"),
        (64, 1, "32 bits"),
        (32, 0, "0 bits at once"),
        (32, 3, "24 bits at once"),
        (32, 32, "256 bits at once"),
        (32, u16::MAX, "bits at once"),
    ] {
        let address = semantics.unknown(width, width);
        let error = sequence.memory(&address, bytes).unwrap_err();
        assert!(error.contains(message), "{error}");
    }
    let anywhere = semantics.unknown(3, 32);
    let anything = semantics.unknown(4, 5);
    let changes = [
        equal(sequence.register(&a, 32).unwrap(), read_register(a, 32)),
        equal(
            sequence.register(&anything, 32).unwrap(),
            read_register(anything, 32),
        ),
        equal(
            sequence.memory(&anywhere, 1).unwrap(),
            read_memory(anywhere, 8),
        ),
    ];
    for is_kept in changes {
        assert!(is_refuted(&ask(&model, &sequence, &[], &is_kept)));
    }
}

/// `x5` after an addition and after a subtraction are different values, also if
/// one sequence began as a copy of the other.
#[test]
fn values_of_two_sequences_have_different_names() {
    let (machine, abi) = (isa_riscv::machine(), isa_riscv::abi::ilp32());
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let [first, second] = [(); 2].map(|()| Semantics::new(&model));
    let registers = [5, 6, 7].map(|number| constant(number, 5));
    let start = first.sequence();
    let mut longer = first.sequence();
    push(&model, &mut longer, "MUL", &registers);
    for (a, b) in [
        (start.clone(), first.sequence()),
        (start, second.sequence()),
        (longer.clone(), longer),
    ] {
        let after = |mut sequence: Sequence, name| {
            push(&model, &mut sequence, name, &registers);
            let value = sequence.register(&registers[0], 32).unwrap();
            (value, sequence.definitions().to_vec())
        };
        let (add, mut definitions) = after(a.clone(), "ADD");
        let (also_add, more) = after(b.clone(), "ADD");
        let (sub, most) = after(b, "SUB");
        definitions.extend([more, most].concat());
        let ask = |conclusion| Claim {
            definitions: &definitions,
            assumptions: &[],
            conclusion,
            data_endianness: machine.data_endianness,
        };
        let same = equal(add.clone(), also_add);
        assert_eq!(ask(&same).check(LIMIT), Ok(Answer::AlwaysTrue));
        let same = equal(add, sub);
        assert!(is_refuted(&ask(&same).check(LIMIT).unwrap()));
    }
}
