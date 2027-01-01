//! Runs random sequences of instructions, and compares each run with what the
//! expressions for the sequence say about it.
mod common;

use std::{
    collections::{BTreeSet, HashSet},
    thread,
};

use common::{Before, Checker, Step, TestState, form_index, registers, toys::*};
use isa_abi::Abi;
use isa_spec::{
    evaluator::evaluate_with_endianness,
    instruction_semantics::*,
    isa_specification::ArchitecturalRegister,
    machine::{Endianness, Machine},
    syntax::OperandKind,
};
use model::{
    TargetModel, Write, find_lost_access,
    sequence::{RequirementKind, Semantics, Sequence},
};
use rand::{RngExt, SeedableRng, rngs::StdRng, seq::IndexedRandom};

const THREADS: usize = 4;
/// Numbers of the unknown values that are not operands.
const REGISTER: u16 = 1000;
const ADDRESS: u16 = 1001;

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
    /// Registers that got a value that the manual does not say.
    left_unknown: usize,
}

impl Seen {
    fn add(&mut self, other: Self) {
        self.finished += other.finished;
        self.same_register += other.same_register;
        self.loads_after_stores += other.loads_after_stores;
        self.partly_after_stores += other.partly_after_stores;
        self.wrapped += other.wrapped;
        self.broken.extend(other.broken);
        self.left_unknown += other.left_unknown;
    }
}

struct Tester<'m> {
    model: &'m TargetModel<'m>,
    semantics: &'m Semantics<'m>,
    checker: Checker<'m>,
    rng: StdRng,
    seen: Seen,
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
            if is_wrong || step.decoded(self.model).is_some() {
                return step;
            }
        }
        Step { form, raw: valid }
    }

    /// Tries states that let a conditional instruction run, and others.
    fn can_lose_access(&mut self, step: &Step) -> bool {
        (0..40).any(|_| {
            let state = TestState::close(self.model, 4, &mut self.rng);
            step.writes(self.model, &state) == Err(RequirementKind::Accesses)
        })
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
        let state = TestState::close(self.model, unit, &mut self.rng);
        self.compare(&steps, state);
    }

    fn compare(&mut self, steps: &[Step], state: TestState<'m>) {
        let machine = self.model.machine;
        let names = steps.iter().map(|step| {
            let name = &self.model.syntax.forms[step.form].form.name;
            format!("{name} {:x?}", step.raw)
        });
        let text = names.collect::<Vec<_>>().join("; ");
        let mut before = Before::new(state);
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
                assert!(
                    step.decoded(self.model).is_none() || self.can_lose_access(step),
                    "{text}: {error}"
                );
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
        before.fill_unknown(&sequence, &mut self.rng);

        let Some(after) = self.run(steps, &mut sequence, &before, &text) else {
            return;
        };
        self.seen.finished += 1;
        let order = machine.data_endianness;
        let values = |before: &Before, exprs: &[&Expr]| -> Vec<u32> {
            let defined = sequence.in_state(before).unwrap();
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
        sequence: &mut Sequence,
        before: &Before<'m>,
        text: &str,
    ) -> Option<TestState<'m>> {
        let machine = self.model.machine;
        let order = machine.data_endianness;
        let requirements = sequence.requirements();
        let memory_reads = sequence.memory_reads();
        let memory_writes = sequence.memory_writes();
        let register_writes = sequence.register_writes();
        // This has only the names from before.
        let defined = sequence.in_state(before).unwrap();
        let value = |expr: &Expr| evaluate_with_endianness(expr, &defined, order).unwrap();
        let holds = |instruction, kind: &RequirementKind| {
            let all = requirements.iter();
            let mut all = all.filter(|r| (r.instruction, &r.kind) == (instruction, kind));
            let holds = all.next().is_none_or(|r| value(&r.holds).value == 1);
            assert!(all.next().is_none(), "{text}: {kind:?} is there twice");
            holds
        };
        let mut state = before.state.clone();
        for (index, step) in steps.iter().enumerate() {
            state.take_loads();
            state.take_left();
            let left = before.left(sequence, index);
            state.set_answers(&left);
            let writes = step.writes(self.model, &state);
            // Without an instruction, there is nothing else to require.
            for kind in [
                RequirementKind::Encodable,
                RequirementKind::Aligned,
                RequirementKind::DistinctWrites,
                RequirementKind::Accesses,
            ] {
                let is_broken = writes.as_ref().is_err_and(|broken| *broken == kind);
                assert_ne!(holds(index, &kind), is_broken, "{text}: {index} {kind:?}");
                if is_broken {
                    self.seen.broken.insert(kind);
                    return None;
                }
            }
            // The first of the undefined cases that happens.
            let mut cases = requirements.iter().filter(|r| {
                r.instruction == index && matches!(r.kind, RequirementKind::Defined(_))
            });
            let case = cases.find(|r| value(&r.holds).value == 0);
            let case = case.map(|r| r.kind.clone());
            assert_eq!(case.as_ref(), writes.as_ref().err(), "{text}: {index}");
            if let Some(case) = case {
                self.seen.broken.insert(case);
                return None;
            }
            let writes = writes.unwrap();
            assert_eq!(left, state.take_left(), "{text}: {index}");
            self.seen.left_unknown += left.len();
            let bytes_at = |address: &Expr, bytes: u16| {
                let start = value(address).value as u32;
                (0..u32::from(bytes)).map(move |i| start.wrapping_add(i))
            };
            let reads = memory_reads.iter();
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
            let registers = register_writes.iter();
            let registers = registers
                .filter(|w| w.instruction == index && value(&w.condition).value == 1)
                .map(|write| (value(&write.register), value(&write.value)));
            assert_eq!(
                registers.collect::<Vec<_>>(),
                writes.registers(),
                "{text}: {index}"
            );
            let memory = memory_writes.iter();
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

            let jumps = state.step(&writes, self.model.instructions[step.form].size);
            if index + 1 < steps.len() {
                let continues = holds(index, &RequirementKind::Continues);
                assert_eq!(continues, !jumps, "{text}: {index}");
                if jumps {
                    self.seen.broken.insert(RequirementKind::Continues);
                    return None;
                }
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
    let defined = |kind: &_| matches!(kind, RequirementKind::Defined(_));
    let mut forms = model.syntax.forms.iter();
    let can_be_undefined = forms.any(|form| !form.encoding.undefined.is_empty());
    assert_eq!(can_be_undefined, seen.broken.iter().any(defined));
    let effects = machine.isa.instructions.iter().flat_map(|i| &i.effects);
    let can_leave_unknown = |effect: &Effect| match effect {
        Effect::WriteRegister { value, .. } => value.known().is_none(),
        Effect::WriteMemory { .. } => false,
    };
    let leaves_unknown = effects.into_iter().any(can_leave_unknown);
    assert_eq!(leaves_unknown, seen.left_unknown > 0, "{seen:?}");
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
    let forms = &model.syntax.forms;
    let forms = (0..forms.len()).filter(|&f| forms[f].form.side_effects.is_none());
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

/// The evaluator gets the values that the sequence leaves open, and everything after them
/// must be the same.
#[test]
fn instructions_can_leave_values_unknown() {
    let Target { machine, abi } = leaves_unknown();
    let seen = check(machine, abi, 300);
    assert!(seen.left_unknown > 1000, "{seen:?}");
}

/// Deriving the model accepts an operand that can name the PC. Then a sequence must refuse
/// the operands for which the address is unknown, or could be.
#[test]
fn a_jump_to_an_unknown_address_is_refused() {
    let Target { machine, abi } = rare_unknown("%rd:4", register_field("rd"));
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let semantics = Semantics::new(&model);
    let form = form_index(&model, "LEAVE");
    let can_be_pc = [
        (constant(PC.into(), 4), true),
        (semantics.unknown(0, 4), true),
        (constant(5, 4), false),
    ];
    let can_be_unknown = [
        (constant(RARE, 20), true),
        (semantics.unknown(1, 20), true),
        (constant(1, 20), false),
    ];
    for (rd, is_pc) in &can_be_pc {
        for (imm, is_unknown) in &can_be_unknown {
            let operands = model.syntax.forms[form].operands.iter();
            let operands = operands.map(|operand| match &*operand.operand.name {
                "rd" => rd.clone(),
                "ra" => constant(3, 4),
                _ => imm.clone(),
            });
            let operands: Vec<_> = operands.collect();
            let result = semantics.sequence().push(form, &operands);
            let refused = "LEAVE: it can jump to an address that nobody knows";
            let expected = (*is_pc && *is_unknown).then(|| refused.to_string());
            assert_eq!(result.err(), expected, "{rd:?} {imm:?}");
        }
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

/// Several cases, one of which needs a load, and one a register that no effect
/// reads. The error names the case that happens. The instruction also writes
/// what the cases read.
#[test]
fn an_instruction_can_have_several_undefined_cases() {
    let is_low = |value, number| equal(extract(value, 1, 0), constant(number, 2));
    let effects = vec![set("ra", field("rb")), set("rd", field("rb"))];
    let mut target = with_extra("fussy", "%ra:4 %rb:4 %rc:4 0000", "%rd:4", effects);
    let loaded = select(read_flag(C), read_memory(field("ra"), 32), constant(0, 32));
    let cases = [
        // The evaluator stops at the first case that happens, so only the first
        // one loads something in every run.
        (is_low(loaded, 3), "the loaded word is one too small"),
        (is_low(field("rc"), 1), "rc is one too large"),
        (is_low(field("ra"), 2), "ra is in the middle"),
        // These never happen. Only the solver sees it for the second one.
        (bool_const(false), "never"),
        (
            equal(field("ra"), add(field("ra"), constant(1, 32))),
            "never",
        ),
    ];
    let mut forms = target.machine.isa.instructions.iter_mut();
    let fussy = forms.find(|i| i.name == "fussy").unwrap();
    for (condition, reason) in cases.clone() {
        let form = fussy.forms[0].clone();
        fussy.forms[0] = form.undefined_if(condition, reason);
    }
    let model = TargetModel::derive(&target.machine, &target.abi).unwrap();
    let facts = &model.instructions[form_index(&model, "FUSSY")];
    let reasons = cases.iter().map(|(_, reason)| *reason);
    let possible: Vec<_> = reasons.filter(|reason| *reason != "never").collect();
    assert_eq!(facts.undefined, possible);
    let accesses = facts
        .operands
        .iter()
        .map(|o| (o.access.read, o.access.write));
    let expected = [
        (true, Write::Always),
        (true, Write::Never),
        (true, Write::Never),
        (false, Write::Always),
    ];
    assert_eq!(accesses.collect::<Vec<_>>(), expected);
    let [access] = &facts.memory[..] else {
        panic!("{:?}", facts.memory);
    };
    assert!(!access.write && !access.definite);
    for strict in [false, true] {
        target.machine.strict_alignment = strict;
        let seen = check(target.machine.clone(), target.abi.clone(), 200);
        let kind = |reason: &str| RequirementKind::Defined(reason.into());
        for (_, reason) in &cases {
            assert_eq!(seen.broken.contains(&kind(reason)), *reason != "never");
        }
    }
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
        let operands = [std::slice::from_ref(&on), &registers[..]].concat();
        let probe = form_index(&model, "PROBE");
        sequence.push(probe, &operands).unwrap();
        assert_eq!(sequence.memory_reads().len(), loads, "{on:?}");
        let kinds: Vec<_> = sequence
            .requirements()
            .iter()
            .map(|r| r.kind.clone())
            .collect();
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

/// A specification can leave out a load because of a register's number. The
/// evaluator does what it says, so it shows for which registers.
#[test]
fn accesses_that_a_register_removes_are_refused() {
    let targets = [
        (isa_riscv::machine(), isa_riscv::abi::ilp32(), 5),
        (isa_lanai::machine(), isa_lanai::abi::abi(), 40),
        (toy_isas::toymixed::machine(), toy_isas::toymixed::abi(), 1),
    ];
    for (machine, abi, at_least) in targets {
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let semantics = Semantics::new(&model);
        let mut tester = Tester::new(&model, &semantics, 0);
        let mut lost = 0;
        for (form, facts) in model.instructions.iter().enumerate() {
            let name = &model.syntax.forms[form].form.name;
            let widths = model.syntax.forms[form].operands.iter();
            let widths: Vec<_> = widths.map(|o| o.bits.len() as u16).collect();
            let named: Vec<_> = (0..widths.len())
                .map(|operand| registers(&model, form, operand))
                .collect();
            let unknown = vec![None; widths.len()];
            // No instruction loses an access whatever its registers are.
            assert_eq!(find_lost_access(&model, form, &unknown), Ok(None));
            for (position, operand) in facts.operands.iter().enumerate() {
                for &raw in &named[position].0 {
                    let mut chosen = unknown.clone();
                    chosen[position] = Some(raw);
                    let is_refused = find_lost_access(&model, form, &chosen).unwrap().is_some();
                    // No other operand may be the reason.
                    let step = (0..1000).find_map(|_| {
                        let values = tester.checker.operands(form).into_iter();
                        let operands = model.syntax.forms[form].operands.iter().zip(values);
                        let mut step = Step {
                            form,
                            raw: operands.map(|(o, v)| o.encode(v).unwrap()).collect(),
                        };
                        step.raw[position] = raw;
                        let mut others = (0..widths.len()).filter(|index| *index != position);
                        let is_other = others.any(|i| named[i].0.contains(&step.raw[i]));
                        (!is_other && step.decoded(&model).is_some()).then_some(step)
                    });
                    let loses = tester.can_lose_access(&step.expect(name));
                    assert_eq!(is_refused, loses, "{name}: operand {position}, {raw}");
                    lost += usize::from(loses);

                    // A case that the manual leaves undefined still counts if the
                    // result goes nowhere.
                    if loses || operand.access.read {
                        continue;
                    }
                    let cases = [
                        constant(raw.into(), widths[position]),
                        constant(7, widths[position]),
                    ]
                    .map(|register| {
                        let operands =
                            widths.iter().zip(0..).map(|(width, index)| {
                                match usize::from(index) == position {
                                    true => register.clone(),
                                    false => semantics.unknown(index, *width),
                                }
                            });
                        let mut sequence = semantics.sequence();
                        sequence.push(form, &operands.collect::<Vec<_>>()).unwrap();
                        let requirements = sequence.requirements();
                        let kinds = requirements.iter().map(|r| &r.kind);
                        kinds
                            .filter(|k| matches!(k, RequirementKind::Defined(_)))
                            .count()
                    });
                    assert_eq!(cases[0], cases[1], "{name}: operand {position}, {raw}");
                }
            }
        }
        assert!(lost >= at_least, "{lost}");
    }
}
