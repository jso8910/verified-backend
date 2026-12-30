//! Compares how `Rules.cpp` treats constants with `crates/rules`
//! for every rule of the target on border and random constants.
use std::{collections::BTreeSet, fmt::Write, fs, path::Path};

use isa_spec::syntax::AsmInstruction;
use model::TargetModel;
use rand::{RngExt, SeedableRng, rngs::StdRng};
use rules::{Node, Operand, Rule, RuleSet, Step, number::Constants, select::operand_value};

use crate::{
    calculations,
    tools::{Tools, decode},
};

const RANDOM_PER_RULE: usize = 200;

/// The rules that the target was generated with.
pub fn read(isa: &str, model: &TargetModel) -> RuleSet {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(format!("../../tests/unproved-rules/{isa}.rules"));
    let text =
        fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
    RuleSet::parse(model, &text).expect("valid rule file")
}

/// The rules that change flags and have a better one for the same pattern, each
/// with the option that makes LLVM prefer it. A wrong use of it is then noticed.
pub fn prefer_flags(isa: &str, model: &TargetModel) -> Vec<(Rule, String)> {
    let rules = read(isa, model).rules.into_iter();
    let rules = rules.filter(|rule| rule.name.ends_with("_with_flags"));
    let triple = &model.names.triple;
    rules
        .map(|rule| {
            let option = format!("-{triple}-test-preferred-rule={}", rule.name);
            (rule, option)
        })
        .collect()
}

/// How often the code has the instructions of a rule one after the other, with
/// these values of the pattern's constants.
pub fn count_uses(
    model: &TargetModel,
    rule: &Rule,
    constants: &Constants,
    mut code: &[u8],
) -> usize {
    let mut instructions = vec![];
    while !code.is_empty() {
        let decoded = decode(model, code);
        // Words between the functions are no instructions.
        let size = decoded.as_ref().map_or_else(
            || model.machine.instruction_alignment as usize,
            |(_, size)| *size,
        );
        instructions.push(decoded.map(|(instruction, _)| instruction));
        code = &code[size.min(code.len())..];
    }
    let is_step = |(step, found): (&Step, &Option<AsmInstruction>)| {
        let Some(found) = found else { return false };
        let mut operands = step.operands.iter().zip(&found.operands);
        found.form == step.form
            && operands.all(|(operand, found)| match operand {
                Operand::Number(number) => number.evaluate(constants) == Ok(*found),
                _ => true,
            })
    };
    let steps = rule.steps();
    let places = instructions.windows(steps.len());
    places
        .filter(|found| steps.iter().zip(*found).all(is_step))
        .count()
}

pub fn check(isa: &str, model: &TargetModel, tools: &Tools) {
    compare(&read(isa, model), model, tools);
    if isa == calculations::ISA {
        // The hand-written rules use only some of the operators, and an LLM can use
        // all of them. e2e.sh generates the target with these rules too.
        let text = calculations::random_rules(model);
        for (symbol, _) in rules::number::PRECEDENCE.iter().copied().flatten() {
            assert!(
                text.contains(&format!(" {symbol} ")),
                "no rule has {symbol}"
            );
        }
        compare(&RuleSet::parse(model, &text).unwrap(), model, tools);
    }
}

fn compare(set: &RuleSet, model: &TargetModel, tools: &Tools) {
    let unreachable_ll =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/codegen/unreachable.ll");

    let borders = border_constants();
    let mut rng = StdRng::seed_from_u64(15);
    let mut queries = String::new();
    let mut expected = vec![];
    let mut applied_count = 0usize;

    for rule in &set.rules {
        let const_names = pattern_constants(rule);
        let tuples = constant_tuples(const_names.len(), &borders, &mut rng);
        for values in tuples {
            write!(queries, "{}", rule.name).unwrap();
            for &v in &values {
                write!(queries, " {v}").unwrap();
            }
            queries.push('\n');

            let constants: Constants = const_names
                .iter()
                .cloned()
                .zip(values.iter().copied())
                .collect();
            let applies = rule
                .applies(model, &constants)
                .unwrap_or_else(|e| panic!("{}: {e}", rule.name));
            if !applies {
                expected.push("0".to_string());
                continue;
            }
            applied_count += 1;
            let mut line = String::from("1");
            for step in rule.steps() {
                for (op_idx, operand) in step.operands.iter().enumerate() {
                    if !matches!(operand, Operand::Number(_) | Operand::Named(_)) {
                        continue;
                    }
                    let val = operand_value(model, step.form, op_idx, operand, &constants)
                        .unwrap_or_else(|e| panic!("{}: {e}", rule.name))
                        .unwrap_or_else(|| {
                            panic!("{}: applied rule missing operand value", rule.name)
                        });
                    write!(line, " {val}").unwrap();
                }
            }
            expected.push(line);
        }
    }

    let query_file = tools.write("eval-rules.txt", &queries);
    let flag = format!(
        "-{}-test-rules={}",
        model.names.triple,
        query_file.display()
    );
    assert!(applied_count > 0 && applied_count < expected.len());
    let run = tools.llc(&[&flag, "-o", "-"], &unreachable_ll);
    run.succeeded();

    let actual: Vec<&str> = run.output.lines().collect();
    assert_eq!(
        actual.len(),
        expected.len(),
        "line count mismatch between Rules.cpp and crates/rules"
    );
    let query_lines: Vec<&str> = queries.lines().collect();
    for (idx, (&got, want)) in actual.iter().zip(&expected).enumerate() {
        assert_eq!(
            got,
            want,
            "mismatch on query {}: `{}`",
            idx + 1,
            query_lines[idx]
        );
    }
    println!(
        "{} rule evaluations matched crates/rules ({applied_count} applied)",
        expected.len()
    );
}

/// Pattern constant names in `Node::visit` pre-order.
fn pattern_constants(rule: &Rule) -> Vec<String> {
    let mut names = vec![];
    rule.pattern.visit(&mut |node| {
        if let Node::Constant(name) = node {
            names.push(name.clone());
        }
    });
    names
}

/// Sign-extended 32-bit border constants (powers of two, mask edges, signed
/// limits, alignment edges).
fn border_constants() -> Vec<i64> {
    let mut set = BTreeSet::new();
    let fixed: &[i64] = &[
        0, 1, -1, 2, -2, 3, -3, 4, -4, 7, -7, 8, -8, 15, 16, -16, 31, 32, 33, -32, 127, 128, -128,
        -129, 255, 256, -256, 508, 512, -512, -516, 1020, 1024, -1024, 2047, 2048, -2048, -2049,
        4095, 4096, -4096, 32767, 32768, -32768, -32769, 65535, 65536, -65536,
    ];
    set.extend(fixed.iter().copied());
    for w in [
        i32::MAX as u32,
        i32::MIN as u32,
        0x7fff_f800,
        0x7fff_f000,
        0x7fff_0000,
        0x8000_0800,
        0xffff_0000,
    ] {
        set.insert(i64::from(w as i32));
    }
    for bit in 0..32u32 {
        let p = 1u32 << bit;
        for w in [p, p.wrapping_sub(1), p.wrapping_neg(), !p, p | 1] {
            set.insert(i64::from(w as i32));
        }
    }
    set.into_iter().collect()
}

fn random_const(rng: &mut StdRng) -> i64 {
    let w: u32 = rng.random();
    let word = match rng.random_range(0..6) {
        0 => (w as i32 >> rng.random_range(0..32)) as u32,
        1 => w >> rng.random_range(0..32),
        2 => w << rng.random_range(0..32),
        _ => w,
    };
    i64::from(word as i32)
}

fn constant_tuples(arity: usize, borders: &[i64], rng: &mut StdRng) -> Vec<Vec<i64>> {
    match arity {
        0 => vec![vec![]],
        1 => borders
            .iter()
            .copied()
            .chain((0..RANDOM_PER_RULE).map(|_| random_const(rng)))
            .map(|v| vec![v])
            .collect(),
        n => (0..RANDOM_PER_RULE)
            .map(|i| {
                (0..n)
                    .map(|j| {
                        if i < 32 {
                            borders[(i + j * 7) % borders.len()]
                        } else {
                            random_const(rng)
                        }
                    })
                    .collect()
            })
            .collect(),
    }
}
