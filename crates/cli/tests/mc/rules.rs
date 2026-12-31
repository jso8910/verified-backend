//! Compares how `Rules.cpp` treats constants with `crates/rules`
//! for every rule of the target on border and random constants.
use std::{collections::BTreeSet, sync::OnceLock};

use cli::{rule_files::RuleSource, unseen::PUBLIC};
use isa_spec::syntax::AsmInstruction;
use model::TargetModel;
use rand::{RngExt, SeedableRng, rngs::StdRng};
use rules::{Node, Operand, Rule, RuleSet, Step, number::Constants};

use crate::{
    hand_written,
    rule_queries::{Queries, expected_line},
    test_rules,
    tools::{Tools, decode},
};

const RANDOM_PER_RULE: usize = 200;

/// The rules that the target was generated with. Asks the prover for missing answers only
/// once, because all tests of this program are about one ISA.
pub fn read(isa: &str, model: &TargetModel) -> RuleSet {
    static RULES: OnceLock<RuleSet> = OnceLock::new();
    RULES.get_or_init(|| read_once(isa, model)).clone()
}

fn read_once(isa: &str, model: &TargetModel) -> RuleSet {
    let file = hand_written::rule_file(isa);
    let source = RuleSource::for_tests(file.parent().unwrap(), only_required());
    let (set, _) = source
        .read(&PUBLIC, model)
        .unwrap_or_else(|error| panic!("{isa}: {error:#}"));
    match source.only_required {
        true => set.only_required(model).expect("complete rules"),
        false => set,
    }
}

/// Whether the compiler has only the rules for required entries of the work list.
/// `scripts/e2e.sh ISA required` says so.
pub fn only_required() -> bool {
    std::env::var_os("VB_ONLY_REQUIRED").is_some()
}

/// The rules that change flags and have a better one for the same pattern, each
/// with the option that makes LLVM prefer it. A wrong use of it is then noticed.
pub fn prefer_flags(isa: &str, model: &TargetModel) -> Vec<(Rule, String)> {
    prefer(isa, model, "_with_flags")
}

/// The rules whose names end like this, each with the option that makes LLVM prefer it.
pub fn prefer(isa: &str, model: &TargetModel, end: &str) -> Vec<(Rule, String)> {
    let rules = read(isa, model).rules.into_iter();
    let rules = rules.filter(|rule| rule.name.ends_with(end));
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
    compare(&read(isa, model), model, tools, "eval-rules.txt");
}

/// A load of a word near the code and a store in one rule. LLVM must hear about the
/// store only at the store. Without a memory operand, it assumes that the load may access
/// anything.
pub fn check_memory_operands(isa: &str, model: &TargetModel, tools: &Tools) {
    if !has_test_rules(isa) {
        println!("only {} has a rule for this", test_rules::ISA);
        return;
    }
    let ir = "define void @store(ptr %p, i32 %x) {\n  \
              %q = getelementptr i8, ptr %p, i32 64\n  \
              store i32 %x, ptr %q\n  ret void\n}\n";
    let input = tools.write("store-from-word.ll", ir);
    let rule = format!(
        "-{}-test-preferred-rule={}",
        model.names.triple,
        test_rules::FROM_WORD
    );
    let stop = "-stop-after=instruction-select";
    let run = tools.llc(
        &["-O2", "-verify-machineinstrs", &rule, stop, "-o", "-"],
        &input,
    );
    run.succeeded();
    for (opcode, access) in [("I_LDPC", None), ("I_SW", Some("(store (s32) into %ir.q)"))] {
        let mut lines = run.output.lines().filter(|line| line.contains(opcode));
        let line = lines
            .next()
            .unwrap_or_else(|| panic!("no {opcode}: {}", run.output));
        assert!(lines.next().is_none(), "{}", run.output);
        assert_eq!(
            line.split_once(" :: ").map(|(_, access)| access),
            access,
            "{line}"
        );
    }
}

/// Whether the compiler has the rules of [`test_rules`] too.
pub fn has_test_rules(isa: &str) -> bool {
    isa == test_rules::ISA && !only_required()
}

/// The rules by their numbers in the compiler, each with the pseudo-instruction that it
/// has. Several rules can have the same one, so only the number says which rule it is.
pub struct RuleNumbers(Vec<(String, Option<String>)>);

impl RuleNumbers {
    /// For the compiler that the tests use.
    pub fn get(isa: &str, model: &TargetModel) -> &'static Self {
        static NUMBERS: OnceLock<RuleNumbers> = OnceLock::new();
        NUMBERS.get_or_init(|| {
            let set = match has_test_rules(isa) {
                true => test_rules::all_rules(model).0,
                false => read(isa, model),
            };
            let pseudos = emit::pseudos(model, &set).unwrap();
            let ordered = set.by_priority(model).unwrap();
            let ordered = ordered.into_iter().map(|rule| {
                let pseudo = pseudos.get(&rule.name);
                (
                    rule.name.clone(),
                    pseudo.map(|pseudo| pseudo.opcode.clone()),
                )
            });
            Self(ordered.collect())
        })
    }

    /// The pseudo-instruction and the number of a rule.
    pub fn of(&self, rule: &str) -> (&str, usize) {
        let number = self.0.iter().position(|(name, _)| name == rule);
        let number = number.unwrap_or_else(|| panic!("no rule {rule}"));
        let opcode = self.0[number].1.as_ref();
        (opcode.expect("the rule has a pseudo-instruction"), number)
    }

    /// The rule of the pseudo-instruction in a line of LLVM's machine code text, and the
    /// opcode. None if the line has something else.
    pub fn rule_in<'a>(&self, line: &'a str) -> Option<(&str, &'a str)> {
        let mut words = line.split([' ', ',']);
        let opcode = words.find(|word| word.starts_with("P_RULE"))?;
        let number = words.find_map(|word| word.parse::<usize>().ok());
        let (name, expected) = &self.0[number.expect("the number of the rule")];
        assert_eq!(expected.as_deref(), Some(opcode), "{line}");
        Some((name, opcode))
    }

    /// The rules of all pseudo-instructions in LLVM's machine code text.
    pub fn all_in(&self, text: &str) -> Vec<&str> {
        let rules = text.lines().filter_map(|line| self.rule_in(line));
        rules.map(|(name, _)| name).collect()
    }
}

/// Compares calculations with every operator, for constants whose result is known
/// without the rule, and for others.
pub fn check_calculations(isa: &str, model: &TargetModel, tools: &Tools) {
    if !has_test_rules(isa) {
        println!("only {} has a rule for this", test_rules::ISA);
        return;
    }
    let (mut set, known) = test_rules::all_rules(model);
    set.rules
        .retain(|rule| known.iter().any(|query| query.rule == rule.name));
    let mut queries = Queries::default();
    for (rule, query) in set.rules.iter().zip(&known) {
        assert_eq!(rule.name, query.rule);
        let constants = pattern_constants(rule).into_iter().zip(query.values);
        let expected = expected_line(model, rule, &constants.collect());
        assert_eq!(expected, query.expected, "{rule:?} {:?}", query.values);
        queries.add(&rule.name, &query.values, expected);
    }
    queries.check(model, tools, "eval-calculations.txt");
    compare(&set, model, tools, "eval-more-calculations.txt");
}

fn compare(set: &RuleSet, model: &TargetModel, tools: &Tools, name: &str) {
    let borders = border_constants();
    let mut rng = StdRng::seed_from_u64(15);
    let mut queries = Queries::default();

    for rule in &set.rules {
        let const_names = pattern_constants(rule);
        let tuples = constant_tuples(const_names.len(), &borders, &mut rng);
        for values in tuples {
            let constants: Constants = const_names
                .iter()
                .cloned()
                .zip(values.iter().copied())
                .collect();
            queries.add(&rule.name, &values, expected_line(model, rule, &constants));
        }
    }
    queries.check(model, tools, name);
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
pub fn border_constants() -> Vec<i64> {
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

pub fn random_constant(rng: &mut StdRng) -> i64 {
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
            .chain((0..RANDOM_PER_RULE).map(|_| random_constant(rng)))
            .map(|v| vec![v])
            .collect(),
        n => (0..RANDOM_PER_RULE)
            .map(|i| {
                (0..n)
                    .map(|j| {
                        if i < 32 {
                            borders[(i + j * 7) % borders.len()]
                        } else {
                            random_constant(rng)
                        }
                    })
                    .collect()
            })
            .collect(),
    }
}
