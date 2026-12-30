//! Rules that are wrong only for a narrow condition, or only next to something
//! undefined, and similar ones that are right. Each is listed in `narrow/` with the
//! right answer, and with whether random inputs find the mistake.
mod common;

use std::{collections::BTreeSet, time::Duration};

use model::TargetModel;
use prover::{End, Search, find_inputs};
use rules::{
    Rule, RuleSet,
    test::{About, Chosen, Failure, test},
};

use common::{Both, LIMIT, RUNS, Target, both, judge, listed::check};

macro_rules! isas {
    ($($name:ident: $target:expr;)*) => {$(
        #[test]
        fn $name() {
            check($target, include_str!(concat!("narrow/", stringify!($name), ".rules")), true);
        }
    )*};
}

isas! {
    arm7tdmi: (isa_arm::machine(), isa_arm::abi::aapcs32());
    rv32im: (isa_riscv::machine(), isa_riscv::abi::ilp32());
    toymin: common::toymin();
}

/// Calls `work` with the only rule in the text.
fn with_rule(text: &str, work: impl FnOnce(&TargetModel, &Rule)) {
    with_rule_of(common::toymin(), text, work);
}

fn with_rule_of(target: impl Target, text: &str, work: impl FnOnce(&TargetModel, &Rule)) {
    target.with(|model| {
        let set = RuleSet::parse(model, text).unwrap();
        work(model, &set.rules[0]);
    });
}

/// What the solver was asked for, if each operand can have a register of its own.
const FOR_EACH_OPERAND: &str = "with registers for each operand";

/// The solver finds every input if there are few, and those at the edges of what the
/// rule applies to.
#[test]
fn all_inputs_of_the_solver() {
    let found = |text: &str| {
        let mut all = vec![];
        with_rule(text, |model, rule| {
            let searches = find_inputs(model, rule, About::Rule, 5, LIMIT).unwrap();
            judge(model, rule, &searches).unwrap();
            for (what, Search { found, end }) in searches {
                assert_eq!(end, Some(End::NoMore), "{what}");
                let count = found.len();
                let constants = found.iter().map(|case| case.constants["c"]);
                let constants: BTreeSet<_> = constants.collect();
                assert_eq!(constants.len(), count, "one of them came twice");
                all.push((what, constants.into_iter().collect::<Vec<_>>()));
            }
        });
        all
    };
    let expected = |all: &[i64], above: &[i64], below: &[i64]| {
        vec![
            (String::new(), all.to_vec()),
            ("not for c + 1".into(), above.to_vec()),
            ("not for c - 1".into(), below.to_vec()),
        ]
    };
    // LLVM chooses the registers of a rule with instructions in two ways.
    let twice = |all: &[i64], above: &[i64], below: &[i64]| {
        let mut both = expected(all, above, below);
        both.extend(both.clone().into_iter().map(|(what, constants)| {
            let what = format!("{what} {FOR_EACH_OPERAND}");
            (what.trim_start().to_owned(), constants)
        }));
        both
    };
    let condition = "select five_to_seven\n (value #c)\n if c >= 5 && c < 8\n \
                     LUI rd=$zero imm=0\n ADDI rd=$dst ra=$zero imm=c";
    assert_eq!(found(condition), twice(&[5, 6, 7], &[7], &[5]));
    // What the instruction holds is an edge too.
    let operand = "select fits\n (value #c)\n if c > 0x7ffc\n \
                   LUI rd=$zero imm=0\n ADDI rd=$dst ra=$zero imm=c";
    assert_eq!(
        found(operand),
        twice(&[0x7ffd, 0x7ffe, 0x7fff], &[0x7fff], &[0x7ffd])
    );
    // The rule applies to 32, but the result is not defined there.
    let undefined = "rewrite defined\n (shl 1 #c)\n if c >= 30 && c <= 32\n (value #(1 << c))";
    assert_eq!(found(undefined), expected(&[30, 31], &[], &[30]));
}

/// Other operands of the pattern do not all get the same number.
#[test]
fn inputs_of_the_solver_differ() {
    let text = "select one\n (add $a #c)\n if c - 20 == 30\n ADDI rd=$dst ra=$a imm=c";
    with_rule(text, |model, rule| {
        let searches = find_inputs(model, rule, About::Rule, 5, LIMIT).unwrap();
        judge(model, rule, &searches).unwrap();
        let (_, Search { found, end }) = &searches[0];
        assert_eq!(*end, None);
        let values: BTreeSet<_> = found.iter().map(|case| case.values["a"]).collect();
        assert_eq!(values.len(), 5);
        assert!(values.iter().all(|value| *value > 1 << 16), "{values:x?}");
    });
}

/// Two operands in one register have the same value in every input of the solver. Many
/// inputs of each rule are needed to see that.
#[test]
fn inputs_of_all_rules_can_occur() {
    let text = std::fs::read_to_string(common::hand_written::rule_file("toymixed")).unwrap();
    toymixed().with(|model| {
        for rule in &RuleSet::parse(model, &text).unwrap().rules {
            let searches = find_inputs(model, rule, About::Rule, 5, LIMIT).unwrap();
            judge(model, rule, &searches).unwrap_or_else(|error| panic!("{}: {error}", rule.name));
        }
    });
}

/// The solver has no time, which is not the same as no inputs.
#[test]
fn a_search_can_end_without_an_answer() {
    let text = "select add\n (add $a $b)\n ADD rd=$dst ra=$a rb=$b";
    with_rule(text, |model, rule| {
        let searches = find_inputs(model, rule, About::Rule, 5, Duration::ZERO).unwrap();
        assert_eq!(searches.len(), 2, "one for each way to choose registers");
        for (_, Search { found, end }) in searches {
            assert!(found.is_empty());
            assert!(matches!(end, Some(End::Unknown(_))), "{end:?}");
        }
    });
}

/// Adds a constant to the stack pointer. If the result is in the stack pointer, both
/// instructions write it, and both steps are safe.
fn in_two_steps(condition: &str) -> String {
    format!(
        "select steps\n (add sp #c)\n if {condition}\n ADDI rd=$t rs1=sp imm=c\n \
         CMOVZ rd=$t -> $dst rs1=$t rs2=$t"
    )
}

fn toymixed() -> common::Toy {
    (toy_isas::toymixed::machine(), toy_isas::toymixed::abi())
}

/// For the question about the stack pointer, the solver only finds values that it can
/// have before and after a rule.
#[test]
fn inputs_for_the_stack_pointer() {
    with_rule_of(
        toymixed(),
        &in_two_steps("c >= 16 && c < 65"),
        |model, rule| {
            let searches = find_inputs(model, rule, About::StackPointer, 5, LIMIT).unwrap();
            judge(model, rule, &searches).unwrap();
            let alignment = model.abi.stack_alignment;
            assert!(alignment > 1);
            for (what, search) in &searches {
                assert!(!search.found.is_empty(), "{what}");
                let mut constants = search.found.iter().map(|case| case.constants["c"]);
                assert!(constants.all(|constant| constant % i64::from(alignment) == 0));
            }
        },
    );
}

/// The inputs have both kinds of registers that LLVM can choose, also for a rule with
/// one instruction and for a result in the stack pointer.
#[test]
fn inputs_for_each_choice_of_registers() {
    let one = "select one\n (add $a #c)\n if c - 20 == 30\n ADDI rd=$dst rs1=$a imm=c";
    let steps = in_two_steps("c - 1000 == 232");
    for (text, about) in [
        (one, About::Rule),
        (&steps, About::Rule),
        (&steps, About::StackPointer),
    ] {
        with_rule_of(toymixed(), text, |model, rule| {
            let sp = model.abi.registers.stack_pointer;
            let searches = find_inputs(model, rule, about, 2, LIMIT).unwrap();
            judge(model, rule, &searches).unwrap();
            for (what, Search { found, .. }) in &searches {
                assert!(!found.is_empty(), "{what}");
                for case in found {
                    let result = match &case.registers {
                        Chosen::ForEachValue(registers) => {
                            assert!(!what.contains(FOR_EACH_OPERAND), "{what}");
                            registers["dst"]
                        }
                        Chosen::ForEachOperand(registers) => {
                            assert!(what.contains(FOR_EACH_OPERAND), "{what}");
                            registers.last().unwrap()[0].unwrap()
                        }
                    };
                    assert_eq!(result == sp, about == About::StackPointer, "{what}");
                }
            }
            let of_operands = searches.iter();
            let of_operands = of_operands.filter(|(what, _)| what.contains(FOR_EACH_OPERAND));
            assert_eq!(of_operands.count() * 2, searches.len());
        });
    }
}

/// The evaluator decides about each input of the solver.
#[test]
fn the_evaluator_can_contradict_the_solver() {
    let text = "select one\n (add $a #c)\n if c - 20 == 30\n ADDI rd=$dst ra=$a imm=c";
    with_rule(text, |model, rule| {
        let searches = find_inputs(model, rule, About::Rule, 1, LIMIT).unwrap();
        for (steps, expected) in [
            ("if c - 20 == 31\n ADDI rd=$dst ra=$a imm=c", "Skipped"),
            ("if c - 20 == 30\n ADDI rd=$dst ra=$a imm=c + 1", "Mistake"),
        ] {
            let other = format!("select other\n (add $a #c)\n {steps}");
            let other = RuleSet::parse(model, &other).unwrap();
            let error = judge(model, &other.rules[0], &searches).unwrap_err();
            assert!(error.contains(expected), "{error}");
        }
    });
}

/// Random inputs find a mistake for a single number, wherever the rule has that number
/// or one next to it.
#[test]
fn numbers_of_a_rule_are_inputs() {
    let tested = |text: &str| {
        let mut tested = None;
        with_rule(text, |model, rule| tested = Some(test(model, rule, RUNS)));
        tested.unwrap()
    };
    for wrong in [
        // In the pattern, for a register.
        "rewrite wrong\n (eq $a 0x12345678)\n (ne $a $a)",
        "rewrite wrong\n (eq (add $a 1) 0x12345678)\n (ne $a $a)",
        "rewrite wrong\n (eq (sub $a 1) 0x12345678)\n (ne $a $a)",
        // In the replacement.
        "rewrite wrong\n (or $a 0)\n (add $a (eq $a 0x12345678))",
        // Only together with a random number in `$b`: it ends in 0b11, which no number
        // of the rule and no aligned stack pointer does.
        "rewrite wrong\n (or $a $b)\n \
         (xor (or $a $b) (and (eq $a 0x12345671) (and (shru $b 1) $b)))",
        // In an instruction, for a constant.
        "select wrong\n (add $a #c)\n ADDI rd=$dst ra=$a imm=c + (c == 12345)",
        "select wrong\n (add $a #c)\n ADDI rd=$dst ra=$a imm=c + (c - 1 == 12345)",
    ] {
        let tested = tested(wrong);
        assert!(
            matches!(tested, Err(Failure::Example(_))),
            "{tested:?} {wrong}"
        );
    }
    // In a condition, also as the result of a calculation.
    for condition in ["c == 12345", "c == (12 << 10) + 57"] {
        let right = format!("select one\n (add $a #c)\n if {condition}\n ADDI rd=$dst ra=$a imm=c");
        let tested = tested(&right);
        assert!(tested.is_ok(), "{tested:?} {condition}");
    }
}

/// Skipped inputs are told apart: the rule did not apply, or the pattern had no defined
/// result.
#[test]
fn undefined_inputs_are_counted_apart() {
    for (text, not_applied, undefined) in [
        ("rewrite shl\n (shl $a $b)\n (shl $a $b)", false, true),
        ("rewrite divu\n (divu $a $b)\n (divu $a $b)", false, true),
        (
            "select add\n (add $a #c)\n ADDI rd=$dst ra=$a imm=c",
            true,
            false,
        ),
    ] {
        with_rule(text, |model, rule| {
            let inputs = test(model, rule, RUNS).unwrap();
            let other = inputs.skipped() - inputs.undefined();
            let found = (other > 0, inputs.undefined() > 0);
            assert_eq!(found, (not_applied, undefined), "{inputs} {text}");
        });
    }
}

/// The solver finds inputs exactly if few random ones counted, for both questions.
#[test]
fn few_inputs_lead_to_a_search() {
    // The third one passes, but only near its own number.
    for (condition, are_few) in [
        ("c >= 0", false),
        ("c - 1000 == 232", true),
        ("c == 1232", true),
    ] {
        with_rule_of(toymixed(), &in_two_steps(condition), |model, rule| {
            let Both { counted, .. } = both(model, rule, RUNS, LIMIT).unwrap();
            assert_eq!(counted.len(), 2, "one for each question");
            for one in counted {
                assert_eq!(one.are_few(), are_few, "{one}");
                assert_eq!(one.searches.is_empty(), !are_few, "{one}");
            }
        });
    }
}
