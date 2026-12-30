//! What an operand can hold must be the same for known constants, which the
//! compiler and the tester use, and for unknown ones, which the solver sees.
use std::{collections::HashMap, time::Duration};

use cli::{targets, with_model};
use isa_spec::{
    claim::{Answer, Claim},
    evaluator::evaluate,
    instruction_semantics::{
        Expr, constant, equal, extract, read_register, signed_less_than, unsigned_less_than,
    },
    machine::Endianness,
    semantic_matching::{BitWord, MachineState},
    syntax::{NEGATIVE_ZERO, OperandKind, ResolvedOperand},
};
use model::{
    TargetModel,
    conditions::{both, either, negate},
};
use rand::{RngExt, SeedableRng, rngs::StdRng};
use rules::{
    Node, Operand, Rule, RuleSet,
    fits::fitted,
    number::{Constants, Number, NumberOperator, Unknowns},
    select::operand_value,
};

const NAMES: [&str; 2] = ["high", "low"];

/// The values of the constants, as expressions and in a state.
fn unknowns() -> Unknowns {
    let read = |index| read_register(constant(index, 8), 32);
    let named = NAMES.into_iter().zip(0..);
    named
        .map(|(name, index)| (name.into(), read(index)))
        .collect()
}

fn state(values: [i32; 2]) -> (Constants, MachineState) {
    let mut state = MachineState::default();
    for (index, value) in (0..).zip(values) {
        let value = BitWord::new((value as u32).into(), 32);
        state.registers.insert(index, value);
    }
    let named = NAMES.map(String::from).into_iter();
    (named.zip(values.map(i64::from)).collect(), state)
}

fn binary(operator: NumberOperator, a: Number, b: Number) -> Number {
    Number::Binary(operator, Box::new(a), Box::new(b))
}

/// Any 64-bit number, from two constants.
fn whole() -> Number {
    let [high, low] = NAMES.map(|name| Number::Constant(name.into()));
    let high = binary(NumberOperator::ShiftLeft, high, Number::Literal(32));
    let low = Number::Extend {
        signed: false,
        bits: 32,
        number: Box::new(low),
    };
    binary(NumberOperator::Or, high, low)
}

/// Numbers around everything that the operand can hold, and others.
fn numbers(operand: &ResolvedOperand, prefix: &str, rng: &mut StdRng) -> Vec<i64> {
    let width = operand.bits.len();
    let last = (1u64 << width) - 1;
    let half = 1u64 << (width - 1);
    let mut raw = vec![0, 1, 2, 3, half - 1, half, half + 1, last - 1, last];
    raw.extend((0..12).map(|_| rng.random::<u64>()));
    let raw = raw.into_iter().map(|raw| raw & last);
    let held = raw.filter_map(|raw| operand.decode(raw).ok());
    let mut around: Vec<i64> = held.collect();
    if let OperandKind::Names(names) = &operand.operand.kind {
        let texts = names
            .iter()
            .filter_map(|(_, text)| text.strip_prefix(prefix));
        around.extend(texts.filter_map(|text| text.parse::<i64>().ok()));
    }
    around.extend([0, 1 << 31, 1 << 32, 1 << width, NEGATIVE_ZERO]);
    let step = 1i64 << operand.operand.low_zeros;
    let mut numbers = vec![];
    for number in around {
        for distance in [0, 1, -1, step, -step] {
            let near = number.wrapping_add(distance);
            // The same for the compiler, except the last three.
            numbers.extend([near, near as u32 as i64, near as i32 as i64]);
            numbers.extend([near.wrapping_add(1 << 32), near.wrapping_neg(), !near]);
        }
    }
    numbers.extend((0..8).map(|_| i64::from(rng.random::<i32>())));
    numbers.extend((0..8).map(|_| rng.random::<i64>()));
    numbers.sort();
    numbers.dedup();
    numbers
}

/// Compares both answers. Counts the numbers that do not fit and those that do.
fn compare(model: &TargetModel) -> HashMap<String, [usize; 2]> {
    let mut rng = StdRng::seed_from_u64(1);
    let mut counts = HashMap::<_, [usize; 2]>::new();
    let constants = unknowns();
    for (form, resolved) in model.syntax.forms.iter().enumerate() {
        for (index, operand) in resolved.operands.iter().enumerate() {
            let numbers = numbers(operand, &model.syntax.syntax.immediate_prefix, &mut rng);
            let kind = format!("{:?}", operand.operand.kind);
            let kind = kind.split([' ', '(']).next().unwrap();
            let wrap: [fn(Number) -> Operand; 2] = [Operand::Number, Operand::Named];
            for (wrap, spelling) in wrap.into_iter().zip(["", " by name"]) {
                let unknown = fitted(model, form, index, &wrap(whole()), &constants).unwrap();
                let count = counts.entry(format!("{kind}{spelling}")).or_default();
                for &number in &numbers {
                    let what = || format!("{} {}: {number}", resolved.form.name, index);
                    let value = |value| operand_value(model, form, index, &value, &state([0; 2]).0);
                    let known = value(wrap(Number::Literal(number))).unwrap();
                    let (named, state) = state([(number >> 32) as i32, number as i32]);
                    assert_eq!(whole().evaluate(&named), Ok(number));
                    let fits = evaluate(&unknown.fits, &state).unwrap();
                    assert_eq!(fits, BitWord::bool(known.is_some()), "{}", what());
                    count[usize::from(known.is_some())] += 1;
                    let literal = wrap(Number::Literal(number));
                    let literal = fitted(model, form, index, &literal, &constants).unwrap();
                    assert_eq!(evaluate(&literal.fits, &state), Ok(fits), "{}", what());
                    if let Some(known) = known {
                        let width = operand.bits.len() as u16;
                        let bits = operand.encode(known).unwrap();
                        let bits = Ok(BitWord::new(bits.into(), width));
                        assert_eq!(evaluate(&unknown.bits, &state), bits, "{}", what());
                        assert_eq!(evaluate(&literal.bits, &state), bits, "{}", what());
                    }
                }
            }
        }
    }
    counts
}

/// Every operand of every form of every ISA.
#[test]
fn known_and_unknown_constants_agree() {
    let targets = targets();
    let counts = std::thread::scope(|scope| {
        let compare = |isa| with_model(isa, |model, _| Ok(compare(model))).unwrap();
        let names = targets.iter().map(|(machine, _)| &*machine.name);
        let runs: Vec<_> = names.map(|isa| scope.spawn(move || compare(isa))).collect();
        assert_eq!(runs.len(), 8);
        let mut all = HashMap::<_, [usize; 2]>::new();
        for (kind, [out, fit]) in runs.into_iter().flat_map(|run| run.join().unwrap()) {
            let count = all.entry(kind).or_default();
            *count = [count[0] + out, count[1] + fit];
        }
        all
    });
    println!("{counts:?}");
    for kind in [
        "Immediate",
        "OnesElsewhere",
        "PcRelative",
        "SignMagnitude",
        "Rotated",
        "ExplicitRotation",
        "RegisterList",
        "Names",
        "Names by name",
    ] {
        assert!(counts[kind].iter().all(|count| *count > 20), "{kind}");
    }
}

const OPERATORS: [NumberOperator; 16] = {
    use NumberOperator::*;
    [
        Add,
        Subtract,
        Multiply,
        And,
        Or,
        Xor,
        ShiftLeft,
        ShiftRight,
        Equal,
        NotEqual,
        Less,
        LessEqual,
        Greater,
        GreaterEqual,
        Both,
        Either,
    ]
};

fn random_number(rng: &mut StdRng, depth: usize) -> Number {
    let small = [0, 1, -1, 3, 31, 63, 64, 1 << 40];
    let number = |rng: &mut _| Box::new(random_number(rng, depth - 1));
    match rng.random_range(0..8) {
        _ if depth == 0 => match rng.random_range(0..3) {
            2 => Number::Literal(small[rng.random_range(0..small.len())]),
            index => Number::Constant(NAMES[index].into()),
        },
        0 => Number::Negate(number(rng)),
        1 => Number::Not(number(rng)),
        2 => Number::Extend {
            signed: rng.random(),
            bits: rng.random_range(1..=64),
            number: number(rng),
        },
        _ => {
            let operator = OPERATORS[rng.random_range(0..OPERATORS.len())];
            Number::Binary(operator, number(rng), number(rng))
        }
    }
}

#[test]
fn calculations_agree() {
    let mut rng = StdRng::seed_from_u64(1);
    let mut counts = [0; 2];
    for _ in 0..5000 {
        let depth = rng.random_range(0..4);
        let number = random_number(&mut rng, depth);
        let unknown = number.calculated(&unknowns()).unwrap();
        for _ in 0..8 {
            let mut constant = || match rng.random_range(0..3) {
                0 => rng.random(),
                1 => rng.random_range(-2..66),
                _ => 1 << rng.random_range(0..32),
            };
            let (constants, state) = state([constant(), constant()]);
            let known = number.evaluate(&constants);
            let is_valid = BitWord::bool(known.is_ok());
            assert_eq!(
                evaluate(&unknown.is_valid, &state),
                Ok(is_valid),
                "{number:?}"
            );
            counts[usize::from(known.is_ok())] += 1;
            if let Ok(known) = known {
                let known = BitWord::new((known as u64).into(), 64);
                assert_eq!(evaluate(&unknown.value, &state), Ok(known), "{number:?}");
            }
        }
    }
    assert!(counts.iter().all(|count| *count > 1000), "{counts:?}");
}

fn always(conclusion: &Expr) -> bool {
    let claim = Claim {
        definitions: &[],
        assumptions: &[],
        conclusion,
        data_endianness: Endianness::Little,
    };
    matches!(claim.check(Duration::from_secs(60)), Ok(Answer::AlwaysTrue))
}

/// The solver finds exactly the numbers that RISC-V's addition holds.
#[test]
fn the_solver_knows_the_limits_of_operands() {
    let constants = unknowns();
    let low = || constants["low"].clone();
    let value = Operand::Number(Number::Constant("low".into()));
    let fits = |isa: &str, form: &str, name: &str, operand: &Operand| {
        with_model(isa, |model, _| {
            let mut forms = model.syntax.forms.iter();
            let form = forms.position(|f| f.form.name == form).unwrap();
            let mut operands = model.syntax.forms[form].operands.iter();
            let index = operands.position(|o| o.operand.name == name).unwrap();
            Ok(fitted(model, form, index, operand, &constants))
        })
        .unwrap()
    };
    let addi = fits("rv32im", "ADDI", "imm", &value).unwrap();
    let minimum = constant(-2048i32 as u32 as u128, 32);
    let in_range = both(
        negate(signed_less_than(low(), minimum)),
        signed_less_than(low(), constant(2048, 32)),
    );
    assert!(always(&equal(addi.fits.clone(), in_range)));
    // The bits are right only where the number fits.
    let are_low = equal(addi.bits, extract(low(), 11, 0));
    assert!(!always(&are_low));
    assert!(always(&either(negate(addi.fits), are_low)));

    // A shift by 64 or more has no result, so it does not fit. The low 32 bits
    // of the others from 32 on are 0.
    let low_number = Number::Constant("low".into());
    let power = binary(NumberOperator::ShiftLeft, Number::Literal(1), low_number);
    let power = fits("rv32im", "ADDI", "imm", &Operand::Number(power)).unwrap();
    let below = |limit| unsigned_less_than(low(), constant(limit, 32));
    let has_result = either(below(11), both(negate(below(32)), below(64)));
    assert!(always(&equal(power.fits, has_result)));

    let register = Operand::Register {
        input: None,
        output: None,
    };
    let error = fits("rv32im", "ADDI", "imm", &register).unwrap_err();
    assert_eq!(error, "operand `imm` is not a number");
    let other = Operand::Number(Number::Constant("other".into()));
    let error = fits("rv32im", "ADDI", "imm", &other).unwrap_err();
    assert_eq!(error, "no value for the constant `other`");
}

/// Whether a rule applies must be the same for known and unknown constants, for
/// every rule that somebody wrote for an ISA.
#[test]
fn rules_apply_to_the_same_constants() {
    let directory = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/unproved-rules");
    std::thread::scope(|scope| {
        for (machine, _) in targets() {
            scope.spawn(move || {
                let isa = &*machine.name;
                let path = format!("{directory}/{isa}.rules");
                let text = std::fs::read_to_string(path).unwrap();
                with_model(isa, |model, _| {
                    let rules = RuleSet::parse(model, &text).unwrap();
                    let mut counts = [0; 2];
                    for rule in &rules.rules {
                        check_rule(model, rule, &mut counts);
                    }
                    assert!(counts.iter().all(|c| *c > 300), "{isa}: {counts:?}");
                    Ok(())
                })
                .unwrap();
            });
        }
    });
}

/// Counts how often the rule does not apply and does.
fn check_rule(model: &TargetModel, rule: &Rule, counts: &mut [usize; 2]) {
    let mut rng = StdRng::seed_from_u64(2);
    let mut names = vec![];
    rule.pattern.visit(&mut |node| {
        if let Node::Constant(name) = node {
            names.push(name.clone());
        }
    });
    let read = |index| read_register(constant(index, 8), 32);
    let unknown = names.iter().cloned().zip((0..).map(read)).collect();
    let applicability = rule.applicability(model, &unknown).unwrap();
    for _ in 0..if names.is_empty() { 1 } else { 100 } {
        let mut state = MachineState::default();
        let mut constants = Constants::new();
        for (index, name) in (0..).zip(&names) {
            let power = 1i32 << rng.random_range(0..32);
            let value: i32 = match rng.random_range(0..5) {
                0 => rng.random(),
                1 => rng.random_range(-40..40),
                2 => power.wrapping_add(rng.random_range(-2..3)),
                3 => power.wrapping_neg().wrapping_add(rng.random_range(-2..3)),
                _ => rng.random_range(0..256) << rng.random_range(0..32),
            };
            let word = BitWord::new((value as u32).into(), 32);
            state.registers.insert(index, word);
            constants.insert(name.clone(), value.into());
        }
        // The compiler does not use a rule if a calculation fails.
        let applies = rule.applies(model, &constants).unwrap_or(false);
        let unknown = evaluate(&applicability, &state);
        assert_eq!(
            unknown,
            Ok(BitWord::bool(applies)),
            "{} {constants:?}",
            rule.name
        );
        counts[usize::from(applies)] += 1;
    }
}
