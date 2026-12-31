//! Steps in between, which only say how a claim is shown.
use std::time::Duration;

use prover::{Answer, Times};
use rules::steps::Step;

use crate::{
    common::{LIMIT, Toy, toymin},
    is_unknown, is_wrong, prove, prove_changed, riscv,
    unknown::{REMS_PROOF, with_division},
};

/// Enough for each of these steps, and not for the rule without them.
const SHORT: Duration = Duration::from_secs(6);

/// The answer for a rule named `r` on `toymin`.
#[track_caller]
fn rewrite(rule: &str, steps: &str) -> Answer {
    prove(
        toymin(),
        &format!("rewrite r\n {rule}"),
        &format!("proof r\n{steps}"),
    )
}

/// The same for instructions of RISC-V.
#[track_caller]
fn select(rule: &str, steps: &str) -> Answer {
    prove(
        riscv(),
        &format!("select r\n {rule}"),
        &format!("proof r\n{steps}"),
    )
}

/// The law about products and the one about sums are easy one by one, but not together. Whole
/// numbers do not help, because they do not know `xor`.
const PRODUCT: &str = "(mul (add $a 1) $b)
 (add (xor (mul $a $b) $b) (shl (and (mul $a $b) $b) 1))";

#[test]
fn a_rule_that_needs_a_step_in_between() {
    let text = format!("rewrite r\n {PRODUCT}");
    // The step says the same as the pattern, so it does not help.
    let same = "proof r\n  then (mul (add $a 1) $b)";
    let result = prove_changed(toymin(), &text, same, SHORT, |_| {}).unwrap();
    is_unknown(&result.answer, "to what replaces the pattern");
    let right = "  then (add (mul $a $b) $b)";
    assert_eq!(rewrite(PRODUCT, right), Answer::Proved);
    // A step in between never hides a wrong rule, whether it is right or not.
    let wrong = PRODUCT.replace("$b) 1", "$b) 2");
    for step in [
        right,
        "  then (mul (add $a 1) $b)",
        "  then (add (xor (mul $a $b) $b) (shl (and (mul $a $b) $b) 2))",
    ] {
        is_wrong(&rewrite(&wrong, step), "");
    }
}

/// Both sides are sums without carries, and between them is the law about products.
#[test]
fn a_rule_that_needs_two_steps_in_between() {
    let sum = |x: &str, y: &str| format!("(add (xor {x} {y}) (shl (and {x} {y}) 1))");
    let (p, m) = ("(mul $a $b)", "(mul (add $a 1) $b)");
    let rule = format!("(add {} $c)\n {}", sum(p, "$b"), sum(m, "$c"));
    let (first, second) = (format!("(add (add {p} $b) $c)"), format!("(add {m} $c)"));
    let both = format!("  then {first}\n  then {second}");
    assert_eq!(rewrite(&rule, &both), Answer::Proved);
    // The second one alone leaves too much to one step.
    let text = format!("rewrite r\n {rule}");
    let alone = format!("proof r\n  then {second}");
    let result = prove_changed(toymin(), &text, &alone, SHORT, |_| {});
    is_unknown(&result.unwrap().answer, "the step from the pattern to");
    let wrong = rule.replace("$c) 1", "$c) 2");
    is_wrong(&rewrite(&wrong, &both), "");
}

/// Each step must be right, also one between two others, and the answer says which is not.
#[test]
fn every_step_counts() {
    let rule = "(add $a #c)\n (sub $a #(-c))";
    let [right, right_too, wrong] = ["(add #c $a)", "(sub (add $a 1) (sub 1 #c))", "(add $a 1)"];
    for (steps, expected) in [
        (vec![right, right_too], None),
        (vec![right, right, right_too, right], None),
        (vec![wrong, right], Some(("the pattern", 0))),
        // These two are wrong in the same way, so the step between them is right.
        (vec![right, wrong, wrong, right], Some(("`(add #c $a)`", 1))),
        (
            vec![right, right_too, wrong],
            Some(("`(sub (add $a 1) (sub 1 #c))`", 2)),
        ),
    ] {
        let proof = steps.iter().map(|step| format!("  then {step}\n"));
        let answer = rewrite(rule, &String::from_iter(proof));
        match expected {
            None => assert_eq!(answer, Answer::Proved, "{steps:?}"),
            Some((from, to)) => {
                let to = steps[to];
                is_unknown(&answer, &format!("the step from {from} to `{to}` is wrong"));
            }
        }
        let wrong_rule = rule.replace("-c", "1 - c");
        let proof = steps.iter().map(|step| format!("  then {step}\n"));
        is_wrong(&rewrite(&wrong_rule, &String::from_iter(proof)), "");
    }
}

/// The rule is right, and nothing else says so.
#[test]
fn a_wrong_step_is_named() {
    let rule = "(add $a #c)\n (sub $a #(-c))";
    assert_eq!(rewrite(rule, "  then (add #c $a)"), Answer::Proved);
    let answer = rewrite(rule, "  then (add $a 1)");
    is_unknown(
        &answer,
        "the step from the pattern to `(add $a 1)` is wrong, for example for $a = ",
    );
    // It is only wrong for one number.
    let answer = rewrite(rule, "  then (add $a (add #c (eq $a 77)))");
    is_unknown(&answer, "is wrong, for example for $a = 0x4d, c = ");
    // It says nothing about the pattern, only about the other side.
    let answer = rewrite("(and $a 0)\n 0", "  then $a");
    is_unknown(&answer, "the step from the pattern to `$a` is wrong");
}

/// Both kinds of rules, and each kind of value that a pattern has.
#[test]
fn what_a_step_can_stand_for() {
    let double = "SLLI rd=$t rs1=$a imm=1";
    for (rule, right, wrong) in [
        // A result
        (
            format!("(add $a $a)\n {double}\n ADDI rd=$dst rs1=$t imm=0"),
            "(shl $a 1)",
            "(shl $a 2)",
        ),
        (
            format!("(add $a $a)\n {double}\n ADDI rd=$dst rs1=$t imm=0"),
            "$t",
            "$a",
        ),
        (
            format!("(add $a $a)\n {double}\n ADDI rd=$dst rs1=$t imm=0"),
            "$dst",
            "(add $dst 1)",
        ),
        // A stored value
        (
            format!("(store32 $p (add $a $a))\n {double}\n SW rs2=$t rs1=$p offset=0"),
            "(shl $a 1)",
            "$p",
        ),
        // Whether it branches, for any value that is not 0
        (
            "(branch (ltu $a 1) @l)\n BEQ rs1=$a rs2=zero target=@l".into(),
            "(mul (eq $a 0) 6)",
            "$a",
        ),
    ] {
        let proof = |value| format!("  then {value}");
        assert_eq!(select(&rule, &proof(right)), Answer::Proved, "{right}");
        let answer = select(&rule, &proof(wrong));
        is_unknown(&answer, &format!("from the pattern to `{wrong}` is wrong"));
        // The other parts of the claim are still there.
        let other = rule.replace("imm=1", "imm=2").replace("BEQ", "BNE");
        is_wrong(&select(&other, &proof(right)), "");
    }
    for (rule, right, wrong) in [
        (
            "(store32 $p (add $a $a))\n (store32 $p (shl $a 1))",
            "(mul $a 2)",
            "$a",
        ),
        (
            "(branch (ltu $a 1) @l)\n (branch (eq $a 0) @l)",
            "(mul (eq $a 0) 6)",
            "$a",
        ),
    ] {
        assert_eq!(rewrite(rule, &format!("  then {right}")), Answer::Proved);
        let answer = rewrite(rule, &format!("  then {wrong}"));
        is_unknown(&answer, &format!("from the pattern to `{wrong}` is wrong"));
    }
}

/// A step only says something about the value. The rest stays whole, and is wrong here.
#[test]
fn other_parts_are_never_left_out() {
    for rule in [
        // It stores to another address, or twice.
        "(store32 $p $a)\n SW rs2=$a rs1=$p offset=4",
        "(store32 $p $a)\n SW rs2=$a rs1=$p offset=0\n SW rs2=$a rs1=$p offset=4",
    ] {
        is_wrong(&select(rule, "  then $a"), "");
    }
    // It changes memory, and the pattern only reads it.
    let load = "(load32 $p)\n LW rd=$dst rs1=$p offset=0";
    assert_eq!(select(load, "  then $dst"), Answer::Proved);
    let store = format!("{load}\n SW rs2=$p rs1=$p offset=0");
    is_wrong(&select(&store, "  then $dst"), "memory");
    for rule in [
        "(store32 $p $a)\n (store32 (add $p 4) $a)",
        // The replacement has no result for a large `$b`, and the pattern does.
        "(add $a (and $b 0))\n (add $a (and (shl $a $b) 0))",
        // The compiler cannot calculate the number for a large `c`, and it is not needed.
        "(add $a (and #c 0))\n (sub $a (and #(1 << c) 0))",
    ] {
        is_wrong(&rewrite(rule, "  then $a"), "");
    }
}

/// Where the pattern has no result, a step may be wrong. It is no help if it is only true
/// there.
#[test]
fn a_step_where_the_result_is_undefined() {
    let rule = "(shl $a $b)\n (shl $a (and $b 31))";
    let instruction = "(shl $a $b)\n SLL rd=$dst rs1=$a rs2=$b";
    let right = "  then (shl $a (and $b 31))";
    // For `$b` from 32 on, the evaluator calculates 0.
    let wrong = "  then (mul (shl $a $b) (leu 32 $b))";
    for (right_rule, prove) in [
        (rule, &rewrite as &dyn Fn(&str, &str) -> Answer),
        (instruction, &select),
    ] {
        assert_eq!(prove(right_rule, right), Answer::Proved);
        is_unknown(&prove(right_rule, wrong), "is wrong, for example for $a");
    }
}

/// These are errors, and no answers about the rule.
#[test]
fn steps_that_do_not_fit_are_refused() {
    let refused = |rule: &str, value: &str, expected: &str| {
        let rule = format!("rewrite r\n {rule}");
        let proof = format!("proof r\n  then {value}");
        let result = prove_changed(toymin(), &rule, &proof, LIMIT, |_| {});
        let error = result.expect_err(value);
        assert!(error.contains(expected), "{error}");
    };
    let add = "(add $a #c)\n (sub $a #(-c))";
    refused(add, "(add $a $x)", "the rule has no value `$x`");
    // There is none in a `rewrite`.
    refused(add, "$dst", "the rule has no value `$dst`");
    refused(add, "#d", "the pattern has no constant `d`");
    for bits in [8, 16] {
        let store = format!("(store{bits} $p $a)\n (store{bits} $p (add $a 0))");
        refused(&store, "$a", &format!("but the rule stores {bits}"));
    }
}

/// The names of other steps work here, and other steps help to show this one.
#[test]
fn with_facts_and_unknown_values() {
    let rule = "(remu $a $b)\n (sub $a (mul (divu $a $b) $b))";
    let fact = "  fact division $x $y
    if (ne $y 0)
    (eq $x (add (mul (divu $x $y) $y) (remu $x $y)))
    with whole-numbers
  unknown $q (divu $a $b)
  unknown $r (remu $a $b)
  use division $a $b
";
    let proof = |value: &str| format!("{fact}  then {value}");
    assert_eq!(
        rewrite(rule, &proof("(sub $a (mul $q $b))")),
        Answer::Proved
    );
    is_unknown(&rewrite(rule, &proof("(sub $a (mul $q $a))")), "is wrong");
    let wrong = rule.replace("$b) $b", "$b) $a");
    is_wrong(&rewrite(&wrong, &proof("(sub $a (mul $q $b))")), "");
    // Instructions, for which bits have to be enough. The step is right too, but without the
    // fact, nothing says so.
    let rule = "(remu $a $b)\n DIVU rd=$t rs1=$a rs2=$b\n MUL rd=$p rs1=$t rs2=$b\n \
                SUB rd=$dst rs1=$a rs2=$p";
    let right = proof("(sub $a (mul $q $b))");
    assert_eq!(select(rule, &right), Answer::Proved);
    let text = format!("select r\n {rule}");
    let without = right.replace("  use division $a $b\n", "");
    let without = format!("proof r\n{without}");
    let result = prove_changed(riscv(), &text, &without, SHORT, |_| {});
    let answer = result.unwrap().answer;
    is_unknown(&answer, "the step from the pattern to `(sub $a");
}

/// Bits do not find the law about division, and whole numbers do not know `xor`.
#[test]
fn each_step_has_its_own_method() {
    let ask = |target: Toy, text: &str, method: &str| -> (Answer, Times) {
        let proof = format!("proof r\n  then (sub $a (mul (divu $a $b) $b))\n{method}");
        let result = prove_changed(target, text, &proof, SHORT, |_| {}).unwrap();
        (result.answer, result.times)
    };
    let (bits, whole) = ("    with bits\n", "    with whole-numbers\n");
    let product = "(mul (divu $a $b) $b)";
    let rule = format!(
        "rewrite r\n (remu $a $b)\n (sub (xor $a {product}) (shl (and (xor $a -1) {product}) 1))"
    );
    let (answer, times) = ask(toymin(), &rule, whole);
    assert_eq!(answer, Answer::Proved);
    assert!(times.bits.is_some() && times.whole_numbers.is_some());
    let (answer, times) = ask(toymin(), &rule, bits);
    is_unknown(&answer, "the step from the pattern to");
    assert!(times.bits >= Some(SHORT / 2), "{times:?}");
    // Here the last step is the rule itself.
    let proof = "proof r\n  then (remu $a $b)";
    let alone = prove_changed(toymin(), &rule, proof, SHORT, |_| {}).unwrap();
    is_unknown(&alone.answer, "to what replaces the pattern");
    let Answer::Unknown(open) = &alone.answer else {
        unreachable!()
    };
    assert!(open.reason.contains("Whole numbers do not know"), "{open}");
    let wrong = rule.replace(" 1))", " 2))");
    assert_ne!(rule, wrong);
    // A step without an answer leaves half of the time for the rule itself.
    let with_cases = format!("{bits}  case $a\n  case else\n");
    for method in [whole, bits, &with_cases] {
        is_wrong(&ask(toymin(), &wrong, method).0, "");
    }

    // Whole numbers cannot read a register that LLVM chooses, so for instructions they only
    // help through a fact, see `with_facts_and_unknown_values`.
    let rule = "select r\n (remu $a $b)\n DIVU rd=$q rs1=$a rs2=$b\n \
                MUL rd=$p rs1=$q rs2=$b\n SUB rd=$dst rs1=$a rs2=$p";
    is_unknown(&ask(riscv(), rule, "").0, "the step from the pattern to");
    let refused = "`: whole numbers do not know `ReadRegister with a number";
    is_unknown(&ask(riscv(), rule, whole).0, refused);
    let wrong = rule.replace("rs1=$a rs2=$p", "rs1=$p rs2=$a");
    is_wrong(&ask(riscv(), &wrong, whole).0, "");
}

/// The answer names the operation that whole numbers do not know, also for the agent.
#[test]
fn a_method_that_does_not_know_an_operation() {
    let rule = "(add $a $a)\n (shl $a 1)";
    let answer = rewrite(rule, "  then (xor (mul $a 2) 0)\n    with whole-numbers");
    // This is all: what the later question about the rule itself did does not count.
    let expected = "the step from the pattern to `(xor (mul $a 2) 0)`: whole numbers do not know \
                    `Xor`";
    let Answer::Unknown(open) = &answer else {
        panic!("{answer:?}");
    };
    assert_eq!([&*open.reason, &*open.for_agents], [expected; 2]);
    let answer = rewrite(rule, "  then (mul $a 3)\n    with whole-numbers");
    is_unknown(
        &answer,
        "the step from the pattern to `(mul $a 3)` is wrong",
    );
    // The steps without a choice still have both.
    let steps = "  then (mul $a 2)\n    with whole-numbers\n  then (xor (shl $a 1) 0)";
    assert_eq!(rewrite(rule, steps), Answer::Proved);
}

/// Above the cases, a step counts for each of them.
#[test]
fn with_cases() {
    let rule = "(rems $a $b)\n (sub $a (mul (divs $a $b) $b))";
    // For a divisor of 0, the pattern has no result.
    let [right, wrong] = ["(mul (divs $a $b) $b)", "(mul (divu $a $b) $b)"]
        .map(|product| format!("  then (sub $a {product})\n{REMS_PROOF}"));
    assert_eq!(with_division(rule, &right), Answer::Proved);
    let is_named = "the step from the pattern to `(sub $a (mul (divu $a $b) $b))` is wrong";
    is_unknown(&with_division(rule, &wrong), is_named);

    let absolute = "(select (lts $a 0) (sub 0 $a) $a)
 (sub (xor $a (shrs $a 31)) (shrs $a 31))";
    let right = "  then (select (lts 0 $a) $a (sub 0 $a))\n";
    let cases = "  case (lts $a 0)\n  case else\n";
    let proof = format!("{right}{cases}");
    assert_eq!(rewrite(absolute, &proof), Answer::Proved);
    // Each is right in one case only, so none is.
    for wrong in ["$a", "(sub 0 $a)"] {
        let answer = rewrite(absolute, &format!("  then {wrong}\n{cases}"));
        is_unknown(&answer, &format!("from the pattern to `{wrong}` is wrong"));
    }
    // A gap stays one, also if all steps are right.
    for gap in [
        "  case (lts $a 0)\n  case (lts 0 $a)\n",
        "  case $a\n  case $a\n",
    ] {
        let answer = rewrite(absolute, &format!("{right}{gap}"));
        is_unknown(
            &answer,
            "the cases do not cover everything, for example not $a = 0x0",
        );
    }
    let wrong = absolute.replace("31)) (shrs $a 31)", "31)) (shrs $a 30)");
    is_wrong(&rewrite(&wrong, &proof), "");
}

/// The reader refuses a step below a case, and so does the prover.
#[test]
fn a_step_below_a_case_is_refused() {
    let rule = "rewrite r\n (add $a 1)\n (sub $a -1)";
    let proof = "proof r\n  case $a\n  case else";
    let result = prove_changed(toymin(), rule, proof, LIMIT, |proof| {
        let value = proof.cases[0].condition.clone().unwrap();
        proof.cases[0].steps.push(Step::Then {
            value,
            method: None,
        });
    });
    let error = result.unwrap_err();
    assert!(
        error.contains("`then` below a case is not built"),
        "{error}"
    );
}
