//! Unknown values and cases, which only say how a claim is shown.
use std::time::{Duration, Instant};

use prover::{Answer, Method, NEVER};
use rules::steps::{Proof, Step};

use crate::{
    MULHU, REMU, REMU_PROOF,
    common::{LIMIT, toymin},
    facts::MULHU_PROOF,
    is_unknown, is_wrong, or1k, prove, prove_changed, riscv,
};

/// The fact that [`REMU_PROOF`] proves and uses.
fn division() -> &'static str {
    let (fact, _) = REMU_PROOF.split_once("  use").unwrap();
    fact.strip_prefix("proof remu\n").unwrap()
}

/// The answer for a rule named `r` on `toymin`, with that fact.
#[track_caller]
pub fn with_division(rule: &str, steps: &str) -> Answer {
    let rule = format!("rewrite r\n {rule}");
    let proof = format!("proof r\n{}{steps}", division());
    prove(toymin(), &rule, &proof)
}

/// The example of `docs/harnesses.md`.
#[test]
fn a_remainder_with_unknown_values() {
    let unknown = "  unknown $q (divu $a $b)\n  unknown $r (remu $a $b)\n  use";
    let proof = REMU_PROOF.replace("  use", unknown);
    let result = prove_changed(toymin(), REMU, &proof, LIMIT, |_| {}).unwrap();
    assert_eq!(result.answer, Answer::Proved);
    assert_eq!(result.times.method(), Some(Method::Bits));
    // The names of the unknown values work in the steps after them.
    let named = "  fact all $x $y $q $r\n    if (ne $y 0)\n    if (eq $q (divu $x $y))\n    \
                 if (eq $r (remu $x $y))\n    use division $x $y\n    \
                 (eq $x (add (mul $q $y) $r))\n    with bits\n";
    let proof = proof.replace("  unknown $q", &format!("{named}  unknown $q"));
    let proof = proof.replace("  use division $a $b\n", "  use all $a $b $q $r\n");
    let result = prove_changed(toymin(), REMU, &proof, LIMIT, |_| {}).unwrap();
    assert_eq!(result.answer, Answer::Proved);
    assert_eq!(result.times.method(), Some(Method::Bits));
}

/// The upper half of a product, in which no product is left.
#[test]
fn a_product_in_halves_with_unknown_values() {
    let unknown = "  unknown $p1 (mul $ah $bh)
  unknown $p2 (mul $ah $bl)
  unknown $p3 (mul $al $bh)
  unknown $p4 (mul $al $bl)
  unknown $u (mulhu $a $b)
";
    let proof = format!("{MULHU_PROOF}{unknown}");
    assert_eq!(prove(or1k(), MULHU, &proof), Answer::Proved);
    // The carry of a sum gets lost, and two operands are mixed up.
    for (right, wrong) in [
        ("ADD rd=$n ra=$lh rb=$ml", "ADD rd=$n ra=$lh rb=$m"),
        ("MUL rd=$lh ra=$al rb=$bh", "MUL rd=$lh ra=$al rb=$ah"),
    ] {
        let wrong = MULHU.replace(right, wrong);
        is_wrong(&prove(or1k(), &wrong, &proof), "");
    }
}

/// In each case, the numbers without their signs are divided. The three other parts of the
/// proof do not know this.
pub const REMS_PROOF: &str = "  case (and (ges $a 0) (ges $b 0))
    unknown $q (divu $a $b)
    unknown $r (remu $a $b)
    use division $a $b
  case (and (ges $a 0) (lts $b 0))
    unknown $q (divu $a (sub 0 $b))
    unknown $r (remu $a (sub 0 $b))
    use division $a (sub 0 $b)
  case (and (lts $a 0) (ges $b 0))
    unknown $q (divu (sub 0 $a) $b)
    unknown $r (remu (sub 0 $a) $b)
    use division (sub 0 $a) $b
  case else
    unknown $q (divu (sub 0 $a) (sub 0 $b))
    unknown $r (remu (sub 0 $a) (sub 0 $b))
    use division (sub 0 $a) (sub 0 $b)
";

/// The same for signed numbers, without the built-in fact.
#[test]
fn a_signed_remainder_in_cases() {
    let rems = "(rems $a $b)\n (sub $a (mul (divs $a $b) $b))";
    assert_eq!(with_division(rems, REMS_PROOF), Answer::Proved);
    let wrong = "(rems $a $b)\n (sub $a (mul (divs $a $b) (and $b -2)))";
    is_wrong(&with_division(wrong, REMS_PROOF), "");
    // Every case must be shown. Without its fact, the last one is open.
    let end = "    use division (sub 0 $a) (sub 0 $b)\n";
    let proof = REMS_PROOF.strip_suffix(end).unwrap();
    let proof = format!("proof r\n{}{proof}", division());
    let rule = format!("rewrite r\n {rems}");
    let limit = Duration::from_secs(3);
    let result = prove_changed(toymin(), &rule, &proof, limit, |_| {}).unwrap();
    is_unknown(&result.answer, "it is not decided");
}

/// One instruction gives a quotient to the next one, so an assumption about registers has a
/// quotient too. Without steps, the prover does not decide this in time.
#[test]
fn a_quotient_between_instructions() {
    let rule = "select r\n (remu $a $b)\n DIVU rd=$q rs1=$a rs2=$b\n \
                MUL rd=$p rs1=$q rs2=$b\n SUB rd=$dst rs1=$a rs2=$p";
    let unknown = "  unknown $n (divu $a $b)\n  unknown $r (remu $a $b)\n";
    let used = "  use division $a $b\n";
    // `$q` is what the first instruction calculates.
    let in_cases = format!("{used}  case (ltu $q 5)\n    unknown $n $q\n  case else\n");
    for steps in [used, &format!("{unknown}{used}"), &in_cases] {
        let proof = format!("proof r\n{}{steps}", division());
        assert_eq!(prove(riscv(), rule, &proof), Answer::Proved, "{steps}");
        let wrong = rule.replace("rs1=$q rs2=$b", "rs1=$q rs2=$a");
        is_wrong(&prove(riscv(), &wrong, &proof), "");
    }
    // Nothing says how the unknown values belong together. There is an example for these,
    // but not for the rule, so it must not be called wrong.
    let proof = format!("proof r\n{}{unknown}", division());
    let limit = Duration::from_secs(3);
    let result = prove_changed(riscv(), rule, &proof, limit, |_| {}).unwrap();
    is_unknown(&result.answer, "it is not decided");
}

/// The cases must cover everything before the requirements hold, so the steps above them that
/// name `$q` do not count for that. They still count for the rule.
#[test]
fn steps_about_an_instruction_above_cases_about_an_operand() {
    let rule = "select r\n (remu $a $b)\n DIVU rd=$q rs1=$a rs2=$b\n \
                MUL rd=$p rs1=$q rs2=$b\n SUB rd=$dst rs1=$a rs2=$p";
    let two = "  fact two $x\n    (eq (add $x 0) $x)\n";
    let used = "  use division $a $b\n";
    let cases = "  case (lts $a 0)\n  case else\n";
    for steps in [
        format!("{used}  unknown $n $q\n{cases}"),
        format!("{used}  use two $q\n{cases}"),
        format!("{used}  unknown $n $q\n  use two $n\n{cases}"),
        format!("  unknown $n $q\n  unknown $m $n\n{used}{cases}"),
        // The condition needs a name from above.
        format!("{used}  unknown $n $q\n  unknown $m $a\n  case (lts $m 0)\n  case else\n"),
    ] {
        let proof = format!("proof r\n{}{two}{steps}", division());
        assert_eq!(prove(riscv(), rule, &proof), Answer::Proved, "{steps}");
        let wrong = rule.replace("rs1=$q rs2=$b", "rs1=$q rs2=$a");
        is_wrong(&prove(riscv(), &wrong, &proof), "");
        let gap = proof.replace("case else", "case (gts $a 0)");
        let gap = prove(riscv(), rule, &gap);
        is_unknown(
            &gap,
            "the cases do not cover everything, for example not $a = 0x0",
        );
    }
}

/// The first condition is about a result, and the last one is not.
#[test]
fn one_case_about_an_instruction_is_enough() {
    let rule = "select r\n (remu $a $b)\n DIVU rd=$q rs1=$a rs2=$b\n \
                MUL rd=$p rs1=$q rs2=$b\n SUB rd=$dst rs1=$a rs2=$p";
    let steps = "  use division $a $b\n  case (ltu $q 5)\n  case (eq $a $a)\n";
    let proof = format!("proof r\n{}{steps}", division());
    assert_eq!(prove(riscv(), rule, &proof), Answer::Proved);
}

/// Preparing hundreds of steps must not take longer than the limit, and must leave enough
/// time to see that the rule is wrong. Once, this took 40 times the limit.
#[test]
fn many_steps_keep_the_limit() {
    let rule = "rewrite r\n (remu $a (mul $b $c))\n \
                (sub $a (mul (divu $a (mul $c $b)) (mul $b (add $c 1))))";
    let limit = Duration::from_secs(8);
    for (unknown, cases) in [(50, 0), (0, 50), (100, 100)] {
        let mut proof = format!("proof r\n{}", division());
        for i in 0..unknown {
            proof += &format!("  unknown $u{i} (mul (add $a {i}) (xor $b {i}))\n");
        }
        for i in 0..cases {
            proof += &format!("  case (eq $a {i})\n    unknown $v (divu $a (add $b {i}))\n");
        }
        if cases > 0 {
            proof += "  case else\n";
        }
        let start = Instant::now();
        let result = prove_changed(toymin(), rule, &proof, limit, |_| {}).unwrap();
        // Bits and whole numbers have the limit each. The rest is for a busy computer.
        let took = start.elapsed();
        assert!(took < 3 * limit, "{unknown}, {cases}: {took:?}");
        is_wrong(&result.answer, "");
    }
}

/// Nobody knows in time whether these cases cover everything. That must not take the time
/// in which the solver finds out that the rule is wrong.
#[test]
fn a_wrong_rule_is_found_beside_open_cases() {
    // True for all values, and hard for both methods.
    let [only_a, only_b] = ["(and $a (xor $b -1))", "(and $b (xor $a -1))"];
    let product = format!("(add (mul (and $a $b) (or $a $b)) (mul {only_a} {only_b}))");
    let cases = format!("  case (eq {product} (mul $a $b))\n  case (eq $a 0)\n");
    let ask = |rule: &str| {
        let rule = format!("rewrite r\n (add (mul $a $b) (and $c 0))\n {rule}");
        let proof = format!("proof r\n{}{cases}", division());
        let limit = Duration::from_secs(6);
        prove_changed(toymin(), &rule, &proof, limit, |_| {})
            .unwrap()
            .answer
    };
    is_unknown(
        &ask("(mul $b $a)"),
        "it is not decided whether the cases cover everything",
    );
    is_wrong(&ask("(mul $b (add $a 1))"), "");
}

/// Then something else would be shown than what the rule says.
#[test]
fn only_equal_values_are_replaced() {
    let quotient = "  unknown $q (divu $a $c)\n";
    let sum = "  unknown $q (add (divu $a $c) $b)\n";
    for (rule, steps, is_right) in [
        // Operands in another order, and another operation
        (
            "(xor (divu $a $c) (divu $c $a))\n (and $a 0)",
            quotient,
            false,
        ),
        (
            "(xor (divu $a $c) (remu $a $c))\n (and $a 0)",
            quotient,
            false,
        ),
        // Only the same where `$a` and `$b` are, which is not known in this arm.
        (
            "(select (eq $a $b) (divu $a $c) (divu $b $c))\n (divu $a $c)",
            quotient,
            false,
        ),
        (
            "(select (eq $a $b) (divu $b $c) (divu $a $c))\n (divu $a $c)",
            quotient,
            true,
        ),
        // The same for values that are no products themselves
        (
            "(select (eq $a $b) $c (add (divu $b $c) $a))\n \
             (select (eq $a $b) $c (add (divu $a $c) $b))",
            sum,
            false,
        ),
        (
            // With two quotients, only the solver's luck shows this: products and quotients
            // in a value can be anything here, also under the condition.
            "(select (eq $a $b) (add (divu $a $c) $a) $c)\n \
             (select (eq $a $b) (add (divu $a $c) $b) $c)",
            sum,
            true,
        ),
        // Only the same under the condition of another case
        (
            "(add (divu $b $c) (and $a 0))\n (divu $a $c)",
            "  case (eq $a $b)\n    unknown $q (divu $a $c)\n  case else\n    \
             unknown $q (divu $a $c)\n",
            false,
        ),
        // What the solver has shown for one case says nothing about the next one.
        (
            "(add (mul (add $b 1) $c) (and $a 0))\n (mul (add $a 1) $c)",
            "  case (eq $a $b)\n    unknown $q (add $a 1)\n  case else\n    \
             unknown $q (add $a 1)\n",
            false,
        ),
        (
            "(add (divu $b $c) (and $a 0))\n (divu $a $c)",
            "  case (eq $a $b)\n  case (eq $b $a)\n",
            false,
        ),
        (
            "(select (eq $a $b) (divu $b $c) 7)\n (select (ne $a $b) 7 (divu $a $c))",
            "  case (eq $a $b)\n    unknown $q (divu $a $c)\n  case else\n",
            true,
        ),
        // The condition of the rule is one of the assumptions.
        (
            "(mul $a #c)\n if c == 3\n (add (add $a $a) $a)",
            "  unknown $q (mul $a 3)\n",
            true,
        ),
    ] {
        if !is_right {
            is_wrong(&with_division(rule, steps), "");
            continue;
        }
        // Whole numbers could show it without the steps.
        let rule = format!("rewrite r\n {rule}");
        let proof = format!("proof r\n{}{steps}", division());
        let result = prove_changed(toymin(), &rule, &proof, LIMIT, |_| {}).unwrap();
        assert_eq!(result.answer, Answer::Proved, "{rule}");
        assert_eq!(result.times.method(), Some(Method::Bits), "{rule}");
    }
}

/// A name for a part of the rule makes no mistake disappear.
#[test]
fn an_unknown_value_hides_nothing() {
    let steps = "  unknown $q (divu $a $b)\n  unknown $r (remu $a $b)\n  use division $a $b\n";
    for rule in [
        "(remu $a $b)\n (sub $a (mul (divu $a $b) $a))",
        "(remu $a $b)\n (sub $b (mul (divu $a $b) $b))",
        // Wrong only for one divisor, and only for 0
        "(remu $a $b)\n (select (eq $b 77) 0 (sub $a (mul (divu $a $b) $b)))",
        "(select (eq $b 0) $a (remu $a $b))\n (sub $a (mul (divu $a $b) (add $b 1)))",
        // A result that is undefined for some quotients
        "(and (divu $a $b) 0)\n (shl 0 (divu $a $b))",
    ] {
        is_wrong(&with_division(rule, steps), "");
    }
    // The undefined result of an instruction, a store that is wrong, and one too many
    let quotient = "DIVU rd=$t rs1=$a rs2=$b";
    for code in [
        format!("(store32 $a (divu $a $b))\n {quotient}\n SW rs2=$t offset=4 rs1=$a"),
        format!(
            "(divu $a $b)\n {quotient}\n SW rs2=$t offset=0 rs1=$a\n ADDI rd=$dst rs1=$t imm=0"
        ),
        format!("(divu $a $b)\n {quotient}\n ADDI rd=$dst rs1=$t imm=1"),
    ] {
        let rule = format!("select r\n {code}");
        let steps = "  unknown $q $t\n  unknown $r (remu $a $b)\n  use division $a $b\n";
        let proof = format!("proof r\n{}{steps}", division());
        is_wrong(&prove(riscv(), &rule, &proof), "");
    }
}

/// A fact is proved for all values, so it holds for an unknown one too, but only with its
/// conditions.
#[test]
fn a_use_about_an_unknown_value_keeps_its_conditions() {
    let small = "proof r
  fact small $x $y $p
    if (ltu $x 65536)
    if (ltu $y 65536)
    if (eq $p (mul $x $y))
    (leu $p 0xfffe0001)
    with whole-numbers
";
    let ask = |a: &str, b: &str, used: &str| {
        let rule = format!("rewrite r\n (leu (mul {a} {b}) 0xfffe0001)\n (eq $a $a)");
        let steps = format!("  unknown $p (mul {a} {b})\n  use small {a} {b} {used}");
        prove(toymin(), &rule, &format!("{small}{steps}"))
    };
    let [a, b] = ["(and $a 0xffff)", "(and $b 0xffff)"];
    assert_eq!(ask(a, b, "$p"), Answer::Proved);
    is_wrong(&ask("$a", b, "$p"), "");
    is_wrong(&ask(a, "$b", "$p"), "");
    // About another value, it says nothing about this one.
    is_wrong(&ask("$a", "$b", "(mul $b $a)"), "");
}

#[test]
fn cases_must_cover_everything() {
    let gap = "the cases do not cover everything";
    let right = "(remu $a $b)\n (sub $a (mul (divu $a $b) $b))";
    // Wrong only where `$a` is 0
    let wrong = "(mul $a $b)\n (add (mul $b $a) (eq $a 0))";
    let used = "  use division $a $b\n";
    for (cases, example) in [
        // All but one value
        (
            "  case (lts $a 0)\n  case (gts $a 0)\n",
            ", for example not $a = 0x0",
        ),
        // Both are impossible, so everything is true there.
        (
            "  case (ltu $a $a)\n  case (ltu $b $b)\n",
            ", for example not $a = ",
        ),
        ("  case 0\n  case 0\n", ", for example not $a = "),
        (
            "  case (eq $a 1)\n  case (eq $b 1)\n",
            ", for example not $a = ",
        ),
    ] {
        let steps = format!("{used}{cases}");
        is_unknown(&with_division(right, &steps), &format!("{gap}{example}"));
        is_wrong(&with_division(wrong, &steps), "$a = 0x0");
        // Nobody needs the cases here, but a gap is still a mistake.
        is_unknown(&with_division("(add $a $b)\n (add $b $a)", &steps), gap);
    }
    // An impossible case is allowed, if the others cover everything.
    for cases in [
        "  case (ltu $a $a)\n  case else\n",
        "  case (ltu $a $a)\n  case (leu $b $b)\n",
        "  case 0\n  case 7\n",
        // Both hold for some values.
        "  case (ltu $a 9)\n  case (ltu 5 $a)\n",
    ] {
        let steps = format!("{used}{cases}");
        assert_eq!(with_division(right, &steps), Answer::Proved, "{cases}");
        is_wrong(&with_division(wrong, &steps), "$a = 0x0");
    }
}

/// The cases only have to cover the inputs to which the rule applies.
#[test]
fn cases_cover_what_the_rule_applies_to() {
    let cases = "  case (eq #c 1)\n  case (eq #c 2)\n";
    let rule = |condition: &str| format!("(mul $a #c)\n if {condition}\n (shl $a #(c - 1))");
    assert_eq!(
        with_division(&rule("c == 1 || c == 2"), cases),
        Answer::Proved
    );
    let right = "(mul $a #c)\n if c >= 1 && c <= 3\n (sub $a (mul $a #(1 - c)))";
    let gap = "the cases do not cover everything, for example not $a = ";
    let answer = with_division(right, cases);
    is_unknown(&answer, gap);
    is_unknown(&answer, "c = 3");
    is_wrong(&with_division(&rule("c >= 1 && c <= 3"), cases), "");
    // If it never applies, the cases cover that. It is still no proof.
    let rule = format!("rewrite r\n {}", rule("c < c"));
    let proof = format!("proof r\n{}{cases}", division());
    let error = prove_changed(toymin(), &rule, &proof, LIMIT, |_| {}).unwrap_err();
    assert_eq!(error, NEVER);
}

/// The reader refuses this too. The prover must not depend on it.
#[test]
fn a_name_means_nothing_before_its_line() {
    let steps = "  unknown $q (divu $a $b)\n  use division $q $b\n  case (ltu $q 5)\n    \
                 unknown $r (remu $a $b)\n    use division $r $b\n  case else\n";
    let rule = "rewrite r\n (remu $a $b)\n (sub $a (mul (divu $a $b) $b))";
    let proof = format!("proof r\n{}{steps}", division());
    let change = |change: fn(&mut Proof)| {
        let result = prove_changed(toymin(), rule, &proof, Duration::ZERO, change);
        result.map(|result| result.answer)
    };
    assert!(change(|_| {}).is_ok());
    let error = |name| Err(format!("the rule has no value `${name}`"));
    let changes: [(fn(&mut Proof), &str); 6] = [
        // A value in terms of itself
        (
            |proof| {
                let Step::Unknown { name, value } = &mut proof.steps[0] else {
                    panic!("{:?}", proof.steps);
                };
                *value = rules::Node::Register(name.clone());
            },
            "q",
        ),
        (|proof| proof.steps.reverse(), "q"),
        (|proof| proof.steps.truncate(0), "q"),
        (|proof| proof.cases[0].steps.reverse(), "r"),
        // What means something in one case is nothing in another one, or in all.
        (
            |proof| {
                let used = proof.cases[0].steps.pop().unwrap();
                proof.cases[1].steps.push(used);
            },
            "r",
        ),
        (
            |proof| {
                let used = proof.cases[0].steps.pop().unwrap();
                proof.steps.push(used);
            },
            "r",
        ),
    ];
    for (one, name) in changes {
        assert_eq!(change(one), error(name));
    }
    let twice = change(|proof| {
        let first = proof.steps[0].clone();
        assert!(matches!(first, Step::Unknown { .. }));
        proof.cases[1].steps.push(first);
    });
    assert_eq!(twice, Err("`$q` has a value already".into()));
}
