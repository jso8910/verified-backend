//! Focused tests with extra rules in a separate toyshort compiler.
#[path = "common/random_number.rs"]
mod random_number;
#[path = "common/rule_queries.rs"]
mod rule_queries;
#[allow(dead_code)]
#[path = "mc/tools.rs"]
mod tools;

use std::{path::Path, time::Duration};

use cli::with_model;
use model::TargetModel;
use rand::{RngExt, SeedableRng, rngs::StdRng};
use rules::{
    Action, Operand, RuleSet,
    number::{Constants, Number, NumberOperator::*},
};

use random_number::{OPERATORS, binary, random_number};
use rule_queries::{Queries, expected_line};
use tools::Tools;

const ISA: &str = "toyshort";
const FORWARD: &str = "branch_eq_constant";
const OPPOSITE: &str = "branch_ne_constant";
const CONDITIONAL: &str = "test_branch_ne_zero";
/// Needs a register for the address, where the usual rule needs none.
const THROUGH_REGISTER: &str = "test_store_through_register";

fn constant() -> Number {
    Number::Constant("c".into())
}

/// Count operators in calculations that actually finish.
fn count(number: &Number, binary: &mut [usize; OPERATORS.len()], unary: &mut [usize; 4]) {
    match number {
        Number::Binary(op, left, right) => {
            binary[OPERATORS.iter().position(|other| other == op).unwrap()] += 1;
            count(left, binary, unary);
            count(right, binary, unary);
        }
        Number::Negate(inner) | Number::Not(inner) | Number::Extend { number: inner, .. } => {
            let index = match number {
                Number::Negate(_) => 0,
                Number::Not(_) => 1,
                Number::Extend { signed: true, .. } => 2,
                Number::Extend { signed: false, .. } => 3,
                _ => unreachable!(),
            };
            unary[index] += 1;
            count(inner, binary, unary);
        }
        Number::Constant(_) | Number::Literal(_) => {}
    }
}

fn calculation_rules(model: &TargetModel, set: &mut RuleSet) -> Queries {
    let templates = RuleSet::parse(
        model,
        "select test_condition\n  (value #c)\n  MOVI rd=$dst imm=c\n\
         select test_operand\n  (value #c)\n  MOVI rd=$part imm=c\n  ADDI rd=$part -> $dst imm=0\n",
    )
    .unwrap();
    let [condition, operand] = &templates.rules[..] else {
        unreachable!()
    };
    let cases = [
        // XOR and OR differ here, including in the low byte.
        (binary(Xor, constant(), constant()), 3, Ok(0)),
        (
            binary(
                Subtract,
                binary(Add, Number::Literal(i64::MAX), Number::Literal(2)),
                Number::Literal(1),
            ),
            0,
            Ok(i64::MIN),
        ),
        (
            binary(ShiftRight, Number::Literal(-8), Number::Literal(2)),
            0,
            Ok(-2),
        ),
        (
            binary(ShiftLeft, Number::Literal(1), Number::Literal(64)),
            0,
            Err(()),
        ),
        (
            binary(ShiftRight, Number::Literal(1), Number::Literal(-1)),
            0,
            Err(()),
        ),
    ];
    for (number, c, expected) in &cases {
        let constants = Constants::from([("c".into(), *c)]);
        assert_eq!(number.evaluate(&constants).map_err(|_| ()), *expected);
    }
    let mut rng = StdRng::seed_from_u64(37);
    let random = (0..512).map(|_| {
        let depth = rng.random_range(1..=4);
        let number = random_number(&mut rng, depth, &["c"]);
        let c = rng.random_range(0..128);
        (number, c)
    });
    let mut queries = Queries::default();
    let mut binary_counts = [0; OPERATORS.len()];
    let mut unary_counts = [0; 4];
    let mut no_value = 0;
    let fixed = cases.into_iter().map(|(number, c, _)| (number, c));
    for (index, (number, c)) in fixed.chain(random).enumerate() {
        let constants = Constants::from([("c".into(), c)]);
        let result = number.evaluate(&constants).ok();
        if result.is_some() {
            count(&number, &mut binary_counts, &mut unary_counts);
        } else {
            no_value += 1;
        }
        let mut add = |rule, expected: String| {
            assert_eq!(
                expected_line(model, &rule, &constants),
                expected,
                "{number:?}, c={c}"
            );
            queries.add(&rule.name, &[c], expected);
            set.rules.push(rule);
        };

        // Test all 64 bits in the condition. With an invalid shift, both
        // comparisons must fail. Any numerical result would pass one of them.
        for (suffix, op) in [("equal", Equal), ("different", NotEqual)] {
            let mut rule = condition.clone();
            rule.name = format!("test_calculation_{index}_{suffix}");
            let wanted = Number::Literal(result.unwrap_or(0));
            rule.condition = Some(binary(op, number.clone(), wanted));
            let expected = if result.is_some() && op == Equal {
                format!("1 {c}")
            } else {
                "0".into()
            };
            add(rule, expected);
        }

        // Put seven bits of the result into an immediate, and subtract them
        // from the next immediate. Together MOVI and ADDI still load c.
        // The c-c term keeps even a constant invalid shift dependent on c.
        let bits = (index % 64) as i64;
        let part = Number::Extend {
            signed: false,
            bits: 7,
            number: binary(
                ShiftRight,
                binary(
                    Add,
                    number.clone(),
                    binary(Subtract, constant(), constant()),
                ),
                Number::Literal(bits),
            )
            .into(),
        };
        let mut rule = operand.clone();
        rule.name = format!("test_calculation_{index}_operand");
        let Action::Select(steps) = &mut rule.action else {
            unreachable!()
        };
        let values = [part.clone(), binary(Subtract, constant(), part)];
        for (step, value) in steps.iter_mut().zip(values) {
            *step
                .operands
                .iter_mut()
                .find(|op| matches!(op, Operand::Number(_)))
                .unwrap() = Operand::Number(value);
        }
        let expected = result.map_or_else(
            || "0".into(),
            |result| {
                let part = (result >> bits) & 127;
                format!("1 {part} {}", c - part)
            },
        );
        add(rule, expected);
    }
    for (op, count) in OPERATORS.into_iter().zip(binary_counts) {
        assert!(count >= 20, "{op:?} only finished {count} times");
    }
    for (op, count) in ["negate", "not", "sext", "zext"]
        .into_iter()
        .zip(unary_counts)
    {
        assert!(count >= 20, "{op} only finished {count} times");
    }
    assert!(no_value >= 20, "only {no_value} calculations had no result");
    println!(
        "finished operator counts {binary_counts:?}, unary counts {unary_counts:?}, invalid calculations {no_value}"
    );
    queries
}

fn base_rules(model: &TargetModel) -> RuleSet {
    RuleSet::parse(
        model,
        include_str!("../../../tests/unproved-rules/toyshort.rules"),
    )
    .unwrap()
}

fn fixture(model: &TargetModel) -> (RuleSet, Queries) {
    let mut set = base_rules(model);
    let index = set
        .rules
        .iter()
        .position(|rule| rule.name == OPPOSITE)
        .unwrap();
    let mut restricted = set.rules[index].clone();
    restricted.name = CONDITIONAL.into();
    restricted.condition = Some(binary(Equal, constant(), Number::Literal(0)));
    // With equal patterns and sizes, the candidate with the condition comes first.
    set.rules.insert(index, restricted);
    let ordered = set.by_priority(model).unwrap();
    let position = |name| ordered.iter().position(|rule| rule.name == name).unwrap();
    assert!(position(CONDITIONAL) < position(OPPOSITE));
    for (c, applies) in [(0, true), (1, false)] {
        let constants = Constants::from([("c".into(), c)]);
        for (name, expected) in [(FORWARD, true), (OPPOSITE, true), (CONDITIONAL, applies)] {
            assert_eq!(
                ordered[position(name)].applies(model, &constants),
                Ok(expected)
            );
        }
    }

    let text = format!(
        "select {THROUGH_REGISTER}\n  (store32 (add sp #c) $v)\n  MOVSP rd=$t\n  \
         ADDI rd=$t -> $u imm=c\n  SW rs=$v imm=0 rb=$u\n"
    );
    set.rules
        .extend(RuleSet::parse(model, &text).unwrap().rules);
    let queries = calculation_rules(model, &mut set);
    for rule in &set.rules {
        rules::check(model, rule).unwrap_or_else(|error| panic!("{}: {error}", rule.name));
    }
    (set, queries)
}

#[test]
#[ignore = "writes the toyshort target for the two LLVM checks"]
fn generate_rule_regression_target() -> anyhow::Result<()> {
    with_model(ISA, |model, machine_number| {
        let (mut set, _) = fixture(model);
        prover::mark_all(model, &mut set, Duration::from_secs(60)).map_err(anyhow::Error::msg)?;
        let note = "UNPROVED: nothing has proved these rules. Use them only in tests.";
        let files = emit::emit(model, machine_number, Some(&set), note);
        let files = files.map_err(anyhow::Error::msg)?;
        let output = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/rule-regression-targets")
            .join(&model.names.id);
        emit::write(&output, &files)?;
        Ok(())
    })
}

#[test]
#[ignore = "needs llc built with generate_rule_regression_target"]
fn generated_calculations() -> anyhow::Result<()> {
    with_model(ISA, |model, machine_number| {
        let (_, queries) = fixture(model);
        queries.check(
            model,
            &Tools::new(model, machine_number),
            "eval-random-rules.txt",
        );
        Ok(())
    })
}

#[test]
#[ignore = "needs llc built with generate_rule_regression_target"]
fn opposite_branch_condition() -> anyhow::Result<()> {
    with_model(ISA, |model, machine_number| {
        let tools = Tools::new(model, machine_number);
        let [forward, fallback, restricted] =
            [FORWARD, OPPOSITE, CONDITIONAL].map(emit::names::pseudo);
        let argument = model
            .abi
            .registers
            .roles
            .iter()
            .find(|role| model.is_allocatable(role.register))
            .unwrap();
        let argument = emit::names::register(argument).to_lowercase();
        let base = base_rules(model);
        let rule = base.rules.iter().find(|rule| rule.name == FORWARD).unwrap();
        // CMPI writes flags. MIR needs the pseudo's implicit definitions too.
        let defs: String = rule
            .sequence(model)
            .defs
            .into_iter()
            .map(|reg| {
                let reg = emit::names::register_of(model, reg).unwrap().to_lowercase();
                format!(", implicit-def ${reg}")
            })
            .collect();
        for (c, expected) in [(0, &restricted), (1, &fallback)] {
            // 512 bytes is outside the conditional branch's reach but inside
            // the jump's reach. The pass must reverse EQ to branch to bb.1.
            let mir = format!(
                "---\nname: branch\ntracksRegLiveness: true\nselected: true\nbody: |\n\
                 \x20 bb.0:\n    successors: %bb.1, %bb.2\n    liveins: ${argument}\n\
                 \x20   {forward} ${argument}, {c}, %bb.2{defs}\n    JUMP %bb.1\n\
                 \x20 bb.1:\n    RETURN\n\
                 \x20 bb.2 (align 512):\n    RETURN\n...\n"
            );
            let input = tools.write(&format!("opposite-branch-{c}.mir"), &mir);
            let run = tools.llc(&["-run-pass=branch-relaxation", "-o", "-"], &input);
            run.succeeded();
            let found: Vec<_> = run
                .output
                .lines()
                .filter_map(|line| line.split_whitespace().next())
                .filter(|opcode| {
                    [forward.as_str(), fallback.as_str(), restricted.as_str()].contains(opcode)
                })
                .collect();
            assert_eq!(found, [expected.as_str()], "c={c}\n{}", run.output);
        }
        Ok(())
    })
}

/// LLVM's scavenger saves registers in slots of its own when none is free. An
/// access to such a slot must not need another register, even if the first rule
/// that fits does. LLVM would look for one without knowing which slots are in use.
#[test]
#[ignore = "needs llc built with generate_rule_regression_target"]
fn scavenger_slots() -> anyhow::Result<()> {
    with_model(ISA, |model, machine_number| {
        let tools = Tools::new(model, machine_number);
        let roles = model.abi.registers.roles.iter();
        let registers: Vec<_> = roles
            .filter(|role| model.is_allocatable(role.register))
            .map(|role| format!("${}", emit::names::register(role).to_lowercase()))
            .collect();
        // No instruction reaches this far, so the address needs registers. All of
        // them are in use before and after.
        let mir = format!(
            "---\nname: slots\ntracksRegLiveness: true\nselected: true\n\
             stack:\n  - {{ id: 0, size: 8000, alignment: 4 }}\nbody: |\n\
             \x20 bb.0:\n    liveins: {}\n\
             \x20   P_FRAME_STORE32 {}, %stack.0, 6000\n\
             \x20   RETURN implicit {}\n...\n",
            registers.join(", "),
            registers[0],
            registers.join(", implicit "),
        );
        let input = tools.write("scavenger-slots.mir", &mir);
        let option = format!(
            "-{}-test-preferred-rule={THROUGH_REGISTER}",
            model.names.triple
        );
        let run = tools.llc(
            &[
                "-run-pass=prolog-epilog",
                "-verify-machineinstrs",
                &option,
                "-o",
                "-",
            ],
            &input,
        );
        run.succeeded();
        // Otherwise the scavenger saved nothing, and this tests nothing.
        assert!(run.output.contains("(store (s32) into %stack.1)"));
        Ok(())
    })
}
