//! Proves claims about sequences of instructions. Every answer must agree with
//! runs of the real instructions.
mod common;

use std::{cell::Cell, collections::HashMap, slice, thread, time::Duration};

use common::{Before, Checker, Step, TestState, form_index, toys::*};
use isa_abi::Abi;
use isa_spec::{
    claim::{Answer, Claim, Reason, Unknown},
    evaluator::{ReadState, evaluate_with_endianness},
    instruction_semantics::*,
    machine::{Endianness, Machine},
    syntax::OperandKind,
};
use model::{
    TargetModel,
    conditions::{all, either},
    sequence::{
        Case, Cases, Conclusion, Help, Optional, Otherwise, RequirementKind, Semantics, Sequence,
        Verdict,
    },
};
use rand::{
    RngExt, SeedableRng,
    rngs::StdRng,
    seq::{IndexedRandom, SliceRandom},
};

const LIMIT: Duration = Duration::from_secs(20);

/// Adds an instruction by the name of its form, with raw operands.
fn push(model: &TargetModel, sequence: &mut Sequence, name: &str, operands: &[Expr]) {
    sequence.push(form_index(model, name), operands).unwrap();
}

/// The value of a 32-bit register after the sequence.
fn value(sequence: &mut Sequence, register: &Expr) -> Expr {
    sequence.register(register, 32).unwrap()
}

fn prove(
    semantics: &Semantics,
    sequences: &[&Sequence],
    assumptions: &[Expr],
    conclusion: &Expr,
) -> Verdict {
    let verdict = semantics.prove(sequences, assumptions, conclusion, LIMIT);
    verdict.unwrap()
}

fn is_refuted(verdict: &Verdict) -> bool {
    matches!(verdict, Verdict::Refuted(_))
}

/// Whether an address can be that of a word.
fn is_aligned(address: Expr) -> Expr {
    equal(extract(address, 1, 0), constant(0, 2))
}

fn differ(a: &Expr, b: &Expr) -> Expr {
    not_expr(equal(a.clone(), b.clone()))
}

fn x(number: u128) -> Expr {
    constant(number, 5)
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
    push(&model, &mut sequence, "ADD", &[written, x(7), x(7)]);
    let is_zero = |value| equal(value, constant(0, 32));
    let fixed = is_zero(value(&mut sequence, &x(0)));
    assert_eq!(
        prove(&semantics, &[&sequence], &[], &fixed),
        Verdict::Proved
    );
    let unknown = is_zero(value(&mut sequence, &read));
    let verdict = prove(&semantics, &[&sequence], &[equal(read, x(0))], &unknown);
    assert_eq!(verdict, Verdict::Proved);
    assert!(is_refuted(&prove(&semantics, &[&sequence], &[], &unknown)));
}

/// Two sequences with the same instruction leave values that are not always equal and not
/// always different, and not always the old ones. Nobody may assume anything about them.
#[test]
fn two_sequences_have_different_unknown_values() {
    let Target { machine, abi } = leaves_unknown();
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let semantics = Semantics::new(&model);
    let mut sequences = [semantics.sequence(), semantics.sequence()];
    let operands = [constant(1, 4), constant(2, 4)];
    for sequence in &mut sequences {
        push(&model, sequence, "LEAVE", &operands);
    }
    for (register, number_width, width) in [(Z, 5, 1), (C, 5, 1), (5, 4, 32)] {
        let register = constant(register.into(), number_width);
        let [first, second] = &mut sequences;
        let first = first.register(&register, width).unwrap();
        let second = second.register(&register, width).unwrap();
        let old = read_register(register, width);
        let both = [&sequences[0], &sequences[1]];
        for claim in [
            equal(first.clone(), second.clone()),
            differ(&first, &second),
            equal(first.clone(), old),
        ] {
            assert!(is_refuted(&prove(&semantics, &both, &[], &claim)));
        }
        let assumed = equal(first, constant(0, width));
        let verdict = semantics.prove(&both, slice::from_ref(&assumed), &assumed, LIMIT);
        assert!(verdict.is_err(), "{verdict:?}");
    }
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
        let word = value(&mut sequence, &stored);
        let start = value(&mut sequence, &base);
        let zero = |width| constant(0, width);
        // The two ISAs write their operands in different orders.
        let (store, load_operands, address) = match machine.data_endianness {
            Endianness::Little => (
                [stored.clone(), offset.clone(), base.clone()],
                [loaded.clone(), offset.clone(), base],
                add(start, sign_extend(offset, 32)),
            ),
            Endianness::Big => (
                [zero(16), base.clone(), stored.clone()],
                [loaded.clone(), zero(16), base],
                start,
            ),
        };
        push(&model, &mut sequence, "SW", &store);
        push(&model, &mut sequence, load, &load_operands);
        let byte = zero_extend(extract(word, low + 7, low), 32);
        let result = value(&mut sequence, &loaded);
        let is_byte = equal(result, byte);
        let is_zero = equal(loaded, zero(5));
        let prove = |assumptions: &[Expr], conclusion| {
            prove(&semantics, &[&sequence], assumptions, conclusion)
        };
        let aligned = is_aligned(address);
        // Register 0 is hard-wired only in RISC-V. The specification then leaves
        // out the load.
        match prove(std::slice::from_ref(&aligned), &is_byte) {
            Verdict::Proved => assert!(abi.registers.constants.is_empty()),
            Verdict::Broken { requirement, .. } => {
                assert_eq!(requirement.kind, RequirementKind::Accesses);
                assert_eq!(requirement.instruction, 1);
                assert!(!abi.registers.constants.is_empty());
            }
            other => panic!("{other:?}"),
        }
        let aligned = [aligned, not_expr(is_zero.clone())];
        assert_eq!(prove(&aligned, &is_byte), Verdict::Proved);
        assert!(is_refuted(&prove(&aligned, &is_zero)));
        let Verdict::Broken { requirement, .. } = prove(&[], &is_byte) else {
            panic!("the store can be unaligned");
        };
        assert_eq!(requirement.kind, RequirementKind::Aligned);
        assert_eq!(requirement.instruction, 0);
    }
}

/// Two words at unknown addresses are the same or do not overlap, but only if
/// both are aligned.
#[test]
fn stores_can_overlap_in_part() {
    let abi = isa_riscv::abi::ilp32();
    for strict in [true, false] {
        let mut machine = isa_riscv::machine();
        machine.strict_alignment = strict;
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let semantics = Semantics::new(&model);
        let mut sequence = semantics.sequence();
        let [first, a, second, b] = [5, 6, 7, 8].map(|n| value(&mut sequence, &x(n)));
        let none = || constant(0, 12);
        push(&model, &mut sequence, "SW", &[x(5), none(), x(6)]);
        push(&model, &mut sequence, "SW", &[x(7), none(), x(8)]);
        push(&model, &mut sequence, "LW", &[x(9), none(), x(6)]);
        let loaded = value(&mut sequence, &x(9));
        let aligned = [&a, &b].map(|address| is_aligned(address.clone()));
        let is_first = equal(loaded.clone(), first);
        let is_second = equal(loaded, second);
        let same = equal(a.clone(), b.clone());
        let prove = |assumptions: &[&[Expr]], conclusion| {
            prove(&semantics, &[&sequence], &assumptions.concat(), conclusion)
        };
        let differ = [differ(&a, &b)];
        assert_eq!(prove(&[&differ, &aligned], &is_first), Verdict::Proved);
        assert_eq!(prove(&[&[same], &aligned], &is_second), Verdict::Proved);
        assert!(is_refuted(&prove(&[&aligned], &is_first)));
        match prove(&[&differ], &is_first) {
            Verdict::Broken { .. } => assert!(strict),
            verdict => assert!(!strict && is_refuted(&verdict), "{verdict:?}"),
        }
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
    let sp = x(machine.isa.sp.register.identifier.into());
    let stack = value(&mut sequence, &sp);
    push(
        &model,
        &mut sequence,
        "SW",
        &[x(5), constant(0xffc, 12), sp],
    );
    assert_eq!(sequence.memory_writes().len(), 1);
    let address = semantics.unknown(0, 32);
    let before = read_memory(address.clone(), 8);
    let unchanged = equal(sequence.memory(&address, 1).unwrap(), before);
    let aligned = is_aligned(stack.clone());
    let verdict = prove(
        &semantics,
        &[&sequence],
        std::slice::from_ref(&aligned),
        &unchanged,
    );
    assert!(is_refuted(&verdict));
    // It changes nothing else.
    let distance = sub(address, sub(stack, constant(4, 32)));
    let outside = not_expr(unsigned_less_than(distance, constant(4, 32)));
    let verdict = prove(&semantics, &[&sequence], &[aligned, outside], &unchanged);
    assert_eq!(verdict, Verdict::Proved);
}

/// Every instruction reads the PC at its own address, plus the offset of the
/// machine.
fn check_that_the_pc_moves_on(model: &TargetModel) {
    let semantics = Semantics::new(model);
    let mut sequence = semantics.sequence();
    let start = sequence.next_address();
    let register = |number| constant(number, 4);
    let source = semantics.unknown(0, 4);
    for number in [0, 1] {
        let operands = [register(number), source.clone()];
        push(model, &mut sequence, "MOV_R", &operands);
    }
    let is_pc = equal(source, register(15));
    for (number, distance) in [(0, 8), (1, 12)] {
        let value = value(&mut sequence, &register(number));
        let address = equal(value, add(start.clone(), constant(distance, 32)));
        let verdict = prove(
            &semantics,
            &[&sequence],
            std::slice::from_ref(&is_pc),
            &address,
        );
        assert_eq!(verdict, Verdict::Proved);
        assert!(is_refuted(&prove(&semantics, &[&sequence], &[], &address)));
    }
    let after = equal(sequence.next_address(), add(start, constant(8, 32)));
    assert_eq!(
        prove(&semantics, &[&sequence], &[], &after),
        Verdict::Proved
    );
}

/// ARM's multiplies need registers that differ, which no bit pattern says. The
/// condition for a valid encoding must have every pair, also if it is unknown
/// which registers these are.
fn check_that_registers_must_differ(model: &TargetModel) {
    let semantics = Semantics::new(model);
    let [a, b, c, d] = [0, 1, 2, 3].map(|number| semantics.unknown(number, 4));
    let r = |number| constant(number, 4);
    let multiply = |operands: [&Expr; 3]| {
        let mut sequence = semantics.sequence();
        let [_, left, right] = operands.map(|register| value(&mut sequence, register));
        sequence.push(form_index(model, "MUL"), &operands.map(Clone::clone))?;
        let product = value(&mut sequence, operands[0]);
        Ok::<_, String>((sequence, equal(product, mul(left, right))))
    };
    let is_refused = |sequence: &Sequence, assumptions: &[Expr], conclusion: &Expr| {
        let verdict = prove(&semantics, &[sequence], assumptions, conclusion);
        match verdict {
            Verdict::Broken {
                requirement,
                example,
                ..
            } => {
                assert_eq!(requirement.kind, RequirementKind::Encodable);
                Some(example)
            }
            Verdict::Proved => None,
            verdict => panic!("{verdict:?}"),
        }
    };
    // No operand of a multiplication can be the PC.
    let not_pc = [&a, &b, &c, &d].map(|register| differ(register, &r(15)));

    // Equal constants, and one unknown value for both. The other source may be
    // the destination.
    assert!(multiply([&r(1), &r(1), &r(2)]).is_err());
    let (constants, is_product) = multiply([&r(1), &r(2), &r(1)]).unwrap();
    assert!(is_refused(&constants, &[], &is_product).is_none());
    let (same, is_product) = multiply([&a, &a, &c]).unwrap();
    assert!(is_refused(&same, &not_pc, &is_product).is_some());

    // Two unknown values, or an unknown one and a constant.
    for (destination, source) in [(&a, &b), (&a, &r(3)), (&r(3), &b)] {
        let (sequence, is_product) = multiply([destination, source, &c]).unwrap();
        let example = is_refused(&sequence, &not_pc, &is_product).unwrap();
        let are_equal = evaluate_with_endianness(
            &equal(destination.clone(), source.clone()),
            &example,
            model.machine.data_endianness,
        );
        assert_eq!(are_equal.unwrap().value, 1, "{example:?}");
        let mut assumptions = not_pc.to_vec();
        assumptions.push(differ(destination, source));
        assert!(is_refused(&sequence, &assumptions, &is_product).is_none());
    }

    // Three pairs, none of which follows from the others.
    let mut long = semantics.sequence();
    let form = form_index(model, "UMULL");
    let syntax = &model.syntax.forms[form];
    long.push(form, &[&a, &b, &c, &d].map(Clone::clone))
        .unwrap();
    let registers = [&a, &b, &c, &d];
    let pairs = syntax.distinct.iter();
    let pairs = pairs.map(|pair| differ(registers[pair[0]], registers[pair[1]]));
    let pairs: Vec<_> = pairs.collect();
    assert_eq!(pairs.len(), 3);
    let nothing = bool_const(true);
    let all = [&pairs[..], &not_pc].concat();
    assert!(is_refused(&long, &all, &nothing).is_none());
    for missing in 0..all.len() {
        let mut some = all.clone();
        some.remove(missing);
        assert!(is_refused(&long, &some, &nothing).is_some());
    }
}

/// Without names, the last value would have 2^100 parts.
#[test]
fn long_sequences_stay_quick() {
    let (machine, abi) = (isa_riscv::machine(), isa_riscv::abi::ilp32());
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let semantics = Semantics::new(&model);
    let mut sequence = semantics.sequence();
    let addresses = (2..=20).map(|number| is_aligned(value(&mut sequence, &x(number))));
    let aligned: Vec<_> = addresses.collect();
    let unknown = semantics.unknown(0, 5);
    for _ in 0..100 {
        let operands = [unknown.clone(), unknown.clone(), unknown.clone()];
        push(&model, &mut sequence, "ADD", &operands);
    }
    // 100 times a multiplication by 2, or register 0.
    let is_zero = equal(value(&mut sequence, &unknown), constant(0, 32));
    assert_eq!(
        prove(&semantics, &[&sequence], &[], &is_zero),
        Verdict::Proved
    );
    // Every store can be the one that the last load reads.
    let none = || constant(0, 12);
    for number in 1..20 {
        push(
            &model,
            &mut sequence,
            "SW",
            &[x(number), none(), x(number + 1)],
        );
    }
    push(&model, &mut sequence, "LW", &[x(31), none(), x(20)]);
    let [loaded, stored] = [31, 19].map(|number| value(&mut sequence, &x(number)));
    let same = equal(loaded, stored);
    assert_eq!(
        prove(&semantics, &[&sequence], &aligned, &same),
        Verdict::Proved
    );
}

/// Nothing would have written such a register or address, so it would seem to
/// keep its value.
#[test]
fn a_state_with_a_wrong_width_is_an_error() {
    let (machine, abi) = (isa_riscv::machine(), isa_riscv::abi::ilp32());
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let semantics = Semantics::new(&model);
    let mut sequence = semantics.sequence();
    let aligned = [is_aligned(value(&mut sequence, &x(6)))];
    push(&model, &mut sequence, "SW", &[x(5), constant(0, 12), x(6)]);
    push(&model, &mut sequence, "ADD", &[x(5), x(6), x(7)]);
    for (selector, width) in [
        (x(5), 16),
        (x(5), 1),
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
        // 8 times this is 8 in 16 bits.
        (32, 8193, "bits at once"),
        (32, u16::MAX, "bits at once"),
    ] {
        let address = semantics.unknown(width, width);
        let error = sequence.memory(&address, bytes).unwrap_err();
        assert!(error.contains(message), "{error}");
    }
    let anywhere = semantics.unknown(3, 32);
    let mut unchanged: Vec<_> = [x(5), semantics.unknown(4, 5)]
        .map(|register| equal(value(&mut sequence, &register), read_register(register, 32)))
        .into();
    let byte = sequence.memory(&anywhere, 1).unwrap();
    unchanged.push(equal(byte, read_memory(anywhere, 8)));
    for claim in unchanged {
        assert!(is_refuted(&prove(
            &semantics,
            &[&sequence],
            &aligned,
            &claim
        )));
    }
}

/// The sequence with one more instruction, which uses `x6` and `x7`, and the
/// value that this leaves in `x5`.
fn after<'s>(model: &TargetModel, sequence: &Sequence<'s>, name: &str) -> (Expr, Sequence<'s>) {
    let mut sequence = sequence.clone();
    push(model, &mut sequence, name, &[x(5), x(6), x(7)]);
    (value(&mut sequence, &x(5)), sequence)
}

/// `x5` after an addition and after a subtraction are different values, also if
/// one sequence began as a copy of the other.
#[test]
fn claims_can_be_about_two_sequences() {
    let (machine, abi) = (isa_riscv::machine(), isa_riscv::abi::ilp32());
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let [first, second] = [(); 2].map(|()| Semantics::new(&model));
    let start = first.sequence();
    let mut longer = first.sequence();
    push(&model, &mut longer, "MUL", &[x(5), x(6), x(7)]);
    for (a, b) in [
        (start.clone(), first.sequence()),
        (start, second.sequence()),
        (longer.clone(), longer),
    ] {
        let ((add, one), (also_add, two)) = (after(&model, &a, "ADD"), after(&model, &b, "ADD"));
        let (sub, three) = after(&model, &b, "SUB");
        let same = equal(add.clone(), also_add);
        for order in [[&one, &two], [&two, &one]] {
            assert_eq!(prove(&first, &order, &[], &same), Verdict::Proved);
        }
        let same = equal(add, sub);
        assert!(is_refuted(&prove(&first, &[&one, &three], &[], &same)));
        // A value means nothing without its sequence.
        for missing in [&one, &three] {
            let error = first.prove(&[missing], &[], &same, LIMIT).unwrap_err();
            assert!(error.contains("a sequence that is not in it"), "{error}");
        }
    }

    // One sequence can use a value of another.
    let mut inner = first.sequence();
    push(&model, &mut inner, "ADDI", &[x(5), x(6), constant(3, 12)]);
    // The number of a register, which is 3 if `x6` is 0.
    let three = extract(value(&mut inner, &x(5)), 4, 0);
    let mut outer = first.sequence();
    push(&model, &mut outer, "ADDI", &[x(8), three, constant(1, 12)]);
    let result = value(&mut outer, &x(8));
    let is_3 = [equal(read_register(x(6), 32), constant(0, 32))];
    let x3 = read_register(x(3), 32);
    let right = equal(result, add(x3, constant(1, 32)));
    for order in [[&inner, &outer], [&outer, &inner]] {
        assert_eq!(prove(&first, &order, &is_3, &right), Verdict::Proved);
    }
    assert!(first.prove(&[&outer], &is_3, &right, LIMIT).is_err());

    let other = TargetModel::derive(&machine, &abi).unwrap();
    let other = Semantics::new(&other);
    let error = other.prove(&[&inner], &[], &bool_const(true), LIMIT);
    assert!(error.unwrap_err().contains("another target"));
}

/// The addition does not run, so `x5` is not 7.
#[test]
fn a_broken_requirement_is_never_a_proof() {
    let (machine, abi) = (isa_riscv::machine(), isa_riscv::abi::ilp32());
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let semantics = Semantics::new(&model);
    let mut sequence = semantics.sequence();
    push(&model, &mut sequence, "JAL", &[x(0), constant(64, 20)]);
    push(
        &model,
        &mut sequence,
        "ADDI",
        &[x(5), x(0), constant(7, 12)],
    );
    let is_7 = equal(value(&mut sequence, &x(5)), constant(7, 32));
    let empty = semantics.sequence();
    let verdict = prove(&semantics, &[&empty, &sequence], &[], &is_7);
    let Verdict::Broken {
        sequence: 1,
        requirement,
        ..
    } = verdict
    else {
        panic!("{verdict:?}");
    };
    assert_eq!(requirement.kind, RequirementKind::Continues);
    assert_eq!(requirement.instruction, 0);

    // The instruction that can break it is the last one, and the load after it
    // seems to say that it does not.
    let mut sequence = semantics.sequence();
    let start = value(&mut sequence, &x(6));
    push(&model, &mut sequence, "SW", &[x(6), constant(0, 12), x(6)]);
    push(&model, &mut sequence, "LW", &[x(7), constant(0, 12), x(6)]);
    let loaded = value(&mut sequence, &x(7));
    let assumption = [is_aligned(loaded.clone())];
    let conclusion = equal(loaded, start.clone());
    let error = semantics.prove(&[&sequence], &assumption, &conclusion, LIMIT);
    let error = error.unwrap_err();
    assert!(error.contains("that an instruction calculates"), "{error}");
    // Nor can the requirement itself be assumed.
    let requirement = [sequence.requirements()[0].holds.clone()];
    let error = semantics.prove(&[&sequence], &requirement, &conclusion, LIMIT);
    assert!(error.is_err());
    let assumption = [is_aligned(start.clone())];
    let verdict = prove(&semantics, &[&sequence], &assumption, &conclusion);
    assert_eq!(verdict, Verdict::Proved);
    let contradiction = [assumption[0].clone(), equal(start, constant(1, 32))];
    let verdict = prove(&semantics, &[&sequence], &contradiction, &conclusion);
    assert_eq!(verdict, Verdict::Contradiction);
}

/// The fact is about the state before, and the claim about what four instructions
/// calculate from it.
#[test]
fn a_fact_relates_products() {
    let (machine, abi) = (isa_riscv::machine(), isa_riscv::abi::ilp32());
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let semantics = Semantics::new(&model);
    let mut sequence = semantics.sequence();
    let [a, b] = [1, 2].map(|number| value(&mut sequence, &x(number)));
    for (name, operands) in [
        ("DIVU", [3, 1, 2]),
        ("REMU", [4, 1, 2]),
        ("MUL", [5, 2, 3]),
        ("ADD", [6, 5, 4]),
    ] {
        push(&model, &mut sequence, name, &operands.map(x));
    }
    let [quotient, sum] = [3, 6].map(|number| value(&mut sequence, &x(number)));
    let about = |quotient: Expr| {
        let remainder = unsigned_remainder(a.clone(), b.clone());
        equal(a.clone(), add(mul(quotient, b.clone()), remainder))
    };
    // With a divisor of 0, the quotient is multiplied by 0, so this is always true.
    let fact = [about(unsigned_divide(a.clone(), b.clone()))];
    let ask = |assumptions: &[Expr], facts: &[Expr], conclusion: &Expr| {
        let limit = Duration::from_secs(5);
        let nothing_more = |_: &Claim, _: &[Optional]| Ok(None);
        semantics.prove_with(
            &[&sequence],
            assumptions,
            Help {
                facts,
                ..Help::default()
            },
            conclusion,
            limit,
            &nothing_more,
        )
    };
    let is_a = |value: &Expr| equal(value.clone(), a.clone());
    let is_divisor = |value| equal(b.clone(), constant(value, 32));
    assert_eq!(ask(&[], &fact, &is_a(&sum)), Ok(Verdict::Proved));
    // The same fact shows nothing else.
    let verdict = ask(&[], &fact, &is_a(&quotient)).unwrap();
    assert!(is_refuted(&verdict), "{verdict:?}");

    // A contradiction stays one, also if only the real quotient shows it.
    let verdict = ask(&[is_divisor(1), is_divisor(2)], &fact, &is_a(&sum));
    assert_eq!(verdict, Ok(Verdict::Contradiction));
    let real = unsigned_divide(a.clone(), b.clone());
    let impossible = [is_divisor(1), differ(&real, &a)];
    let verdict = ask(&impossible, &fact, &is_a(&sum));
    assert_eq!(verdict, Ok(Verdict::Contradiction));

    // Like an assumption, a fact cannot be about what an instruction calculates.
    let error = ask(&[], &[about(quotient.clone())], &is_a(&sum)).unwrap_err();
    let error = error.to_string();
    assert!(error.contains("that an instruction calculates"), "{error}");

    // A use can be about it, because it is true for every value. It shows no requirement.
    let use_fact = |sequences: &[&Sequence], used: &[Expr], conclusion: &Expr| {
        let help = Help {
            uses: used,
            ..Help::default()
        };
        let limit = Duration::from_secs(5);
        semantics.prove_with(sequences, &[], help, conclusion, limit, &|_, _| Ok(None))
    };
    let real = unsigned_divide(a.clone(), b.clone());
    let same = equal(quotient.clone(), quotient.clone());
    for used in [
        &[about(real.clone()), same][..],
        &[either(differ(&quotient, &real), about(quotient.clone()))],
    ] {
        let verdict = use_fact(&[&sequence], used, &is_a(&sum));
        assert_eq!(verdict, Ok(Verdict::Proved));
        let verdict = use_fact(&[&sequence], used, &is_a(&quotient)).unwrap();
        assert!(is_refuted(&verdict), "{verdict:?}");
    }
    let mut other = semantics.sequence();
    let elsewhere = value(&mut other, &x(3));
    let error = use_fact(&[&sequence], &[is_a(&elsewhere)], &is_a(&sum)).unwrap_err();
    let error = error.to_string();
    assert!(error.contains("a used fact has a value"), "{error}");

    // A contradiction can also be about the register that a quotient is put in: with a
    // divisor of 1, two different values would have to be in one register.
    let mut sequence = semantics.sequence();
    let [a, b, other, address] = [1, 2, 5, 6].map(|number| value(&mut sequence, &x(number)));
    push(&model, &mut sequence, "DIVU", &[3, 1, 2].map(x));
    let quotient = value(&mut sequence, &x(3));
    let placed = [(x(7), quotient.clone()), (x(7), other.clone())];
    sequence.place(&address, &placed).unwrap();
    let conclusion = equal(mul(quotient.clone(), b.clone()), mul(b.clone(), quotient));
    let impossible = [equal(b, constant(1, 32)), differ(&other, &a)];
    for (assumptions, verdict) in [
        (&impossible[..1], Verdict::Proved),
        (&impossible, Verdict::Contradiction),
    ] {
        let actual = prove(&semantics, &[&sequence], assumptions, &conclusion);
        assert_eq!(actual, verdict);
    }
}

/// Two values count as equal only if the solver has shown it. Without time, it shows nothing.
/// The other solver gets the question then, so it must still be the right one.
#[test]
fn values_that_nobody_compared_are_not_equal() {
    let (machine, abi) = (isa_riscv::machine(), isa_riscv::abi::ilp32());
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let semantics = Semantics::new(&model);
    let mut sequence = semantics.sequence();
    let [a, b, c] = [1, 2, 3].map(|number| value(&mut sequence, &x(number)));
    let by = |divisor: &Expr| unsigned_divide(a.clone(), divisor.clone());
    let sum = |last: &Expr| add(a.clone(), last.clone());
    for (unknown, left, right) in [
        // Two quotients with names, and one of them is unknown too
        (a.clone(), by(&b), by(&c)),
        (by(&b), by(&b), by(&c)),
        // Unknown values that are no products
        (sum(&b), sum(&b), sum(&c)),
    ] {
        for (right, is_right) in [(&right, false), (&left, true)] {
            let help = Help {
                unknown: slice::from_ref(&unknown),
                ..Help::default()
            };
            let conclusion = equal(left.clone(), right.clone());
            let asked = Cell::new(0);
            let verdict = semantics.prove_with(
                &[&sequence],
                &[],
                help,
                &conclusion,
                Duration::ZERO,
                &|claim, _| {
                    asked.set(asked.get() + 1);
                    Ok(Some(claim.check(LIMIT).unwrap()))
                },
            );
            let verdict = verdict.unwrap();
            // With the steps. If that shows nothing, also without them.
            assert_eq!(asked.get(), if is_right { 1 } else { 2 }, "{conclusion:?}");
            match is_right {
                true => assert_eq!(verdict, Verdict::Proved, "{conclusion:?}"),
                false => assert!(is_refuted(&verdict), "{conclusion:?}: {verdict:?}"),
            }
        }
    }
}

/// Several conclusions are shown one after the other, up to the first that is not.
#[test]
fn it_says_how_many_conclusions_are_shown() {
    let (machine, abi) = (isa_riscv::machine(), isa_riscv::abi::ilp32());
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let semantics = Semantics::new(&model);
    let mut loads = semantics.sequence();
    push(&model, &mut loads, "LW", &[x(7), constant(0, 12), x(5)]);
    let mut empty = semantics.sequence();
    let a = value(&mut empty, &x(5));
    let is = |number| equal(a.clone(), constant(number, 32));
    let (right, wrong) = (equal(a.clone(), a.clone()), is(1));
    let ask = |sequence: &Sequence, assumptions: &[Expr], conclusions: &[Expr]| {
        let (help, nothing_more) = (Help::default(), |_: &Claim, _: &[Optional]| Ok(None));
        let sequences = [&empty, sequence];
        let conclusions = conclusions.iter().map(|claim| Conclusion {
            claim,
            has_time: true,
            otherwise: &nothing_more,
        });
        let conclusions: Vec<_> = conclusions.collect();
        semantics.prove_each(
            &sequences,
            assumptions,
            help,
            &conclusions,
            LIMIT,
            &nothing_more,
        )
    };
    for (conclusions, count) in [
        (vec![right.clone(), wrong.clone(), right.clone()], 1),
        (vec![wrong.clone(), right.clone()], 0),
        (
            vec![right.clone(), right.clone(), all([right.clone(), wrong])],
            2,
        ),
    ] {
        let (verdict, shown) = ask(&semantics.sequence(), &[], &conclusions).unwrap();
        assert!(
            is_refuted(&verdict) && shown == count,
            "{verdict:?} {shown}"
        );
    }
    let is_4 = [is(4)];
    let all_shown = Ok((Verdict::Proved, 2));
    assert_eq!(ask(&loads, &is_4, &[right.clone(), is(4)]), all_shown);
    // The address of the load may not be aligned. This comes before any conclusion.
    let (verdict, shown) = ask(&loads, &[], &[right.clone(), right]).unwrap();
    let is_broken = matches!(verdict, Verdict::Broken { .. });
    assert!(is_broken && shown == 0, "{verdict:?} {shown}");
    assert!(ask(&loads, &is_4, &[]).is_err());
}

/// A conclusion that only another solver gets takes no time from the next one.
#[test]
fn another_solver_has_its_own_time() {
    let (machine, abi) = (isa_riscv::machine(), isa_riscv::abi::ilp32());
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let semantics = Semantics::new(&model);
    let mut empty = semantics.sequence();
    let a = value(&mut empty, &x(5));
    let is_right = equal(add(a.clone(), a.clone()), mul(a, constant(2, 32)));
    let limit = Duration::from_secs(1);
    let slow = |_: &Claim, _: &[Optional]| {
        thread::sleep(limit + limit / 10);
        Ok(Some(Answer::AlwaysTrue))
    };
    let nothing_more = |_: &Claim, _: &[Optional]| Ok(None);
    let conclusions = [
        Conclusion {
            claim: &is_right,
            has_time: false,
            otherwise: &slow,
        },
        Conclusion {
            claim: &is_right,
            has_time: true,
            otherwise: &nothing_more,
        },
    ];
    let (verdict, shown) = semantics
        .prove_each(
            &[&empty],
            &[],
            Help::default(),
            &conclusions,
            limit,
            &nothing_more,
        )
        .unwrap();
    assert_eq!((verdict, shown), (Verdict::Proved, 2));
}

/// Cases only show the claim for which they are shown to cover everything.
#[test]
fn cases_are_for_one_claim() {
    let (machine, abi) = (isa_riscv::machine(), isa_riscv::abi::ilp32());
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let semantics = Semantics::new(&model);
    // Loads from an address that is a product.
    let mut loads = semantics.sequence();
    let [a, b] = [6, 9].map(|number| value(&mut loads, &x(number)));
    push(&model, &mut loads, "MUL", &[x(5), x(6), x(9)]);
    push(&model, &mut loads, "LW", &[x(7), constant(0, 12), x(5)]);
    let [product, loaded] = [5, 7].map(|number| value(&mut loads, &x(number)));
    let conclusion = equal(product, mul(b.clone(), a.clone()));

    let nothing_more = |_: &Claim, _: &[Optional]| Ok(None);
    let cover = |sequences: &[&Sequence], assumptions: &[Expr], help: Help, conditions: &[Expr]| {
        let cases = conditions.iter().map(|condition| Case {
            condition: condition.clone(),
            uses: vec![],
            unknown: vec![],
        });
        let cases = cases.collect();
        semantics.cover(sequences, assumptions, help, cases, LIMIT, &nothing_more)
    };
    let ask = |sequences: &[&Sequence], assumptions: &[Expr], cases: &Cases| {
        let cases = Some(cases);
        let help = Help {
            cases,
            ..Help::default()
        };
        semantics.prove_with(
            sequences,
            assumptions,
            help,
            &conclusion,
            LIMIT,
            &nothing_more,
        )
    };
    let is = |value: &Expr, number| equal(value.clone(), constant(number, 32));

    // With these assumptions, the load is aligned.
    let is_8 = [is(&a, 8)];
    let cases = cover(&[&loads], &is_8, Help::default(), &is_8)
        .unwrap()
        .unwrap();
    assert_eq!(ask(&[&loads], &is_8, &cases), Ok(Verdict::Proved));
    // Without them, the only case leaves out everything else.
    let error = ask(&[&loads], &[], &cases).unwrap_err().to_string();
    assert!(error.contains("to cover another claim"), "{error}");
    let help = Help {
        cases: Some(&cases),
        ..Help::default()
    };
    let error = cover(&[&loads], &is_8, help, &is_8)
        .unwrap_err()
        .to_string();
    assert!(error.contains("cannot cover each other"), "{error}");

    // A gap, also if one case is impossible or there is none
    let aligned = [is_aligned(a.clone())];
    for conditions in [vec![is(&a, 8), is(&a, 9)], vec![differ(&a, &a)], vec![]] {
        let verdict = cover(&[&loads], &aligned, Help::default(), &conditions);
        assert!(is_refuted(&verdict.unwrap().unwrap_err()));
    }
    let impossible = [is(&a, 8), is(&a, 9)];
    let verdict = cover(&[&loads], &impossible, Help::default(), &is_8).unwrap();
    assert_eq!(verdict.unwrap_err(), Verdict::Contradiction);

    // About a value that an instruction calculates.
    let conditions = [is(&loaded, 5), differ(&loaded, &constant(5, 32))];
    let cases = cover(&[&loads], &is_8, Help::default(), &conditions);
    let cases = cases.unwrap().unwrap();
    assert_eq!(ask(&[&loads], &is_8, &cases), Ok(Verdict::Proved));

    // These cases cover everything only beside the other sequence.
    let mut other = semantics.sequence();
    let address = value(&mut other, &x(10));
    let two = [(x(8), a.clone()), (x(8), constant(8, 32))];
    other.place(&address, &two).unwrap();
    let cases = cover(&[&loads, &other], &aligned, Help::default(), &[is(&a, 8)]);
    let cases = cases.unwrap().unwrap();
    let error = ask(&[&loads], &aligned, &cases).unwrap_err().to_string();
    assert!(error.contains("to cover another claim"), "{error}");

    // Only one value can be in a register, so `a` is 8. This only counts once all
    // requirements are shown, and must not help to show that the load is aligned.
    let mut placed = semantics.sequence();
    let [theirs, address] = [6, 10].map(|number| value(&mut placed, &x(number)));
    let two = [(x(8), theirs.clone()), (x(8), constant(8, 32))];
    placed.place(&address, &two).unwrap();
    let cases = cover(&[&placed], &[], Help::default(), &[is(&theirs, 8)]);
    let cases = cases.unwrap().unwrap();
    let verdict = ask(&[&loads, &placed], &[], &cases).unwrap();
    assert!(matches!(verdict, Verdict::Broken { .. }), "{verdict:?}");
}

/// Two factors can be equal only where a value is chosen. This says nothing about the same
/// factors elsewhere in the claim.
#[test]
fn factors_that_are_equal_under_a_condition() {
    let (machine, abi) = (isa_riscv::machine(), isa_riscv::abi::ilp32());
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let semantics = Semantics::new(&model);
    let mut before = semantics.sequence();
    let [a, b, factor] = [1, 2, 3].map(|number| value(&mut before, &x(number)));
    let [of_a, of_b] = [&a, &b].map(|value| mul(value.clone(), factor.clone()));
    let chosen = select(equal(a, b), of_b.clone(), of_a.clone());
    let right = equal(of_a.clone(), chosen);
    let wrong = equal(of_a, of_b);
    let ask = |conclusion: &Expr| prove(&semantics, &[&before], &[], conclusion);
    assert_eq!(ask(&right), Verdict::Proved);
    let verdict = ask(&and_expr(right, wrong));
    assert!(is_refuted(&verdict), "{verdict:?}");
}

/// Without any time, every question is for the other solver. If that one is Z3 with
/// bits again, the verdict must be the same.
#[test]
fn another_solver_gets_the_same_questions() {
    let (machine, abi) = (isa_riscv::machine(), isa_riscv::abi::ilp32());
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let semantics = Semantics::new(&model);
    let mut sequence = semantics.sequence();
    let start = value(&mut sequence, &x(6));
    push(&model, &mut sequence, "SW", &[x(6), constant(0, 12), x(6)]);
    push(&model, &mut sequence, "LW", &[x(7), constant(0, 12), x(6)]);
    push(&model, &mut sequence, "MUL", &[x(8), x(6), x(7)]);
    let product = value(&mut sequence, &x(8));
    let square = equal(product.clone(), mul(start.clone(), start.clone()));
    let is_zero = equal(product, constant(0, 32));
    let aligned = is_aligned(start.clone());
    let impossible = [aligned.clone(), equal(start, constant(1, 32))];

    // The address of the load is only aligned because of what is placed later. That must
    // not help to show it.
    let mut placed_later = semantics.sequence();
    let [first, address] = [6, 9].map(|number| value(&mut placed_later, &x(number)));
    push(
        &model,
        &mut placed_later,
        "LW",
        &[x(7), constant(0, 12), x(6)],
    );
    let placed = [(x(8), first.clone()), (x(8), constant(8, 32))];
    placed_later.place(&address, &placed).unwrap();
    let is_8 = equal(first, constant(8, 32));

    let mut counts = vec![];
    for (sequence, assumptions, conclusion) in [
        (&sequence, &impossible[..1], square.clone()),
        (
            &sequence,
            &impossible[..1],
            and_expr(square.clone(), is_zero),
        ),
        (&sequence, &[], square.clone()),
        (&sequence, &impossible, square.clone()),
        (&placed_later, &[], is_8),
    ] {
        let expected = prove(&semantics, &[sequence], assumptions, &conclusion);
        let is_broken = matches!(expected, Verdict::Broken { .. });
        assert_eq!(is_broken, assumptions.is_empty(), "{expected:?}");
        let count = Cell::new(0);
        let ask = |answer: &dyn Fn(&Claim) -> Option<Answer>| {
            let answer = |claim: &Claim, _: &[Optional]| {
                count.set(count.get() + 1);
                Ok(answer(claim))
            };
            let zero = Duration::ZERO;
            let sequences = [sequence];
            semantics.prove_with(
                &sequences,
                assumptions,
                Help::default(),
                &conclusion,
                zero,
                &answer,
            )
        };
        let verdict = ask(&|claim| Some(claim.check(LIMIT).unwrap())).unwrap();
        // The examples can differ.
        let kind = std::mem::discriminant;
        assert_eq!(kind(&verdict), kind(&expected), "{verdict:?} {expected:?}");
        counts.push(count.take());
        // One open question is enough for no proof.
        let verdict = ask(&|_| None).unwrap();
        assert!(matches!(verdict, Verdict::Unknown { .. }), "{verdict:?}");
        assert_eq!(count.get(), 1);
    }
    // Two requirements, and then each part of the conclusion, until one fails.
    assert_eq!(counts, [3, 4, 1, 1, 1]);
}

/// Requirements of a sequence that is not in the list are not shown. This must
/// be noticed also if its values are constants, registers of the state before,
/// or common to a copy that is in the list.
#[test]
fn every_value_shows_its_sequence() {
    let (machine, abi) = (isa_riscv::machine(), isa_riscv::abi::ilp32());
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let semantics = Semantics::new(&model);
    let is_missing = |sequences: &[&Sequence], conclusion: &Expr| {
        let answer = semantics.prove(sequences, &[], conclusion, LIMIT);
        answer.is_err_and(|error| error.contains("a sequence that is not in it"))
    };
    let is_broken = |sequences: &[&Sequence], conclusion: &Expr| {
        let verdict = prove(&semantics, sequences, &[], conclusion);
        matches!(verdict, Verdict::Broken { .. })
    };
    let jump = |sequence: &mut Sequence| {
        push(&model, sequence, "JAL", &[x(0), constant(64, 20)]);
    };

    // The constant 7.
    let mut sequence = semantics.sequence();
    jump(&mut sequence);
    let seven = constant(7, 12);
    push(&model, &mut sequence, "ADDI", &[x(5), x(0), seven]);
    let is_7 = equal(value(&mut sequence, &x(5)), constant(7, 32));
    assert!(is_missing(&[], &is_7));
    assert!(is_missing(&[&semantics.sequence()], &is_7));
    assert!(is_broken(&[&sequence], &is_7));

    // What `x6` had before.
    let copy = [x(5), x(6), constant(0, 12)];
    let mut good = semantics.sequence();
    push(&model, &mut good, "ADDI", &copy);
    let mut bad = semantics.sequence();
    jump(&mut bad);
    push(&model, &mut bad, "ADDI", &copy);
    let same = equal(value(&mut good, &x(5)), value(&mut bad, &x(5)));
    assert!(is_missing(&[&good], &same));
    assert!(is_missing(&[&bad], &same));
    assert!(is_broken(&[&good, &bad], &same));

    // Everything that a copy gives, also about the instructions in common.
    let mut short = semantics.sequence();
    push(&model, &mut short, "ADD", &[x(5), x(6), x(7)]);
    push(&model, &mut short, "SW", &[x(5), constant(0, 12), x(6)]);
    push(&model, &mut short, "LW", &[x(8), constant(0, 12), x(6)]);
    let mut long = short.clone();
    // This is always unaligned.
    push(&model, &mut long, "SW", &[x(1), constant(1, 12), x(0)]);
    let mut values = vec![
        ("register", value(&mut long, &x(5))),
        ("constant register", value(&mut long, &x(0))),
        ("unchanged register", value(&mut long, &x(9))),
        ("memory", long.memory(&constant(64, 32), 1).unwrap()),
        ("next address", long.next_address()),
    ];
    for write in long.register_writes() {
        values.push(("condition of a register write", write.condition));
        values.push(("written register", write.register));
        values.push(("written value", write.value));
    }
    for write in long.memory_writes() {
        values.push(("condition of a store", write.condition));
        values.push(("address of a store", write.address));
        values.push(("stored value", write.value));
    }
    for read in long.memory_reads() {
        values.push(("condition of a load", read.condition));
        values.push(("address of a load", read.address));
    }
    for requirement in long.requirements() {
        values.push(("requirement", requirement.holds));
    }
    assert_eq!(values.len(), 5 + 3 * 2 + 3 * 2 + 2 + 3);
    for (name, value) in values {
        let claim = equal(value.clone(), value);
        assert!(is_missing(&[], &claim), "{name}");
        assert!(is_missing(&[&short], &claim), "{name}");
        assert!(is_broken(&[&short, &long], &claim), "{name}");
        // None of them can be assumed either.
        let error = semantics.prove(&[&long], &[claim], &bool_const(true), LIMIT);
        let error = error.unwrap_err();
        assert!(error.contains("that an instruction calculates"), "{name}");
    }
}

/// The answer says what is not decided, and gives the limit of the whole claim.
#[test]
fn an_undecided_part_is_never_a_proof() {
    let (machine, abi) = (isa_riscv::machine(), isa_riscv::abi::ilp32());
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let semantics = Semantics::new(&model);
    let mut sequence = semantics.sequence();
    let start = value(&mut sequence, &x(6));
    push(&model, &mut sequence, "SW", &[x(6), constant(0, 12), x(6)]);
    let limit = Duration::from_millis(300);
    let expected = |reason| match reason {
        Unknown::Conclusion(reason) => assert_eq!(reason, Reason::TimeLimit(limit)),
        reason => panic!("{reason:?}"),
    };
    let zero = [equal(start.clone(), constant(0, 32))];
    // Finding the factors is slow.
    let [a, b] = [0, 1].map(|n| zero_extend(semantics.unknown(n, 32), 64));
    let product = constant(2_147_483_647 * 2_147_483_629, 64);
    let hard = not_expr(equal(mul(a.clone(), b.clone()), product.clone()));
    match semantics.prove(&[&sequence], &zero, &hard, limit).unwrap() {
        Verdict::Unknown {
            requirement: None,
            reason,
        } => expected(reason),
        verdict => panic!("{verdict:?}"),
    }
    // The address is unaligned only if the product has these factors.
    let is_product = zero_extend(equal(mul(a, b), product), 32);
    let odd = [equal(start, is_product)];
    let verdict = semantics.prove(&[&sequence], &odd, &bool_const(true), limit);
    match verdict.unwrap() {
        Verdict::Unknown {
            requirement: Some((0, requirement)),
            reason,
        } => {
            assert_eq!(requirement.kind, RequirementKind::Aligned);
            expected(reason);
        }
        verdict => panic!("{verdict:?}"),
    }
}

/// The conclusion is true, but whether the assumption can hold is hard to find
/// out.
#[test]
fn an_undecided_assumption_is_never_a_proof() {
    let (machine, abi) = (isa_riscv::machine(), isa_riscv::abi::ilp32());
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let semantics = Semantics::new(&model);
    let [a, b] = [0, 1].map(|n| zero_extend(semantics.unknown(n, 32), 64));
    let product = constant(2_147_483_647 * 2_147_483_629, 64);
    let hard = [equal(mul(a, b), product)];
    // Z3 needs more than 100 seconds for the factors and a few milliseconds for
    // the conclusion. Only a very slow computer needs more than one of these.
    let is_undecided = [300, 3_000, 30_000].into_iter().any(|limit| {
        let limit = Duration::from_millis(limit);
        let verdict = semantics.prove(&[], &hard, &bool_const(true), limit);
        let verdict = verdict.unwrap();
        let Verdict::Unknown {
            requirement: None,
            reason,
        } = verdict
        else {
            panic!("{verdict:?}");
        };
        reason == Unknown::Assumptions(Reason::TimeLimit(limit))
    });
    assert!(is_undecided);
}

/// Z3 has no time for the question whether the assumptions can hold. An example answers it
/// for 32 values in 32 registers. There is none for one more, and that is no proof.
#[test]
fn an_example_shows_that_assumptions_are_possible() {
    let (machine, abi) = (isa_riscv::machine(), isa_riscv::abi::ilp32());
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let semantics = Semantics::new(&model);
    let out_of_time: Otherwise = &|claim, _| {
        let limit = Duration::from_secs(1);
        Ok(Some(Answer::Unknown(match claim.conclusion {
            Expr::Const { .. } => Unknown::Assumptions(Reason::TimeLimit(limit)),
            _ => Unknown::Conclusion(Reason::TimeLimit(limit)),
        })))
    };
    let ask = |count: u16, conclusion: &Expr| {
        let values: Vec<_> = (0..count).map(|n| semantics.unknown(n, 5)).collect();
        let pairs = values.iter().enumerate();
        let pairs = pairs.flat_map(|(n, a)| values[..n].iter().map(move |b| differ(a, b)));
        let assumptions: Vec<_> = pairs.collect();
        let conclusions = [Conclusion {
            claim: conclusion,
            has_time: false,
            otherwise: out_of_time,
        }];
        let help = Help::default();
        let verdict = semantics.prove_each(
            &[],
            &assumptions,
            help,
            &conclusions,
            Duration::ZERO,
            out_of_time,
        );
        verdict.unwrap().0
    };
    let is_true = bool_const(true);
    assert_eq!(ask(32, &is_true), Verdict::Proved);
    let is_open = |verdict: Verdict| matches!(verdict, Verdict::Unknown { .. });
    assert!(is_open(ask(33, &is_true)));
    // The question about the conclusion always needs the solver.
    let first = semantics.unknown(0, 5);
    assert!(is_open(ask(32, &equal(first.clone(), first))));
}

/// Every requirement is easy and takes a few milliseconds, but there are too many
/// for the limit. A slow computer runs out of time earlier, and only one that is
/// 30 times faster could answer.
#[test]
fn the_limit_is_for_the_whole_claim() {
    let (machine, abi) = (isa_riscv::machine(), isa_riscv::abi::ilp32());
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let semantics = Semantics::new(&model);
    let mut sequence = semantics.sequence();
    let aligned = [is_aligned(value(&mut sequence, &x(6)))];
    for _ in 0..1000 {
        let operands = [x(5), constant(0, 12), x(6)];
        push(&model, &mut sequence, "LW", &operands);
    }
    let limit = Duration::from_millis(100);
    let verdict = semantics.prove(&[&sequence], &aligned, &bool_const(true), limit);
    let verdict = verdict.unwrap();
    let Verdict::Unknown {
        requirement: Some(_),
        reason: Unknown::Conclusion(reason) | Unknown::Assumptions(reason),
    } = verdict
    else {
        panic!("{verdict:?}");
    };
    assert_eq!(reason, Reason::TimeLimit(limit));
}

/// What the verdict says about an undefined case: the instruction and the reason.
fn undefined(verdict: &Verdict) -> (usize, &str) {
    match verdict {
        Verdict::Broken { requirement, .. } => match &requirement.kind {
            RequirementKind::Defined(reason) => (requirement.instruction, reason),
            kind => panic!("{kind:?}"),
        },
        _ => panic!("{verdict:?}"),
    }
}

/// A division by 0 is no proof, whoever uses the quotient. What the divisor was
/// before the division counts.
#[test]
fn a_divisor_must_not_be_0() {
    let (machine, abi) = (isa_or1k::machine(), isa_or1k::abi::abi());
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let semantics = Semantics::new(&model);
    let (nothing, imm) = (bool_const(true), |n| constant(n, 16));
    let reason = "the divisor in rB is 0";
    let start = |number| read_register(x(number), 32);
    let is_not_0 = |value: Expr| differ(&value, &constant(0, 32));

    let mut one = semantics.sequence();
    push(&model, &mut one, "DIVU", &[x(3), x(4), x(5)]);
    let quotient = value(&mut one, &x(3));
    let is_quotient = equal(quotient, unsigned_divide(start(4), start(5)));
    for conclusion in [&nothing, &is_quotient] {
        let verdict = prove(&semantics, &[&one], &[], conclusion);
        assert_eq!(undefined(&verdict), (0, reason));
        let not_the_dividend = [is_not_0(start(4))];
        let verdict = prove(&semantics, &[&one], &not_the_dividend, conclusion);
        assert_eq!(undefined(&verdict), (0, reason));
        let assumption = [is_not_0(start(5))];
        let verdict = prove(&semantics, &[&one], &assumption, conclusion);
        assert_eq!(verdict, Verdict::Proved);
    }

    // The quotient replaces the divisor, which was not 0. It can be 0 itself.
    let mut two = semantics.sequence();
    push(&model, &mut two, "DIVU", &[x(5), x(4), x(5)]);
    let assumption = [is_not_0(start(5))];
    let verdict = prove(&semantics, &[&two], &assumption, &nothing);
    assert_eq!(verdict, Verdict::Proved);
    push(&model, &mut two, "DIVU", &[x(3), x(4), x(5)]);
    let verdict = prove(&semantics, &[&two], &assumption, &nothing);
    assert_eq!(undefined(&verdict), (1, reason));

    // The instruction before decides.
    for (name, number, holds) in [("ORI", 4, true), ("ORI", 0, false), ("ANDI", 4, false)] {
        let mut sequence = semantics.sequence();
        push(&model, &mut sequence, name, &[x(6), x(7), imm(number)]);
        push(&model, &mut sequence, "DIVU", &[x(3), x(4), x(6)]);
        // No one needs the quotient.
        push(&model, &mut sequence, "ORI", &[x(3), x(4), imm(0)]);
        let unchanged = equal(value(&mut sequence, &x(3)), start(4));
        let verdict = prove(&semantics, &[&sequence], &[], &unchanged);
        match holds {
            true => assert_eq!(verdict, Verdict::Proved),
            false => assert_eq!(undefined(&verdict), (1, reason)),
        }
        let assumption = [equal(start(7), constant(4, 32))];
        let verdict = prove(&semantics, &[&sequence], &assumption, &unchanged);
        assert_eq!(verdict, Verdict::Proved);
    }

    // The signed division has two cases, and the error names the right one.
    let mut signed = semantics.sequence();
    push(&model, &mut signed, "DIV", &[x(3), x(4), x(5)]);
    let is = |number, value: i32| equal(start(number), constant(value as u32 as u128, 32));
    let overflows = "it divides the smallest number by -1";
    for (assumptions, expected) in [
        (vec![], Some(reason)),
        (vec![is_not_0(start(5))], Some(overflows)),
        (vec![is(4, i32::MIN), is(5, -1)], Some(overflows)),
        (vec![is(4, i32::MIN), is(5, 1)], None),
        (vec![is(4, i32::MAX), is(5, -1)], None),
        (vec![is(4, i32::MIN), is(5, 0)], Some(reason)),
    ] {
        let verdict = prove(&semantics, &[&signed], &assumptions, &nothing);
        match expected {
            Some(expected) => assert_eq!(undefined(&verdict), (0, expected)),
            None => assert_eq!(verdict, Verdict::Proved),
        }
    }

    // A copy has the requirement too. A claim needs every sequence that it uses.
    let mut copy = one.clone();
    let same = equal(value(&mut copy, &x(3)), value(&mut one, &x(3)));
    let empty = semantics.sequence();
    let verdict = prove(&semantics, &[&empty, &copy, &one], &[], &same);
    assert_eq!(undefined(&verdict), (0, reason));
    assert!(matches!(verdict, Verdict::Broken { sequence: 1, .. }));
    let assumption = [is_not_0(start(5))];
    let verdict = prove(&semantics, &[&copy, &one], &assumption, &same);
    assert_eq!(verdict, Verdict::Proved);
    for missing in [&one, &copy] {
        let verdict = semantics.prove(&[&empty, missing], &assumption, &same, LIMIT);
        assert!(verdict.unwrap_err().contains("a sequence that is not in"));
    }
    // Nor may a claim assume that the instruction is defined.
    let holds = [one.requirements()[0].holds.clone()];
    let verdict = semantics.prove(&[&one], &holds, &nothing, LIMIT);
    assert!(verdict.is_err());
}

/// The distance of Lanai's shifts is from -31 to 31.
#[test]
fn a_shift_needs_a_small_distance() {
    let (machine, abi) = (isa_lanai::machine(), isa_lanai::abi::abi());
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let semantics = Semantics::new(&model);
    let nothing = bool_const(true);
    let reason = "the shift amount in Rs2 is not from -31 to 31";
    let mut sequence = semantics.sequence();
    push(&model, &mut sequence, "SH_R", &[x(6), x(7), x(8)]);
    let verdict = prove(&semantics, &[&sequence], &[], &nothing);
    assert_eq!(undefined(&verdict), (0, reason));
    let distance = read_register(x(7), 32);
    for (number, is_defined) in [(31, true), (-31, true), (32, false), (-32, false)] {
        let number = constant(number as u32 as u128, 32);
        let assumption = [equal(distance.clone(), number)];
        let verdict = prove(&semantics, &[&sequence], &assumption, &nothing);
        match is_defined {
            true => assert_eq!(verdict, Verdict::Proved),
            false => assert_eq!(undefined(&verdict), (0, reason)),
        }
    }

    for (mask, is_defined) in [(31, true), (63, false)] {
        let mut sequence = semantics.sequence();
        push(&model, &mut sequence, "SLI", &[constant(mask, 21), x(9)]);
        push(&model, &mut sequence, "AND_R", &[x(7), x(9), x(9)]);
        push(&model, &mut sequence, "SH_R", &[x(6), x(9), x(8)]);
        let shifted = value(&mut sequence, &x(8));
        let masked = and_expr(distance.clone(), constant(31, 32));
        let expected = shift_left(read_register(x(6), 32), masked);
        let conclusion = equal(shifted, expected);
        let verdict = prove(&semantics, &[&sequence], &[], &conclusion);
        match is_defined {
            true => assert_eq!(verdict, Verdict::Proved),
            false => assert_eq!(undefined(&verdict), (2, reason)),
        }
    }
}

/// ARM's `ldm` that updates a base from its own list, for which its operands
/// decide, or that goes on at address 0 after the end of memory, for which the
/// state does.
fn check_that_a_list_lacks_its_base(model: &TargetModel) {
    let semantics = Semantics::new(model);
    let nothing = bool_const(true);
    let reason = "it updates the base register and also loads it";
    let form = &model.syntax.forms[form_index(model, "LDM_WB")];
    let names: Vec<_> = form.operands.iter().map(|o| &*o.operand.name).collect();
    assert_eq!(names, ["rn", "list"]);
    let list = constant(0b110, form.operands[1].bits.len() as u16);
    let unknown = semantics.unknown(0, 4);
    let not = |number| differ(&unknown, &constant(number, 4));
    let is_1 = equal(unknown.clone(), constant(1, 4));
    for (base, assumptions, is_defined) in [
        (unknown.clone(), vec![], false),
        (unknown.clone(), vec![not(1)], false),
        (unknown.clone(), vec![is_1], false),
        (unknown.clone(), vec![not(1), not(2)], true),
        (constant(3, 4), vec![], true),
        (constant(1, 4), vec![], false),
        (constant(2, 4), vec![], false),
    ] {
        let mut before = semantics.sequence();
        // The PC cannot be the base.
        let mut all = vec![differ(&base, &constant(15, 4))];
        let address = value(&mut before, &base);
        all.push(is_aligned(address.clone()));
        all.extend(assumptions);
        let mut sequence = semantics.sequence();
        push(model, &mut sequence, "LDM_WB", &[base, list.clone()]);
        let without_limit = prove(&semantics, &[&before, &sequence], &all, &nothing);
        // The last word is at the base plus 4.
        let last = constant(0xffff_fffc, 32);
        all.push(unsigned_less_than(address, last));
        let verdict = prove(&semantics, &[&before, &sequence], &all, &nothing);
        match is_defined {
            true => {
                assert_eq!(verdict, Verdict::Proved);
                let reason = "it runs over the top of the address space";
                assert_eq!(undefined(&without_limit), (0, reason));
            }
            false => assert_eq!(undefined(&verdict), (0, reason)),
        }
    }
}

/// How often each answer came up for random claims.
#[derive(Debug, Default)]
struct Seen {
    proved: usize,
    refuted: usize,
    broken: HashMap<RequirementKind, usize>,
    undecided: usize,
    /// Those of the above about sequences with a form that needs registers to
    /// differ. Only broken ones for which this form cannot be encoded count.
    distinct: [usize; 3],
}

/// A value that the instructions have as an operand.
#[derive(Clone)]
struct Slot {
    unknown: Expr,
    width: u16,
    is_register: bool,
}

/// Asks random claims about short random sequences, most of which access memory.
struct Asker<'m> {
    model: &'m TargetModel<'m>,
    semantics: &'m Semantics<'m>,
    checker: Checker<'m>,
    /// Numbers of the registers that a compiler can choose, and their width.
    usable: Vec<u8>,
    width: u16,
    /// Forms to choose from.
    accesses: Vec<usize>,
    /// Those that need registers to differ.
    distinct: Vec<usize>,
    all: Vec<usize>,
    seen: Seen,
}

/// What a run does: the state after it, or the instruction that breaks a
/// requirement.
type Run<'m> = Result<TestState<'m>, (usize, RequirementKind)>;

impl<'m> Asker<'m> {
    fn new(model: &'m TargetModel<'m>, semantics: &'m Semantics<'m>, seed: u64) -> Self {
        let forms = &model.syntax.forms;
        let all = (0..forms.len()).filter(|&f| forms[f].form.side_effects.is_none());
        let all: Vec<_> = all.collect();
        let accesses = all.iter().copied().filter(|&form| {
            let facts = &model.instructions[form];
            !facts.memory.is_empty() && facts.transfer.is_none()
        });
        let distinct = all.iter().copied();
        let distinct = distinct.filter(|&form| !model.syntax.forms[form].distinct.is_empty());
        let registers = model.machine.isa.registers.iter();
        let usable = registers.filter(|register| model.is_allocatable(**register));
        let usable: Vec<_> = usable.collect();
        Self {
            model,
            semantics,
            checker: Checker {
                model,
                rng: StdRng::seed_from_u64(seed),
            },
            usable: usable.iter().map(|r| r.identifier).collect(),
            width: usable[0].identifier_width.into(),
            accesses: accesses.collect(),
            distinct: distinct.collect(),
            all,
            seen: Seen::default(),
        }
    }

    /// Raw operands of a form: constants, new unknown values and earlier ones.
    fn operands(&mut self, form: usize, slots: &mut Vec<Slot>) -> Vec<Expr> {
        let valid = self.checker.operands(form);
        let operands = &self.model.syntax.forms[form].operands;
        let operands = operands.iter().zip(valid).map(|(operand, valid)| {
            let width = operand.bits.len() as u16;
            let is_register = match operand.operand.kind {
                OperandKind::Register => true,
                OperandKind::Immediate { .. } | OperandKind::SignMagnitude => false,
                // Many numbers are not encodings of the others.
                _ => return constant(operand.encode(valid).unwrap().into(), width),
            };
            let alike = slots.iter();
            let alike = alike.filter(|s| (s.width, s.is_register) == (width, is_register));
            let alike: Vec<_> = alike.collect();
            match self.checker.rng.random_range(0..6) {
                0..=2 if !alike.is_empty() => {
                    let slot = alike.choose(&mut self.checker.rng).unwrap();
                    slot.unknown.clone()
                }
                3 if is_register => constant(operand.encode(valid).unwrap().into(), width),
                3 | 4 if !is_register => {
                    let small = *[0, 0, 4, 8, 1, 2].choose(&mut self.checker.rng).unwrap();
                    constant(small & ((1 << width) - 1), width)
                }
                _ => {
                    let unknown = self.semantics.unknown(slots.len() as u16, width);
                    slots.push(Slot {
                        unknown: unknown.clone(),
                        width,
                        is_register,
                    });
                    unknown
                }
            }
        });
        operands.collect()
    }

    /// Runs the instructions. The evaluator calculates their operands.
    fn run(
        &self,
        steps: &[(usize, Vec<Expr>)],
        sequence: &Sequence,
        before: &Before<'m>,
    ) -> Run<'m> {
        let mut state = before.state.clone();
        for (index, (form, operands)) in steps.iter().enumerate() {
            let raw = operands.iter().map(|e| self.evaluate(e, before) as u64);
            let step = Step {
                form: *form,
                raw: raw.collect(),
            };
            // In an example, these matter as much as the state before.
            state.set_answers(&before.left(sequence, index));
            let writes = step.writes(self.model, &state);
            let writes = writes.map_err(|broken| (index, broken))?;
            let jumps = state.step(&writes, self.model.instructions[*form].size);
            if jumps && index + 1 < steps.len() {
                return Err((index, RequirementKind::Continues));
            }
        }
        Ok(state)
    }

    fn evaluate(&self, expr: &Expr, state: &impl ReadState) -> u128 {
        let order = self.model.machine.data_endianness;
        evaluate_with_endianness(expr, state, order).unwrap().value
    }

    /// The first register operands name different registers if `differ` is true.
    /// Else they often name the same.
    fn state(&mut self, slots: &[Slot], unit: i64, differ: bool) -> Before<'m> {
        let mut registers = self.usable.clone();
        let rng = &mut self.checker.rng;
        let mut before = Before::new(TestState::close(self.model, unit, rng));
        registers.shuffle(rng);
        registers.truncate(if differ { usize::MAX } else { 3 });
        let mut next = registers.iter().cycle();
        for slot in slots {
            let raw = match slot.is_register {
                true if differ => (*next.next().unwrap()).into(),
                true => (*registers.choose(rng).unwrap()).into(),
                false if rng.random_ratio(1, 4) => rng.random(),
                false => (rng.random_range(-4..=4) * unit) as u32,
            };
            let mask = (1 << slot.width) - 1;
            before.set(&slot.unknown, u128::from(raw) & mask);
        }
        before
    }

    /// Asks about one sequence, and about what it leaves in one place.
    fn round(&mut self) {
        let mut slots = vec![];
        let steps = (0..self.checker.rng.random_range(2..=4)).map(|_| {
            let forms = match self.checker.rng.random_range(0..6) {
                0 if !self.distinct.is_empty() => &self.distinct,
                0..=4 if !self.accesses.is_empty() => &self.accesses,
                _ => &self.all,
            };
            let form = *forms.choose(&mut self.checker.rng).unwrap();
            (form, self.operands(form, &mut slots))
        });
        let mut steps: Vec<_> = steps.collect();
        // The state before, which claims are about.
        let mut sequence = self.semantics.sequence();
        let width = self.width;
        let registers = slots.iter().filter(|s| s.is_register && s.width <= width);
        let registers = registers.map(|slot| {
            // Short operands name only the first registers.
            let selector = match slot.width < width {
                true => zero_extend(slot.unknown.clone(), width),
                false => slot.unknown.clone(),
            };
            let before = value(&mut sequence, &selector);
            (selector, before)
        });
        let registers: Vec<_> = registers.collect();
        let Some((target, _)) = registers.choose(&mut self.checker.rng).cloned() else {
            return;
        };
        let (_, base) = registers.choose(&mut self.checker.rng).unwrap().clone();
        let address = add(base, constant(self.checker.rng.random_range(0..4), 32));
        let bytes = *[1, 2, 4].choose(&mut self.checker.rng).unwrap();
        // Without any of these, most sequences break a requirement or do nothing
        // that is easy to describe.
        let mut assumptions = vec![];
        if self.checker.rng.random_ratio(7, 8) {
            let usable = |register: &Expr| {
                let numbers = self.usable.iter().map(|n| constant((*n).into(), width));
                let named = numbers.map(|number| equal(register.clone(), number));
                named.reduce(or_expr).unwrap()
            };
            assumptions.extend(registers.iter().map(|(register, _)| usable(register)));
        }
        if self.checker.rng.random_ratio(3, 4) {
            let numbers = slots.iter().filter(|s| !s.is_register && s.width > 1);
            let numbers = numbers.map(|slot| &slot.unknown);
            let words = registers.iter().map(|(_, value)| value).chain(numbers);
            assumptions.extend(words.map(|word| is_aligned(word.clone())));
        }
        // Many forms need registers to differ, and are no instruction otherwise.
        let all_differ = self.checker.rng.random_ratio(3, 4);
        if all_differ {
            for (index, (a, _)) in registers.iter().enumerate() {
                assumptions.extend(registers[..index].iter().map(|(b, _)| differ(a, b)));
            }
        }

        let known = [
            read_memory(address.clone(), 8 * bytes),
            read_memory(address.clone(), 32),
        ];
        // Constant operands that the ISA does not allow are refused at once.
        steps.retain(|(form, operands)| sequence.push(*form, operands).is_ok());
        let has_distinct = steps.iter().any(|(form, _)| self.distinct.contains(form));
        let in_memory = self.checker.rng.random();
        let observed = match in_memory {
            true => zero_extend(sequence.memory(&address, bytes).unwrap(), 32),
            false => value(&mut sequence, &target),
        };
        let mut candidates = vec![constant(0, 32), known[1].clone()];
        candidates.push(zero_extend(known[0].clone(), 32));
        for (_, before) in &registers {
            let part = |high, low| extract(before.clone(), high, low);
            candidates.extend([
                before.clone(),
                zero_extend(part(7, 0), 32),
                zero_extend(part(31, 24), 32),
                zero_extend(part(15, 0), 32),
                sign_extend(part(15, 0), 32),
            ]);
        }

        // What a real run leaves in this place.
        let outcome = |asker: &Self, before: &Before<'m>, after: TestState<'m>| {
            let start = sequence.in_state(before).unwrap();
            let after = Before::new(after);
            let place = match in_memory {
                true => zero_extend(
                    read_memory(constant(asker.evaluate(&address, &start), 32), 8 * bytes),
                    32,
                ),
                false => read_register(constant(asker.evaluate(&target, before), width), 32),
            };
            asker.evaluate(&place, &after)
        };
        let mut runs = vec![];
        for index in 0..200 {
            let mut before = self.state(&slots, if index % 8 == 0 { 1 } else { 4 }, all_differ);
            before.fill_unknown(&sequence, &mut self.checker.rng);
            let start = sequence.in_state(&before).unwrap();
            if assumptions.iter().all(|a| self.evaluate(a, &start) == 1) {
                let run = self.run(&steps, &sequence, &before);
                let run = run.map(|after| outcome(self, &before, after));
                runs.push((before, run));
            }
        }
        if runs.len() < 5 {
            return;
        }
        for candidate in candidates {
            let agrees = |asker: &Self, before: &Before<'m>, outcome: u128| {
                let start = sequence.in_state(before).unwrap();
                asker.evaluate(&candidate, &start) == outcome
            };
            let good = runs.iter();
            let good =
                good.filter(|(b, run)| run.as_ref().is_ok_and(|after| agrees(self, b, *after)));
            let good = good.count();
            // Most others are clearly wrong.
            if 4 * good < runs.len() && self.checker.rng.random_ratio(19, 20) {
                continue;
            }
            let conclusion = equal(observed.clone(), candidate.clone());
            let limit = Duration::from_secs(5);
            let verdict = self
                .semantics
                .prove(&[&sequence], &assumptions, &conclusion, limit);
            let text = || {
                let names = steps
                    .iter()
                    .map(|(form, operands)| (&self.model.syntax.forms[*form].form.name, operands));
                format!("{conclusion:?} after {:?}", names.collect::<Vec<_>>())
            };
            let mut replay = |example| {
                // The example lacks what the claim does not depend on.
                let mut before = self.state(&slots, 1, all_differ);
                before.set_example(self.model, example);
                before.fill_unknown(&sequence, &mut self.checker.rng);
                let run = self.run(&steps, &sequence, &before);
                (run.map(|after| outcome(self, &before, after)), before)
            };
            match verdict.unwrap() {
                Verdict::Proved => {
                    assert_eq!(good, runs.len(), "a wrong proof of {}", text());
                    self.seen.proved += 1;
                    self.seen.distinct[0] += usize::from(has_distinct);
                }
                Verdict::Refuted(example) => {
                    let (run, before) = replay(&example);
                    let run = run.unwrap_or_else(|broken| panic!("{broken:?} in {}", text()));
                    assert!(
                        !agrees(self, &before, run),
                        "a wrong example for {}",
                        text()
                    );
                    self.seen.refuted += 1;
                    self.seen.distinct[1] += usize::from(has_distinct);
                }
                Verdict::Broken {
                    requirement,
                    example,
                    ..
                } => {
                    let (run, _) = replay(&example);
                    let expected = (requirement.instruction, requirement.kind.clone());
                    assert_eq!(run, Err(expected), "{}", text());
                    let (form, _) = &steps[requirement.instruction];
                    let is_distinct = requirement.kind == RequirementKind::Encodable
                        && self.distinct.contains(form);
                    self.seen.distinct[2] += usize::from(is_distinct);
                    *self.seen.broken.entry(requirement.kind).or_default() += 1;
                    // It is the same for all conclusions.
                    return;
                }
                Verdict::Contradiction => panic!("{} runs of {}", runs.len(), text()),
                Verdict::Unknown { .. } => self.seen.undecided += 1,
            }
        }
    }
}

/// The compiler can put two equal values in one register, but not two others.
#[test]
fn placed_values_are_in_their_registers() {
    let (machine, abi) = (isa_arm::machine(), isa_arm::abi::aapcs32());
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let semantics = Semantics::new(&model);
    let [a, b, sum] = [0, 1, 2].map(|number| semantics.unknown(number, 4));
    let [first, second, address] = [3, 4, 5].map(|number| semantics.unknown(number, 32));
    let not_pc = [&a, &b, &sum].map(|register| differ(register, &constant(15, 4)));
    let add_form = form_index(&model, "ADD_R");
    let r0 = constant(0, 4);
    let mut sequence = {
        let mut sequence = semantics.sequence();
        // A mistake in what comes before must not hide, so this uses it.
        sequence
            .push(add_form, &[r0.clone(), a.clone(), a.clone()])
            .unwrap();
        let values = [(a.clone(), first.clone()), (b.clone(), second.clone())];
        sequence.place(&address, &values).unwrap();
        assert_eq!(
            sequence.register_writes().len(),
            1,
            "only instructions write"
        );
        sequence
            .push(add_form, &[sum.clone(), a.clone(), b.clone()])
            .unwrap();
        sequence
    };
    let ask = |sequence: &Sequence, assumptions: &[Expr], conclusion: &Expr| {
        prove(&semantics, &[sequence], assumptions, conclusion)
    };
    let result = value(&mut sequence, &sum);
    let is_sum = equal(result, add(first.clone(), second.clone()));
    assert_eq!(ask(&sequence, &not_pc, &is_sum), Verdict::Proved);
    // The address is unknown, and the next one follows it.
    let next = equal(
        sequence.next_address(),
        add(address.clone(), constant(4, 32)),
    );
    assert_eq!(ask(&sequence, &not_pc, &next), Verdict::Proved);
    // Neither the registers nor the values have to differ, or to be equal.
    let same_register = equal(a.clone(), b.clone());
    let same_value = equal(first.clone(), second.clone());
    for wrong in [&same_register, &same_value] {
        for wrong in [wrong.clone(), not_expr(wrong.clone())] {
            assert!(is_refuted(&ask(&sequence, &not_pc, &wrong)), "{wrong:?}");
        }
    }
    let agree = or_expr(not_expr(same_register.clone()), same_value.clone());
    assert_eq!(ask(&sequence, &not_pc, &agree), Verdict::Proved);
    // Without different registers, this can never happen.
    let impossible = [&not_pc[..], &[same_register, not_expr(same_value)]].concat();
    let verdict = ask(&sequence, &impossible, &is_sum);
    assert_eq!(verdict, Verdict::Contradiction);
    // Another register keeps what the instruction before has left there.
    let mut start = semantics.sequence();
    let before = value(&mut start, &a);
    let doubled = add(before.clone(), before);
    let kept = equal(value(&mut sequence, &r0), doubled);
    let others = [&a, &b, &sum].map(|register| differ(register, &r0));
    let assumptions = [&not_pc[..], &others].concat();
    let ask_both =
        |assumptions: &[Expr]| prove(&semantics, &[&start, &sequence], assumptions, &kept);
    assert_eq!(ask_both(&assumptions), Verdict::Proved);
    assert!(is_refuted(&ask_both(&not_pc)));

    // A value in the PC would be a jump.
    let verdict = ask(&sequence, &not_pc[1..], &bool_const(true));
    assert!(
        matches!(&verdict, Verdict::Broken { requirement, .. }
            if requirement.kind == RequirementKind::Placed),
        "{verdict:?}"
    );
    // The instruction before must not jump either.
    let mut sequence = semantics.sequence();
    push(&model, &mut sequence, "BX", std::slice::from_ref(&r0));
    sequence.place(&address, &[]).unwrap();
    push(
        &model,
        &mut sequence,
        "ADD_R",
        &[r0.clone(), r0.clone(), r0.clone()],
    );
    let verdict = ask(&sequence, &[], &bool_const(true));
    assert!(
        matches!(&verdict, Verdict::Broken { requirement, .. }
            if requirement.kind == RequirementKind::Continues),
        "{verdict:?}"
    );

    let mut sequence = semantics.sequence();
    let short = constant(0, 16);
    assert!(sequence.place(&short, &[]).is_err());
    assert!(sequence.place(&address, &[(a.clone(), short)]).is_err());
}

/// What an instruction calculates in an undefined case means nothing. So it must
/// not show that this case is impossible.
#[test]
fn placed_values_do_not_hide_an_undefined_case() {
    let (machine, abi) = (isa_or1k::machine(), isa_or1k::abi::abi());
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let semantics = Semantics::new(&model);
    let mut sequence = semantics.sequence();
    push(&model, &mut sequence, "DIV", &[x(3), x(4), x(5)]);
    // The specification gives another quotient for a division by 0.
    let quotient = value(&mut sequence, &x(3));
    let values = [(x(6), quotient), (x(6), constant(5, 32))];
    let address = semantics.unknown(0, 32);
    sequence.place(&address, &values).unwrap();
    let verdict = prove(&semantics, &[&sequence], &[], &bool_const(true));
    assert_eq!(undefined(&verdict), (0, "the divisor in rB is 0"));
}

/// The compiler can also change flags before an instruction.
#[test]
fn placed_flags_replace_what_an_instruction_wrote() {
    let (machine, abi) = (isa_lanai::machine(), isa_lanai::abi::abi());
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let semantics = Semantics::new(&model);
    let flag = |name: &str| {
        let mut roles = abi.registers.roles.iter();
        let register = roles.find(|role| role.name == name).unwrap().register;
        constant(register.identifier.into(), register.identifier_width.into())
    };
    let [carry, zero] = ["sr_c", "sr_z"].map(flag);
    let address = semantics.unknown(0, 32);
    let chosen = semantics.unknown(1, 1);
    let mut sequence = semantics.sequence();
    // This sets both flags.
    push(&model, &mut sequence, "SUBS_R", &[x(0), x(0), x(0)]);
    let values = [(carry.clone(), chosen.clone()), (x(5), constant(7, 32))];
    sequence.place(&address, &values).unwrap();
    let is_placed = equal(sequence.register(&carry, 1).unwrap(), chosen);
    let is_kept = equal(sequence.register(&zero, 1).unwrap(), constant(1, 1));
    let is_seven = equal(value(&mut sequence, &x(5)), constant(7, 32));
    for holds in [is_placed, is_kept, is_seven] {
        let verdict = prove(&semantics, &[&sequence], &[], &holds);
        assert_eq!(verdict, Verdict::Proved);
    }
    let is_set = equal(sequence.register(&carry, 1).unwrap(), constant(1, 1));
    let verdict = prove(&semantics, &[&sequence], &[], &is_set);
    assert!(is_refuted(&verdict), "{verdict:?}");

    // A flag holds no number, and a register no single bit.
    let bit = constant(1, 1);
    for (register, value) in [(carry, constant(1, 32)), (x(5), bit)] {
        assert!(sequence.place(&address, &[(register, value)]).is_err());
    }
}

/// LLVM never writes Lanai's `or` with a high half of 0, because it writes the same
/// constant in another way. The linker can still put a 0 there.
#[test]
fn the_linker_fills_operands_without_regard_for_their_text() {
    let (machine, abi) = (isa_lanai::machine(), isa_lanai::abi::abi());
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let semantics = Semantics::new(&model);
    let half = semantics.unknown(0, 16);
    let register = semantics.unknown(1, 5);
    let ask = |linked: &[usize], assumptions: &[Expr], destination: &Expr| {
        let mut sequence = semantics.sequence();
        let form = form_index(&model, "OR_RI_HI");
        let operands = [x(0), half.clone(), destination.clone()];
        sequence.push_linked(form, &operands, linked).unwrap();
        let result = value(&mut sequence, &x(9));
        let is_half = equal(result, concat([half.clone(), constant(0, 16)]));
        prove(&semantics, &[&sequence], assumptions, &is_half)
    };
    let is_not_encodable = |verdict: Verdict| {
        matches!(verdict, Verdict::Broken { requirement, .. }
            if requirement.kind == RequirementKind::Encodable)
    };
    assert!(is_not_encodable(ask(&[], &[], &x(9))));
    let is_other = differ(&half, &constant(0, 16));
    assert_eq!(ask(&[], &[is_other], &x(9)), Verdict::Proved);
    assert_eq!(ask(&[1], &[], &x(9)), Verdict::Proved);
    // The other operands are as limited as before.
    assert!(is_not_encodable(ask(&[2], &[], &x(9))));
    let mut sequence = semantics.sequence();
    let form = form_index(&model, "OR_RI_HI");
    let operands = [x(0), constant(0, 16), register];
    assert!(sequence.push(form, &operands).is_err());
}

fn check(machine: Machine, abi: Abi, rounds: usize) {
    check_claims(&TargetModel::derive(&machine, &abi).unwrap(), rounds);
}

fn check_claims(model: &TargetModel, rounds: usize) {
    const THREADS: usize = 4;
    let seen = thread::scope(|scope| {
        let threads = (0..THREADS).map(|seed| {
            scope.spawn(move || {
                let semantics = Semantics::new(model);
                let mut asker = Asker::new(model, &semantics, seed as u64);
                (0..rounds / THREADS).for_each(|_| asker.round());
                asker.seen
            })
        });
        let threads: Vec<_> = threads.collect();
        threads
            .into_iter()
            .map(|t| t.join().unwrap())
            .collect::<Vec<_>>()
    });
    let sum = |count: fn(&Seen) -> usize| seen.iter().map(count).sum::<usize>();
    assert!(sum(|s| s.proved) > 10, "{seen:?}");
    assert!(sum(|s| s.refuted) > 10, "{seen:?}");
    assert!(sum(|s| s.broken.values().sum()) > 5, "{seen:?}");
    assert!(sum(|s| s.undecided) < 10, "{seen:?}");
    let mut forms = model.syntax.forms.iter();
    if forms.any(|form| !form.distinct.is_empty()) {
        assert!(sum(|s| s.distinct[0]) > 0, "{seen:?}");
        assert!(sum(|s| s.distinct[1]) > 5, "{seen:?}");
        assert!(sum(|s| s.distinct[2]) > 5, "{seen:?}");
    }
}

#[test]
fn rv32im() {
    for strict in [true, false] {
        let mut machine = isa_riscv::machine();
        machine.strict_alignment = strict;
        check(machine, isa_riscv::abi::ilp32(), 200);
    }
}

#[test]
fn or1k() {
    check(isa_or1k::machine(), isa_or1k::abi::abi(), 200);
}

#[test]
fn lanai() {
    check(isa_lanai::machine(), isa_lanai::abi::abi(), 600);
}

#[test]
fn arm() {
    let (machine, abi) = (isa_arm::machine(), isa_arm::abi::aapcs32());
    // This takes most of the time, so do it once.
    let model = TargetModel::derive(&machine, &abi).unwrap();
    check_that_the_pc_moves_on(&model);
    check_that_registers_must_differ(&model);
    check_that_a_list_lacks_its_base(&model);
    check_claims(&model, 1000);
}

#[test]
fn toys() {
    for (machine, abi) in toy_isas::all() {
        check(machine, abi, 400);
    }
}

/// These two allow unaligned accesses.
#[test]
fn toys_with_rare_features() {
    for Target { machine, abi } in [stack16(), slots2()] {
        check(machine, abi, 200);
    }
}
