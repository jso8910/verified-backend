//! Calculates the text that [`model::meaning`] shows, and compares the result with a run
//! of the instruction.
//!
//! This reads only the text and [`NOTATION`](model::meaning::NOTATION), so a mistake in
//! the text cannot hide in code that both sides use.
mod common;
#[path = "../../../tests/shown_names.rs"]
mod shown_names;

use std::collections::{BTreeMap, BTreeSet};

use isa_abi::Abi;
use isa_spec::{
    evaluator::PreparedInstruction,
    instruction_semantics::{Effect, Expr, and_expr, not_expr},
    isa_specification::ArchitecturalRegister,
    machine::Machine,
    syntax::OperandKind,
};

use common::{Checker, TestState, toys};
use model::{
    TargetModel,
    meaning::{Meaning, meaning, meanings},
};
use shown_names::shown_names;

#[derive(Clone, Copy)]
struct Reader<'a> {
    rest: &'a str,
}

/// What the text needs to know.
struct Values<'a> {
    names: BTreeMap<String, i64>,
    register: &'a dyn Fn(&str) -> Option<ArchitecturalRegister>,
    state: &'a TestState<'a>,
}

impl<'a> Reader<'a> {
    fn eats(&mut self, token: &str) -> bool {
        let rest = self.rest.trim_start().strip_prefix(token);
        self.rest = rest.unwrap_or(self.rest);
        rest.is_some()
    }

    fn word(&mut self) -> &'a str {
        let rest = self.rest.trim_start();
        let is_part = |c: char| c.is_ascii_alphanumeric() || "_$.".contains(c);
        let end = rest.find(|c| !is_part(c)).unwrap_or(rest.len());
        assert!(end > 0, "expected a word: {rest}");
        self.rest = &rest[end..];
        &rest[..end]
    }

    /// Operators from the loosest to the tightest.
    fn binary(&mut self, level: usize, values: &Values) -> i64 {
        const LEVELS: [&[&str]; 8] = [
            &["||"],
            &["&&"],
            &["==", "!=", "<=", ">=", "<", ">"],
            &["|", "^"],
            &["&"],
            &["<<", ">>"],
            &["+", "-"],
            &["*"],
        ];
        let Some(operators) = LEVELS.get(level) else {
            return self.unary(values);
        };
        let mut a = self.binary(level + 1, values);
        loop {
            let rest = self.rest.trim_start();
            let is_other = |operator: &str| {
                matches!(operator, "|" | "&" | "<" | ">") && {
                    let next = rest[1..].chars().next().unwrap_or(' ');
                    next == operator.chars().next().unwrap() || next == '='
                }
            };
            let found = operators
                .iter()
                .find(|o| rest.starts_with(**o) && !is_other(o));
            let Some(operator) = found else {
                return a;
            };
            assert!(self.eats(operator));
            let b = self.binary(level + 1, values);
            a = match *operator {
                "||" => (a != 0 || b != 0).into(),
                "&&" => (a != 0 && b != 0).into(),
                "==" => (a == b).into(),
                "!=" => (a != b).into(),
                "<=" => (a <= b).into(),
                ">=" => (a >= b).into(),
                "<" => (a < b).into(),
                ">" => (a > b).into(),
                "|" => a | b,
                "^" => a ^ b,
                "&" => a & b,
                "<<" if (0..64).contains(&b) => a << b,
                "<<" => 0,
                ">>" if (0..64).contains(&b) => a >> b,
                ">>" => a >> 63,
                "+" => a.wrapping_add(b),
                "-" => a.wrapping_sub(b),
                _ => a.wrapping_mul(b),
            };
        }
    }

    fn unary(&mut self, values: &Values) -> i64 {
        if self.eats("~") {
            return !self.unary(values);
        }
        if self.eats("-") {
            return self.unary(values).wrapping_neg();
        }
        if self.eats("(") {
            let value = self.binary(0, values);
            assert!(self.eats(")"));
            return value;
        }
        let word = self.word();
        if let Some(digits) = word.strip_prefix("0x") {
            return u64::from_str_radix(digits, 16).unwrap() as i64;
        }
        if word.starts_with(|c: char| c.is_ascii_digit()) {
            return word.parse().unwrap();
        }
        if !self.eats("(") {
            return *values
                .names
                .get(word)
                .unwrap_or_else(|| panic!("no value for {word}"));
        }
        if word == "is" {
            let a = (values.register)(self.word());
            assert!(self.eats(","));
            let b = (values.register)(self.word());
            assert!(self.eats(")"));
            return (a.unwrap() == b.unwrap()).into();
        }
        let mut arguments = vec![self.binary(0, values)];
        while self.eats(",") {
            arguments.push(self.binary(0, values));
        }
        assert!(self.eats(")"), "{}", self.rest);
        let bits = |value: i64, bits: i64| {
            assert!((1..64).contains(&bits), "{bits}");
            value as u64 & ((1 << bits) - 1)
        };
        let [a, b, c] = std::array::from_fn(|index| arguments.get(index).copied().unwrap_or(0));
        let count = match word {
            "select" => 3,
            "ctpop" | "load8" | "load16" | "load32" => 1,
            _ => 2,
        };
        assert_eq!(arguments.len(), count, "{word}");
        let [x, y] = [a as u32, b as u32];
        let load = |bytes: u32| match values.state.word(x) {
            word if values.state.is_big_endian() => word >> (32 - 8 * bytes),
            word if bytes == 4 => word,
            word => word & ((1 << (8 * bytes)) - 1),
        };
        match word {
            "zext" => bits(a, b) as i64,
            "sext" => (bits(a, b) as i64) << (64 - b) >> (64 - b),
            "select" if a != 0 => b,
            "select" => c,
            "rotr" => x.rotate_right(y % 32) as i32 as i64,
            "divu" => x.checked_div(y).unwrap_or(u32::MAX) as i32 as i64,
            "remu" => x.checked_rem(y).unwrap_or(x) as i32 as i64,
            "ctpop" => a.count_ones().into(),
            "load8" => load(1).into(),
            "load16" => load(2).into(),
            "load32" => load(4) as i32 as i64,
            _ => panic!("no operation is called {word}"),
        }
    }
}

/// Registers with their new values, and bytes of memory with theirs.
#[derive(Debug, Default, PartialEq, Eq)]
struct Changes {
    registers: BTreeMap<u8, u32>,
    /// Those that get a value that nobody knows.
    unknown: BTreeSet<u8>,
    memory: BTreeMap<u32, u8>,
}

struct Shown<'m> {
    model: &'m TargetModel<'m>,
    form: usize,
    operands: &'m [i64],
}

impl Shown<'_> {
    fn register(&self, name: &str) -> Option<ArchitecturalRegister> {
        let machine = self.model.machine;
        if name == "pc" {
            return Some(machine.isa.pc);
        }
        let Some(operand) = name.strip_prefix('$') else {
            return Some(self.model.abi.registers.named(name)?.register);
        };
        let operands = &self.model.syntax.forms[self.form].operands;
        let index = operands.iter().position(|o| o.operand.name == operand)?;
        let facts = &self.model.instructions[self.form].operands[index];
        facts
            .registers
            .iter()
            .find(|(number, _)| *number == self.operands[index])
            .map(|(_, r)| *r)
    }

    fn run(&self, meaning: &Meaning, state: &TestState) -> Changes {
        let mut names = BTreeMap::new();
        let read = |register: ArchitecturalRegister| {
            let constant = self.model.abi.registers.constant(register);
            constant.unwrap_or_else(|| state.get(register)) as i32 as i64
        };
        for role in &self.model.abi.registers.roles {
            names.insert(role.name.clone(), read(role.register));
        }
        let syntax = &self.model.syntax.forms[self.form];
        for (resolved, value) in syntax.operands.iter().zip(self.operands) {
            let name = &resolved.operand.name;
            if resolved.operand.kind != OperandKind::Register {
                names.insert(name.clone(), *value);
            } else if let Some(register) = self.register(&format!("${name}")) {
                names.insert(format!("${name}"), read(register));
            }
        }
        names.insert("pc".into(), state.own_address() as i32 as i64);
        let register = |name: &str| self.register(name);
        let values_of = |names| Values {
            names,
            register: &register,
            state,
        };
        // After `if`, a name can stand for a condition.
        let mut names_after_if = names.clone();
        let values = values_of(names);
        for (name, condition) in &meaning.conditions {
            let mut reader = Reader { rest: condition };
            let holds = reader.binary(0, &values);
            assert_eq!(reader.rest, "", "{condition}");
            names_after_if.insert(name.clone(), holds);
        }
        let values_after_if = values_of(names_after_if);
        let mut changes = Changes::default();
        for effect in &meaning.effects {
            // `if A: (if B: z = V, otherwise z is unknown)` has two conditions. Without
            // brackets, the last part belongs to the only one.
            let mut guard = true;
            let mut text = effect.clone();
            if let Some((condition, inner)) = effect.split_once(": (if ") {
                let condition = condition.strip_prefix("if ").expect(effect);
                let mut reader = Reader { rest: condition };
                guard = reader.binary(0, &values_after_if) != 0;
                assert_eq!(reader.rest.trim(), "", "{effect}");
                text = format!("if {}", inner.strip_suffix(')').expect(effect));
            }
            let (text, otherwise) = match text.split_once(", otherwise ") {
                Some((text, otherwise)) => (text, Some(otherwise)),
                None => (&*text, None),
            };
            let mut reader = Reader { rest: text };
            let holds = !reader.eats("if ") || {
                let holds = reader.binary(0, &values_after_if) != 0;
                assert!(reader.eats(":"), "{effect}");
                holds
            };
            let is_unknown = |text: &str| {
                let name = text.strip_suffix(" is unknown")?;
                Some(self.register(name).unwrap_or_else(|| panic!("{name}?")))
            };
            if let Some(otherwise) = otherwise {
                let register = is_unknown(otherwise).expect(effect);
                if guard && !holds {
                    changes.unknown.insert(register.identifier);
                }
            }
            if !(guard && holds) {
                continue;
            }
            if let Some(register) = is_unknown(reader.rest.trim()) {
                changes.unknown.insert(register.identifier);
                continue;
            }
            let word = reader.word();
            if let Some(bits) = word.strip_prefix("store") {
                assert!(reader.eats("("), "{effect}");
                let address = reader.binary(0, &values) as u32;
                assert!(reader.eats(","), "{effect}");
                let value = reader.binary(0, &values) as u32;
                assert!(reader.eats(")"), "{effect}");
                let bytes = bits.parse::<u32>().unwrap() / 8;
                for index in 0..bytes {
                    let place = if state.is_big_endian() {
                        bytes - 1 - index
                    } else {
                        index
                    };
                    let byte = (value >> (8 * place)) as u8;
                    changes.memory.insert(address.wrapping_add(index), byte);
                }
            } else {
                assert!(reader.eats("="), "{effect}");
                let value = reader.binary(0, &values);
                let register = self.register(word).unwrap_or_else(|| panic!("{word}?"));
                let mask = u32::MAX >> (32 - register.width);
                changes
                    .registers
                    .insert(register.identifier, value as u32 & mask);
            }
            assert_eq!(reader.rest.trim(), "", "{effect}");
        }
        changes
    }
}

/// The ends that the text gives can be encoded, and nothing directly outside of them.
fn check_numbers(checker: &mut Checker, form: usize, index: usize, text: &str) {
    let resolved = &checker.model.syntax.forms[form];
    let numbers = text.split_once(": ").map_or("", |(_, numbers)| numbers);
    if !numbers.starts_with("from ") && !numbers.starts_with("only ") {
        return;
    }
    // Without these words, the text names exactly what some encoding of the form has.
    let is_exact = !numbers.contains(", except ") && !numbers.contains(", but not all");
    let mut is_allowed = |value: i64| {
        let has_encoding = |checker: &mut Checker| {
            let mut operands = checker.operands(form);
            operands[index] = value;
            resolved.encode(&operands).is_ok()
        };
        resolved.operands[index].encode(value).is_ok()
            && (!is_exact || (0..200).any(|_| has_encoding(checker)))
    };
    let read = |text: &str| {
        let (sign, digits) = text
            .strip_prefix('-')
            .map_or((1, text), |digits| (-1, digits));
        let hex = digits
            .strip_prefix("0x")
            .map(|hex| i64::from_str_radix(hex, 16));
        sign * hex.unwrap_or_else(|| digits.parse()).unwrap()
    };
    for range in numbers.split(',').next().unwrap().split(" or ") {
        let (range, step) = range.split_once(" in steps of ").unwrap_or((range, "1"));
        let step: i64 = step.parse().unwrap();
        let range = range
            .trim_start_matches("from ")
            .trim_start_matches("only ");
        let (low, high) = range.split_once(" to ").unwrap_or((range, range));
        let (low, high) = (read(low), read(high));
        let mut tried = vec![
            (low, true),
            (high, true),
            (low - step, false),
            (high + step, false),
        ];
        if low < high {
            tried.extend([(low + step, true), (low + 1, step == 1)]);
        }
        for (value, expected) in tried {
            assert_eq!(is_allowed(value), expected, "{text}: {value}");
        }
    }
}

/// The text has exactly the names that some encoding of the form has, with their numbers.
fn check_names(checker: &mut Checker, form: usize, index: usize, text: &str) {
    let resolved = &checker.model.syntax.forms[form];
    let OperandKind::Names(names) = &resolved.operands[index].operand.kind else {
        return;
    };
    let mut is_allowed = |value: i64| {
        (0..200).any(|_| {
            let mut operands = checker.operands(form);
            operands[index] = value;
            resolved.encode(&operands).is_ok()
        })
    };
    let names = names
        .iter()
        .map(|(value, name)| (name.clone(), i64::from(*value)));
    let mut expected: Vec<_> = names.filter(|(_, value)| is_allowed(*value)).collect();
    let shown = shown_names(text).into_iter();
    let shown = shown.map(|(name, value)| (name.trim_matches('"').to_owned(), value));
    let mut shown: Vec<_> = shown.collect();
    expected.sort();
    shown.sort();
    assert_eq!(shown, expected, "{text}");
}

const RUNS: usize = 300;

/// Compares all forms. Returns the ones that are not shown completely, and why.
fn check(machine: &Machine, abi: &Abi) -> BTreeMap<String, Vec<String>> {
    let model = TargetModel::derive(machine, abi).unwrap();
    let mut checker = Checker::new(&model);
    let mut missing = BTreeMap::new();
    for (form, meaning) in meanings(&model).into_iter().enumerate() {
        let name = &model.syntax.forms[form].form.name;
        let meaning = meaning.unwrap_or_else(|error| panic!("{name}: {error}"));
        for (index, text) in meaning.operands.iter().enumerate() {
            check_numbers(&mut checker, form, index, text);
            if index < model.syntax.forms[form].operands.len() {
                check_names(&mut checker, form, index, text);
            }
        }
        let cannot_show =
            |line: &&String| line.starts_with("the new value") || line.starts_with("a store: ");
        let gaps: Vec<_> = meaning
            .missing
            .iter()
            .filter(cannot_show)
            .cloned()
            .collect();
        let mut compared = 0;
        for _ in 0..RUNS {
            let operands = checker.operands(form);
            let decoded = checker.decoded(form, &operands);
            let prepared = PreparedInstruction::for_machine(&decoded, machine).unwrap();
            let state = TestState::close(&model, 4, &mut checker.rng);
            let Ok(writes) = prepared.writes(&state) else {
                continue;
            };
            if writes.undefined().is_some() {
                assert!(
                    meaning
                        .missing
                        .iter()
                        .any(|line| line.starts_with("the manual"))
                );
                continue;
            }
            let constant = |number: u8| {
                let registers = &abi.registers;
                registers
                    .constants
                    .iter()
                    .any(|(r, _)| r.identifier == number)
            };
            let left = state.take_left().into_iter();
            let left: BTreeSet<_> = left.map(|(register, _)| register.value as u8).collect();
            let registers = writes.registers().iter();
            let registers =
                registers.map(|(number, value)| (number.value as u8, value.value as u32));
            let mut expected = Changes {
                registers: registers
                    .filter(|(number, _)| !constant(*number) && !left.contains(number))
                    .collect(),
                unknown: left,
                memory: writes
                    .memory()
                    .iter()
                    .map(|(a, byte)| (*a as u32, *byte))
                    .collect(),
            };
            let shown = Shown {
                model: &model,
                form,
                operands: &operands,
            };
            let mut given = shown.run(&meaning, &state);
            given.registers.retain(|number, _| !constant(*number));
            // Only what the text calls missing may be missing, and the rest is right.
            let is_missing = |target: &str| gaps.iter().any(|gap| gap.starts_with(target));
            let targets: Vec<_> = gaps
                .iter()
                .filter_map(|gap| gap.split('`').nth(1))
                .collect();
            let named: Vec<_> = targets
                .iter()
                .filter_map(|name| shown.register(name))
                .collect();
            expected.registers.retain(|number, _| {
                given.registers.contains_key(number)
                    || !named.iter().any(|register| register.identifier == *number)
            });
            if is_missing("a store: ") {
                let stored = &given.memory;
                expected
                    .memory
                    .retain(|address, _| stored.contains_key(address));
            }
            assert_eq!(
                given, expected,
                "{} {name} {operands:?}: {:#?} {:#?}",
                machine.name, meaning.effects, meaning.conditions
            );
            compared += 1;
        }
        assert!(compared > RUNS / 100, "{} {name}: {compared}", machine.name);
        if !gaps.is_empty() {
            missing.insert(name.clone(), gaps);
        }
    }
    missing
}

fn check_all(targets: Vec<(Machine, Abi)>) -> Vec<String> {
    let mut all = vec![];
    for (machine, abi) in &targets {
        for (form, gaps) in check(machine, abi) {
            all.push(format!("{} {form}: {}", machine.name, gaps.join(", ")));
        }
    }
    all
}

#[test]
fn shows_what_real_instructions_do() {
    let missing = check_all(vec![
        (isa_arm::machine(), isa_arm::abi::aapcs32()),
        (isa_lanai::machine(), isa_lanai::abi::abi()),
        (isa_or1k::machine(), isa_or1k::abi::abi()),
        (isa_riscv::machine(), isa_riscv::abi::ilp32()),
    ]);
    // Whether the loaded register is also the base has no notation.
    let reason = "the new value of `$rn`: it depends on which register `$rn` is";
    let is_known = |gap: &String| gap.starts_with("arm7tdmi LDM") && gap.ends_with(reason);
    assert!(missing.iter().all(is_known), "{missing:#?}");
    assert_eq!(missing.len(), 16);
}

/// `check` shows that these texts are right.
#[test]
fn shows_values_that_nobody_knows() {
    let effects = |(machine, abi): (Machine, Abi), name: &str| {
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let meaning = meaning(&model, common::form_index(&model, name)).unwrap();
        assert!(meaning.missing.is_empty(), "{:?}", meaning.missing);
        meaning.effects
    };
    let toys::Target { machine, abi } = toys::leaves_unknown();
    assert_eq!(
        effects((machine, abi), "LEAVE"),
        [
            "if c: (if zext($ra, 32) < zext($rb, 32): z = $ra == 0, otherwise z is unknown)",
            "c is unknown",
            "if $ra == 0: r5 = $rb + 1, otherwise r5 is unknown",
        ]
    );
    let lanai = || (isa_lanai::machine(), isa_lanai::abi::abi());
    let and = effects(lanai(), "ANDS_R_COND");
    let unknown = |flag: &str| {
        let end = format!(", otherwise {flag} is unknown");
        and.iter().any(|effect| effect.ends_with(&end))
    };
    assert_eq!(
        ["sr_z", "sr_n", "sr_v", "sr_c"].map(unknown),
        [true, true, true, false],
        "{and:#?}"
    );
}

/// A list of a few numbers or ranges, and not only that some are missing (Q415).
#[test]
fn shows_the_numbers_of_an_operand() {
    let operands = |machine: Machine, abi: Abi, name: &str| {
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let mut forms = model.syntax.forms.iter();
        let form = forms.position(|form| form.form.name == name).unwrap();
        meaning(&model, form).unwrap().operands
    };
    let nop = operands(isa_or1k::machine(), isa_or1k::abi::abi(), "NOP");
    assert_eq!(nop, ["imm: only 0"]);
    let shift = operands(isa_lanai::machine(), isa_lanai::abi::abi(), "SH_RI");
    let range = "imm: from -31 to 31";
    assert!(
        shift.iter().any(|text| text.starts_with(range)),
        "{shift:?}"
    );
}

/// The conditions of an ISA are long, so the effects only name them (Q566). The comparisons above
/// read both.
#[test]
fn names_long_conditions() {
    for (machine, abi, count) in [
        (isa_arm::machine(), isa_arm::abi::aapcs32(), 450),
        (isa_lanai::machine(), isa_lanai::abi::abi(), 18),
        (isa_riscv::machine(), isa_riscv::abi::ilp32(), 0),
    ] {
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let all = meanings(&model).into_iter().map(Result::unwrap);
        let all: Vec<_> = all.filter(|one| !one.conditions.is_empty()).collect();
        assert_eq!(all.len(), count, "{}", machine.name);
        for one in &all {
            assert_eq!(one.conditions, all[0].conditions);
            assert!(one.conditions["cond"].starts_with("select("));
            let mut effects = one.effects.iter();
            assert!(effects.any(|effect| effect.starts_with("if cond")));
            assert!(
                !one.effects
                    .iter()
                    .any(|effect| effect.starts_with("if select"))
            );
        }
    }
}

/// With the opposite of each long condition.
fn opposite(guard: &Expr) -> Expr {
    match guard {
        Expr::And(a, b) => and_expr(opposite(a), opposite(b)),
        Expr::Select { .. } => not_expr(guard.clone()),
        other => other.clone(),
    }
}

/// A name never stands for two conditions on the same ISA.
#[test]
fn writes_another_condition_in_full() {
    let (mut machine, abi) = (isa_lanai::machine(), isa_lanai::abi::abi());
    // The last instruction with a long condition gets the opposite one.
    let has_it = {
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let mut all = meanings(&model).into_iter().map(Result::unwrap);
        let last = all.rposition(|one| !one.conditions.is_empty()).unwrap();
        model.syntax.forms[last].instruction.name.clone()
    };
    let mut instructions = machine.isa.instructions.iter_mut();
    let changed = instructions.find(|one| one.name == has_it).unwrap();
    for effect in &mut changed.effects {
        let (Effect::WriteRegister { guard, .. } | Effect::WriteMemory { guard, .. }) = effect;
        *guard = opposite(guard);
    }
    let missing = check(&machine, &abi);
    assert!(missing.is_empty(), "{missing:?}");
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let all: Vec<_> = meanings(&model).into_iter().map(Result::unwrap).collect();
    let in_full = |one: &&Meaning| one.effects.iter().any(|e| e.starts_with("if select("));
    let others: Vec<_> = all.iter().filter(in_full).collect();
    assert!(!others.is_empty() && others.iter().all(|one| one.conditions.is_empty()));
    assert!(all.iter().any(|one| !one.conditions.is_empty()));
}

#[test]
fn finds_the_operations() {
    let (machine, abi) = (isa_or1k::machine(), isa_or1k::abi::abi());
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let operations = |name: &str| {
        let mut forms = model.syntax.forms.iter();
        let form = forms.position(|form| form.form.name == name).unwrap();
        Vec::from_iter(meaning(&model, form).unwrap().operations)
    };
    // Not the ones for flags, addresses and the next instruction.
    assert_eq!(operations("ADD"), ["+"]);
    assert_eq!(operations("LBZ"), ["load8"]);
    assert_eq!(operations("LBS"), ["load8", "sext"]);
    assert_eq!(operations("SW"), ["store32"]);
    assert_eq!(operations("BF"), ["jump"]);
    // These do nothing else.
    assert_eq!(operations("SFEQ"), ["=="]);
}

#[test]
fn shows_what_toy_instructions_do() {
    let mut targets = toy_isas::all();
    let others = [toys::stack16(), toys::slots2(), toys::leaves_unknown()];
    targets.extend(others.map(|target| (target.machine, target.abi)));
    let missing = check_all(targets);
    assert_eq!(missing, Vec::<String>::new());
}
