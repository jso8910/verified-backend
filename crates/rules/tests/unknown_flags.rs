//! Lanai's flags after an instruction that sets them and whose condition is false. LLVM's
//! description does not say whether they change then, so a rule must be right for every
//! value (Q409 and Q562 in docs/decisions.md).
mod common;

use std::time::Duration;

use common::{LIMIT, RUNS, Toy, both, fails, instruction, passes, toyflags};
use isa_spec::instruction_semantics::*;
use model::{TargetModel, Write};
use prover::{Answer, Method, solve_with};
use rules::{
    RuleSet,
    test::{About, Failure, test_within},
};

/// Every form with a condition that sets flags, and the number with which it keeps its
/// first operand if the carry flag is 1.
const FORMS: [(&str, &str); 9] = [
    ("ADDS_R_COND", "r0"),
    ("ADDCS_R_COND", "r1"),
    ("SUBS_R_COND", "r0"),
    ("SUBBS_R_COND", "r0"),
    ("ANDS_R_COND", "r1"),
    ("ORS_R_COND", "r0"),
    ("XORS_R_COND", "r0"),
    ("SHS_R_COND", "r0"),
    ("SHAS_R_COND", "r0"),
];

/// These never change the carry flag, also if the condition is true.
const KEEP_CARRY: [&str; 3] = ["ANDS_R_COND", "ORS_R_COND", "XORS_R_COND"];

/// Sets `Z` and `C`, and clears `N` and `V`. So `eq` and `uge` hold, and `ne` does not.
const SET: &str = "SUBS_R rs1=r0 rs2=r0 rd=r0";

/// An instruction with a condition keeps the old value of a register, so it needs one.
const ZERO: &str = "ADD_R rs1=r0 rs2=r0 rd=$z";

/// A condition that is true exactly if the flag is 1.
const FLAGS: [(&str, &str); 4] = [("Z", "eq"), ("N", "mi"), ("V", "vs"), ("C", "uge")];

fn lanai() -> Toy {
    (isa_lanai::machine(), isa_lanai::abi::abi())
}

fn rule(pattern: &str, steps: &[&str]) -> String {
    format!("select flags\n ({pattern})\n {}", steps.join("\n "))
}

/// The value of a flag after an instruction whose condition is false.
fn flag_afterwards(form: &str, condition: &str, value: u32) -> String {
    let never = format!("{form} rs1=r0 rs2=r1 rd=$z -> $u cond=ne");
    let read = format!("SCC rd=$dst cond={condition}");
    rule(&format!("value {value}"), &[ZERO, SET, &never, &read])
}

/// The random tester and the prover each find the mistake alone. Whole numbers cannot answer
/// while the numbers of the registers are open, but they must not prove it either.
fn is_wrong(model: &TargetModel, text: &str) {
    let set = RuleSet::parse(model, text).expect(text);
    let [rule] = &set.rules[..] else {
        panic!("one rule at a time: {text}");
    };
    let tested = test_within(model, rule, About::Rule, RUNS, Duration::MAX);
    assert!(
        matches!(tested, Err(Failure::Example(_))),
        "{tested:?}\n{text}"
    );
    let ask = |method| {
        let answer = solve_with(model, rule, About::Rule, Some(method), LIMIT);
        answer.unwrap().0
    };
    let answer = ask(Method::Bits);
    assert!(matches!(answer, Answer::Wrong(_)), "{answer:?}\n{text}");
    let answer = ask(Method::WholeNumbers);
    assert_ne!(answer, Answer::Proved, "{text}");
}

/// The list above is complete, and no flag can keep its old value for the compiler.
#[test]
fn the_forms_overwrite_their_flags() {
    let (machine, abi) = lanai();
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let isa = &machine.isa;
    let mut found = vec![];
    for (form, facts) in model.syntax.forms.iter().zip(&model.instructions) {
        let name = &*form.form.name;
        let written = facts.implicit.iter().filter(|(register, access)| {
            register.width == 1 && isa.registers.contains(register) && access.write != Write::Never
        });
        let written: Vec<_> = written.collect();
        if written.is_empty() || !name.ends_with("_COND") {
            continue;
        }
        found.push(name);
        let count = if KEEP_CARRY.contains(&name) { 3 } else { 4 };
        assert_eq!(written.len(), count, "{name}");
        for (register, access) in written {
            assert_eq!(access.write, Write::Always, "{name}: {register:?}");
        }
    }
    found.sort_unstable();
    let mut expected = FORMS.map(|(form, _)| form);
    expected.sort_unstable();
    assert_eq!(found, expected);
}

#[test]
fn rules_that_ignore_the_flags() {
    for (form, same) in FORMS {
        let step = format!("{form} rs1=$c rs2={same} rd=$c -> $dst cond=ne");
        passes(lanai(), &rule("copy $c", &[SET, &step]));
    }
    let compare = "SUBS_R rs1=$a rs2=$b rd=r0";
    let choose = "ADDS_R_COND rs1=$c rs2=r0 rd=$d -> $dst cond=lt";
    passes(
        lanai(),
        &rule("select (lts $a $b) $c $d", &[compare, choose]),
    );
    // A later instruction sets the flags again before something reads them.
    let never = "SUBS_R_COND rs1=r0 rs2=r1 rd=$z -> $u cond=ne";
    let steps = [ZERO, SET, never, compare, "SCC rd=$dst cond=eq"];
    passes(lanai(), &rule("eq $a $b", &steps));
}

#[test]
fn flags_are_known_if_the_condition_holds() {
    let read = "SCC rd=$dst cond=eq";
    let compare = "SUBS_R_COND rs1=$a rs2=$b rd=$z -> $u cond=eq";
    passes(lanai(), &rule("eq $a $b", &[ZERO, SET, compare, read]));
    fails(
        lanai(),
        &rule("ne $a $b", &[ZERO, SET, compare, read]),
        "instead of",
    );
}

/// Only the flags that an instruction would write are unknown (Q562, 2a).
#[test]
fn logical_operations_keep_the_carry_flag() {
    let (machine, abi) = lanai();
    let model = TargetModel::derive(&machine, &abi).unwrap();
    for form in KEEP_CARRY {
        passes(&model, &flag_afterwards(form, "uge", 1));
        is_wrong(&model, &flag_afterwards(form, "uge", 0));
    }
}

/// One of the two numbers is right if the flags change, and one if they stay.
#[test]
fn rules_that_read_an_unknown_flag() {
    let (machine, abi) = lanai();
    let model = TargetModel::derive(&machine, &abi).unwrap();
    for (form, _) in FORMS {
        for (flag, condition) in FLAGS {
            if flag == "C" && KEEP_CARRY.contains(&form) {
                continue;
            }
            for value in [0, 1] {
                is_wrong(&model, &flag_afterwards(form, condition, value));
            }
        }
    }
    // The same with values that only the program knows: the flags of this comparison, and
    // those of the one before.
    let compare = "SUBS_R_COND rs1=$a rs2=$b rd=$z -> $u cond=ne";
    let read = "SCC rd=$dst cond=eq";
    is_wrong(&model, &rule("eq $a $b", &[ZERO, SET, compare, read]));
    let before = "SUBS_R rs1=$a rs2=$b rd=r0";
    // False if they are equal. If they differ, the condition holds, and this clears `Z`.
    let equal = "SUBS_R_COND rs1=r0 rs2=r1 rd=$z -> $u cond=ne";
    is_wrong(&model, &rule("eq $a $b", &[ZERO, before, equal, read]));
}

/// Here a comparison sets its flags only if the second number is even. So a rule is right
/// only if it makes that number even.
#[test]
fn flags_that_are_known_for_some_numbers() {
    let (mut machine, abi) = toyflags();
    for effect in &mut instruction(&mut machine, "cmp").effects {
        let Effect::WriteRegister { value, .. } = effect else {
            panic!("it only sets flags");
        };
        *value = RegisterValue::KnownIf {
            condition: equal(extract(read_register_field("rb", 32), 0, 0), constant(0, 1)),
            value: value.known().unwrap().clone(),
        };
    }
    let model = TargetModel::derive(&machine, &abi).unwrap();
    for (compare, branch) in [("eq", "BEQ"), ("lts", "BLT"), ("geu", "BCS")] {
        let jump = format!("{branch} target=@l");
        let any = format!("branch ({compare} $a $b) @l");
        is_wrong(&model, &rule(&any, &["CMP ra=$a rb=$b", &jump]));
        let even = format!("branch ({compare} $a (shl $b 1)) @l");
        let double = "ADD rd=$t ra=$b rb=$b";
        passes(&model, &rule(&even, &[double, "CMP ra=$a rb=$t", &jump]));
    }
}

/// Without it, nobody could follow the example.
#[test]
fn an_example_shows_the_unknown_value() {
    let (machine, abi) = lanai();
    let model = TargetModel::derive(&machine, &abi).unwrap();
    for (value, wrong) in [(0, 1), (1, 0)] {
        let text = flag_afterwards("SUBS_R_COND", "eq", value);
        let set = RuleSet::parse(&model, &text).unwrap();
        let expected = format!("instruction 3 gives sr_z the unknown value {wrong:#x}");
        let found = both(&model, &set.rules[0], RUNS, LIMIT).unwrap();
        for answer in [format!("{:?}", found.tested), format!("{:?}", found.proved)] {
            assert!(answer.contains(&expected), "{answer}");
        }
    }
}

/// Two unknown values differ, also if the same instruction runs twice. One unknown value
/// is the same for everything that reads it.
#[test]
fn each_execution_has_an_unknown_value_of_its_own() {
    let (machine, abi) = lanai();
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let never = "SUBS_R_COND rs1=r0 rs2=r1 rd=$z -> $u cond=ne";
    let [first, second] = ["SCC rd=$a cond=eq", "SCC rd=$b cond=eq"];
    let differ = "XOR_R rs1=$a rs2=$b rd=$dst";
    let again = "SUBS_R_COND rs1=r0 rs2=r1 rd=$z -> $v cond=ne";
    let twice = [ZERO, SET, never, first, SET, again, second, differ];
    is_wrong(&model, &rule("value 0", &twice));
    passes(
        &model,
        &rule("value 0", &[ZERO, SET, never, first, second, differ]),
    );
}
