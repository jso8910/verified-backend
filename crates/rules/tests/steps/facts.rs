//! Helper facts of an agent.
use std::time::Duration;

use prover::{Answer, Method, NEVER, solve_in_steps, solve_with};
use rules::{
    Node, RuleSet,
    steps::{self, Proof, Step, Use},
    test::About,
};

use crate::{
    MULHU, REMU, REMU_PROOF,
    common::{LIMIT, Target, toymin},
    is_unknown, is_wrong, or1k, prove, prove_changed, riscv,
};

/// Without the use, bits have no answer, and leave it to whole numbers.
#[test]
fn a_remainder_without_the_built_in_fact() {
    let limit = Duration::from_secs(20);
    let ask = |proof: &str, limit| {
        let result = prove_changed(toymin(), REMU, proof, limit, |_| {}).unwrap();
        assert_eq!(result.facts.len(), 1);
        assert_eq!(result.facts[0].0, "division");
        assert_eq!(result.facts[0].1.method(), Some(Method::WholeNumbers));
        (result.answer, result.times.method())
    };
    let expected = (Answer::Proved, Some(Method::Bits));
    assert_eq!(ask(REMU_PROOF, limit), expected);
    let unused = REMU_PROOF.replace("  use division $a $b\n", "");
    let (_, method) = ask(&unused, Duration::from_secs(2));
    assert_eq!(method, Some(Method::WholeNumbers));

    // The fact says nothing for other values.
    let other = REMU_PROOF.replace("use division $a $b", "use division $b $a");
    let (_, method) = ask(&other, Duration::from_secs(2));
    assert_eq!(method, Some(Method::WholeNumbers));
}

pub const MULHU_PROOF: &str = "proof mulhu
  fact small $x $y
    if (ltu $x 65536)
    if (ltu $y 65536)
    (leu (mul $x $y) 0xfffe0001)
    with whole-numbers
  fact upper $x $z
    if (ltu $z 65536)
    (eq (mulhu $x (shl $z 16))
      (add (mul (shru $x 16) $z) (shru (mul (and $x 0xffff) $z) 16)))
    with whole-numbers
  fact low $x $z
    (eq (and (mul $x $z) 0xffff) (and (mul (and $x 0xffff) $z) 0xffff))
    with bits
  fact join $x $p $q
    if (ltu $p 65536)
    if (ltu $q 65536)
    (eq (mulhu $x (add (shl $p 16) $q))
      (add (add (mulhu $x (shl $p 16)) (shru (mulhu $x (shl $q 16)) 16))
        (shru (add (and (mul $x $p) 0xffff) (and (mulhu $x (shl $q 16)) 0xffff)) 16)))
    with whole-numbers
  use small $al $bh
  use upper $a $bh
  use upper $a $bl
  use low $a $bh
  use join $a $bh $bl
";

/// The upper half of a product from four products of 16 bits.
#[test]
fn a_product_in_halves() {
    assert_eq!(prove(or1k(), MULHU, MULHU_PROOF), Answer::Proved);
    // The carry of a sum gets lost, with the same steps.
    let wrong = MULHU.replace("ADD rd=$n ra=$lh rb=$ml", "ADD rd=$n ra=$lh rb=$m");
    is_wrong(&prove(or1k(), &wrong, MULHU_PROOF), "");
    // Every fact is needed.
    let missing = MULHU_PROOF.replace("  use join $a $bh $bl\n", "");
    let limit = Duration::from_secs(5);
    let result = prove_changed(or1k(), MULHU, &missing, limit, |_| {});
    is_unknown(&result.unwrap().answer, "it is not decided");
}

/// Whole numbers leave out a use with an operation that they do not know, and answer
/// without it. The answer says so, to an agent only if it has chosen them.
#[test]
fn whole_numbers_leave_out_a_use() {
    let xor = "  fact swap $x $y\n    (eq (xor $x $y) (xor $y $x))\n    with bits\n";
    let left_out = "Whole numbers left out the use of a fact, because they do not know `Xor`";
    let ask = |rule: &str, steps: &str, limit| {
        let name = rule.split_whitespace().nth(1).unwrap();
        let proof = format!("proof {name}\n{xor}{steps}");
        prove_changed(toymin(), rule, &proof, limit, |_| {}).unwrap()
    };
    // Bits have no answer, with and without it.
    let limit = Duration::from_secs(2);
    let result = ask(REMU, "  use swap $a $b\n", limit);
    assert_eq!(result.answer, Answer::Proved);
    assert_eq!(result.times.method(), Some(Method::WholeNumbers));

    // Without another use, the claim is open.
    let about = |used: &str, conclusion: &str| {
        let fact = format!(
            "  fact other $x $y\n{used}    {conclusion}\n    with whole-numbers\n  \
             use other $a $b\n"
        );
        ask(REMU, &fact, limit).answer
    };
    let used = "    use swap $x $y\n";
    let true_one = "(eq (mul $x $y) (mul $y $x))";
    assert_eq!(about(used, true_one), Answer::Proved);
    // The factors of a prime.
    let open = "(ne (mul $x $y) 2147483647)";
    let small = "    if (ltu $x 65536)\n    if (ltu $y 65536)\n";
    let used_too = &format!("{small}{used}");
    let Answer::Unknown(reasons) = about(used_too, open) else {
        panic!("nobody finds that out so fast");
    };
    for text in [&reasons.reason, &reasons.for_agents] {
        assert!(text.contains(left_out), "{text}");
    }
    assert!(!reasons.for_agents.contains("2s"), "{}", reasons.for_agents);
    // What it says is still true, so an example against the claim is one.
    let example = "the fact `other`: it is wrong for $x = ";
    is_unknown(&about(used, "(ltu $x $y)"), example);

    // Nobody has chosen a method for the rule. It is about the factors of a larger prime.
    let open = "rewrite r\n (select (eq (mulhu $a $b) 0x1fffffff) (eq (mul $a $b) -1) 0)\n \
                (ltu $a $a)";
    let result = ask(open, "  use swap $a $b\n", Duration::from_secs(1));
    let Answer::Unknown(reasons) = result.answer else {
        panic!("{result:?}");
    };
    assert!(reasons.reason.contains(left_out), "{}", reasons.reason);
    assert!(!reasons.for_agents.contains("hole numbers"));
}

/// A fact about products of numbers below 2^16. `(mul $a $b)` can be more.
const SMALL: &str = "  fact small $x $y
    if (ltu $x 65536)
    if (ltu $y 65536)
    (leu (mul $x $y) 0xfffe0001)
    with whole-numbers
";

/// If a use were true without its conditions, it would prove these rules.
#[test]
fn a_use_keeps_its_conditions() {
    let rewrite = |a: &str, b: &str| {
        let rule = format!("rewrite r\n (leu (mul {a} {b}) 0xfffe0001)\n (eq $a $a)");
        prove(
            toymin(),
            &rule,
            &format!("proof r\n{SMALL}  use small {a} {b}"),
        )
    };
    let half = |name| format!("(and ${name} 0xffff)");
    assert_eq!(rewrite(&half("a"), &half("b")), Answer::Proved);
    is_wrong(&rewrite("$a", "$b"), "");
    // Each condition counts.
    is_wrong(&rewrite(&half("a"), "$b"), "");
    is_wrong(&rewrite("$a", &half("b")), "");

    // Conditions of a fact that another fact uses.
    let rule = "rewrite r\n (leu (mul $a $b) 0xfffe0001)\n (eq $a $a)";
    let about_all = "  fact all $x $y\n    use small $x $y\n    (leu (mul $x $y) 0xfffe0001)\n";
    for method in ["", "    with bits\n", "    with whole-numbers\n"] {
        let proof = format!("proof r\n{SMALL}{about_all}{method}  use all $a $b");
        is_unknown(
            &prove(toymin(), rule, &proof),
            "the fact `all`: it is wrong for $x = ",
        );
    }

    // The same with values that instructions calculate.
    let select = |mask| {
        let rule = format!(
            "select r\n (leu (mul $a $b) 0xfffe0001)\n ANDI rd=$x ra=$a imm=0xffff\n \
             ANDI rd=$y ra=$b imm={mask}\n MOVHI rd=$t imm=1\n SRLI rd=$dst ra=$t shamt=16"
        );
        prove(or1k(), &rule, &format!("proof r\n{SMALL}  use small $x $y"))
    };
    is_wrong(&select("0xffff"), "");
}

#[test]
fn facts_use_only_facts_that_are_proved() {
    let rule = "rewrite r\n (mul $a $b)\n (add (mul $a $b) 1)";
    let proof = "proof r
  fact first $x $y
    (eq (mul $x $y) (add (mul $x $y) 1))
  fact second $x $y
    (eq (mul $x $y) (add (mul $x $y) 1))
  use first $a $b
";
    // The reader refuses a circle. The prover must not depend on that.
    for name in ["first", "second", "other"] {
        let used = |proof: &mut Proof| {
            let variables = proof.facts[0].variables.iter().cloned();
            let values = variables.map(Node::Register).collect();
            let fact = name.into();
            proof.facts[0].uses.push(Use { fact, values });
        };
        let error = prove_changed(toymin(), rule, proof, LIMIT, used).unwrap_err();
        assert!(
            error.contains(&format!("the fact `{name}` is not proved")),
            "{error}"
        );
    }
    let unknown = |proof: &mut Proof| proof.facts.clear();
    let error = prove_changed(toymin(), rule, proof, LIMIT, unknown).unwrap_err();
    assert!(error.contains("the fact `first` is not proved"), "{error}");
    // Another number of values.
    let proof = "proof r\n  fact f $x\n    (eq $x $x)\n  use f $a";
    let none = |proof: &mut Proof| {
        let Some(Step::Use(used)) = proof.steps.first_mut() else {
            panic!("the first step is a use");
        };
        used.values.clear();
    };
    let error = prove_changed(toymin(), rule, proof, LIMIT, none).unwrap_err();
    assert!(error.contains("another number of values"), "{error}");
}

/// Then nothing is asked about the rule, and it is never called wrong.
#[test]
fn a_fact_without_a_proof_is_named() {
    let wrong = "rewrite r\n (mul $a $b)\n (add (mul $a $b) 1)";
    let right = "rewrite r\n (mul $a $b)\n (mul $b $a)";
    let good = "  fact good $x\n    (eq $x $x)\n";
    let ask = |rule: &str, facts: &str, limit| {
        let proof = format!("proof r\n{good}{facts}  use good $a");
        prove_changed(toymin(), rule, &proof, limit, |_| {}).unwrap()
    };
    for rule in [wrong, right] {
        for (facts, expected) in [
            (
                "  fact f $x $y\n    if (eq $x 7)\n    (ne (add $x $y) 0)\n",
                "the fact `f`: it is wrong for $x = 0x7, $y = 0xfffffff9",
            ),
            (
                "  fact f $x\n    (eq (mul $x $x) 1)\n    with whole-numbers\n",
                "the fact `f`: it is wrong for $x = ",
            ),
            ("  fact f\n    0\n", "the fact `f`: it is wrong"),
            // Every value but 0 is a true condition, for a proof as for a use.
            (
                "  fact f $x\n    if $x\n    (eq $x 1)\n",
                "the fact `f`: it is wrong for $x = ",
            ),
            // It would prove everything, but nobody can use it.
            (
                "  fact f $x\n    if (ltu $x $x)\n    0\n",
                "the fact `f`: its conditions are never all true",
            ),
        ] {
            let result = ask(rule, facts, LIMIT);
            is_unknown(&result.answer, expected);
            assert_eq!(result.facts.len(), 2);
            assert_eq!(result.times.method(), None);
        }
        // Without time, nothing is proved, also not the first fact.
        let result = ask(rule, "", Duration::ZERO);
        is_unknown(&result.answer, "the fact `good`: it is not ");
        assert_eq!(result.facts.len(), 1);
    }
    // Only who has chosen whole numbers hears what they do not know.
    let xor = "proof r\n  fact f $x $y\n    (eq (xor $x $y) (xor $y $x))\n";
    let expected = "the fact `f`: whole numbers do not know `Xor`";
    for (method, limit, expected) in [
        ("    with whole-numbers", LIMIT, [expected; 2]),
        (
            "",
            Duration::ZERO,
            ["Whole numbers do not know `Xor`", "the time was not enough"],
        ),
    ] {
        let proof = format!("{xor}{method}");
        let result = prove_changed(toymin(), right, &proof, limit, |_| {}).unwrap();
        let Answer::Unknown(open) = result.answer else {
            panic!("{:?}", result.answer);
        };
        let texts = [open.reason, open.for_agents];
        for (text, expected) in texts.iter().zip(expected) {
            assert!(text.contains(expected), "{text}");
        }
        let names = texts[1].contains("hole numbers");
        assert_eq!(names, !method.is_empty(), "{}", texts[1]);
    }
}

/// A use adds no assumption about the rule, so each of these stays as wrong as without it.
#[test]
fn a_use_hides_nothing() {
    let proof = format!(
        "proof r\n{SMALL}  fact square $x\n    (eq (mul $x $x) (mul $x $x))\n  \
         fact zero $x\n    (eq (shl 0 $x) 0)\n"
    );
    let mul = "(mul $a $b)\n MUL rd=$dst ra=$a rb=$b";
    for (rule, uses) in [
        // A result that is undefined where the product is 32 or more.
        (
            "rewrite r\n (and (mul $a $b) 0)\n (shl 0 (mul $a $b))".to_owned(),
            "  use zero (mul $a $b)\n",
        ),
        // Another value, a store too many, and one that is missing.
        (
            format!("select r\n {mul}\n").replace("rb=$b", "rb=$a"),
            "  use square $dst\n",
        ),
        (
            format!("select r\n {mul}\n SW offset=0 ra=$a rb=$dst"),
            "  use small $dst $dst\n  use square $dst\n",
        ),
        (
            "select r\n (store32 $a (mul $a $b))\n MUL rd=$t ra=$a rb=$b\n \
             SW offset=4 ra=$a rb=$t"
                .to_owned(),
            "  use small $t $a\n  use square $t\n",
        ),
    ] {
        or1k().with(|model| {
            let set = RuleSet::parse(model, &rule).expect(&rule);
            let (alone, _) = solve_with(model, &set.rules[0], About::Rule, None, LIMIT).unwrap();
            is_wrong(&alone, "");
            is_wrong(&prove(model, &rule, &format!("{proof}{uses}")), "");
        });
    }
}

/// The prover checks this itself, whoever has read the steps.
#[test]
fn steps_of_another_rule_are_refused() {
    let rule = "rewrite r\n (mul $a $b)\n (mul $b $a)";
    for (proof, expected) in [
        (REMU_PROOF, "the steps are for remu, and not for r"),
        (
            "proof r\n  fact f $x\n    1\n  use f $c",
            "the rule has no value `$c`",
        ),
    ] {
        let error = prove_changed(toymin(), rule, proof, LIMIT, |_| {}).unwrap_err();
        assert_eq!(error, expected);
    }
}

/// What a use says is true in every state, so it adds no contradiction. One in the rule
/// itself is still found.
#[test]
fn a_rule_that_never_applies_is_not_proved() {
    // The solver only sees the second contradiction with the real product.
    for condition in ["c < c", "c * c == 2"] {
        let rule = format!("rewrite r\n (mul $a #c)\n if {condition}\n (mul #c $a)");
        let proof = format!("proof r\n{SMALL}  use small $a #c");
        let error = prove_changed(toymin(), &rule, &proof, LIMIT, |_| {}).unwrap_err();
        assert_eq!(error, NEVER, "{condition}");
    }
}

/// Q264: also if the rule does not name them.
#[test]
fn steps_can_name_registers_that_never_change() {
    let rule = "select r\n (add $a 1)\n ADDI rd=$dst rs1=$a imm=1";
    let steps = "proof r\n  fact f $x\n    (eq (add $x 0) $x)\n  use f sp\n";
    let ask = |register: &str| {
        let proof = format!("{steps}  use f {register}\n  unknown $q {register}\n");
        prove_changed(riscv(), rule, &proof, LIMIT, |_| {})
    };
    assert_eq!(ask("zero").unwrap().answer, Answer::Proved);
    let error = ask("ra").unwrap_err();
    assert!(error.contains("other code can change it"), "{error}");
}

/// 2^61 - 1 is a prime number and both factors are below 2^31, so this rule never applies.
/// That takes the solver too long. The claim itself is easy.
#[test]
fn a_rule_without_an_example_is_not_proved() {
    let rule = "rewrite r\n (add (mul $a #c) #d)\n \
                if c > 1 && d > 1 && c * d == 2305843009213693951\n (add #d (mul #c $a))";
    let proof = format!("proof r\n{SMALL}  use small $a #c");
    let result = prove_changed(toymin(), rule, &proof, Duration::from_secs(4), |_| {});
    let proved = matches!(&result, Ok(result) if result.answer == Answer::Proved);
    assert!(!proved, "{result:?}");
}

/// Steps that say nothing useful change no answer, for both questions about a rule.
#[test]
fn other_answers_stay_the_same() {
    let proof = "proof r\n  fact f $x\n    (ltu (shru $x 1) 0x80000000)\n";
    or1k().with(|model| {
        for (rule, uses) in [
            (
                "(add $a #c)\n ADDI rd=$dst ra=$a imm=c",
                "  use f $dst\n  use f #(c << 40)\n  use f sp\n",
            ),
            ("(add $a 1)\n ADDI rd=$dst ra=$a imm=2", "  use f $dst\n"),
            (
                "(add $a 8)\n ADDI rd=$t ra=$a imm=4\n ADDI rd=$dst ra=$t imm=4",
                "  use f (add $t $dst)\n",
            ),
            ("(add $a sp)\n ADD rd=$dst ra=$a rb=sp", "  use f sp\n"),
            (
                "(value @s)\n MOVHI rd=$t imm=reloc(\"hi\", @s)\n \
              ORI rd=$dst ra=$t imm=reloc(\"lo\", @s)",
                "  use f @s\n",
            ),
            (
                "(add $a #c)\n ADDI rd=$dst ra=$a imm=c",
                "  unknown $q (mul $a #c)\n  case (eq $dst 5)\n    unknown $r $dst\n  case else\n",
            ),
            (
                "(add $a 1)\n ADDI rd=$dst ra=$a imm=2",
                "  unknown $q $a\n  unknown $r $dst\n",
            ),
            (
                "(add $a 8)\n ADDI rd=$t ra=$a imm=4\n ADDI rd=$dst ra=$t imm=4",
                "  case $a\n    unknown $q $t\n    use f $q\n  case (eq $a 0)\n",
            ),
            (
                "(add $a sp)\n ADD rd=$dst ra=$a rb=sp",
                "  unknown $q sp\n  case (ltu sp $a)\n  case else\n",
            ),
            (
                "(value @s)\n MOVHI rd=$t imm=reloc(\"hi\", @s)\n \
                 ORI rd=$dst ra=$t imm=reloc(\"lo\", @s)",
                "  unknown $q @s\n  unknown $r $t\n",
            ),
        ] {
            let set = RuleSet::parse(model, &format!("select r\n {rule}")).expect(rule);
            let rule = &set.rules[0];
            let steps = &steps::proofs(model, &format!("{proof}{uses}")).unwrap()[0];
            for about in [About::Rule, About::StackPointer] {
                let alone = solve_with(model, rule, about, None, LIMIT);
                let ours = solve_in_steps(model, rule, about, steps, true, LIMIT);
                let kind = std::mem::discriminant;
                match (alone, ours) {
                    (Ok((alone, _)), Ok(ours)) => {
                        assert_eq!(kind(&alone), kind(&ours.answer), "{ours:?}");
                    }
                    (alone, ours) => {
                        assert_eq!(alone.err(), ours.err(), "{about:?}");
                    }
                }
            }
        }
    });
}
