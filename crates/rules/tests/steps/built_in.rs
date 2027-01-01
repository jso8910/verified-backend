//! The facts of the prover that a step can name.
use prover::{Answer, StepSettings, solve_in_steps};
use rules::{
    RuleSet,
    steps::{self, BUILT_IN, Step},
    test::About,
};

use crate::{
    common::{LIMIT, Target, toymin},
    examples::{REMS, REMS_PROOF},
};

/// Proves a rule named `r` with these steps. The prover may use its own facts.
#[track_caller]
fn prove(rule: &str, steps: &str, has_built_in_fact: bool) -> Result<Answer, String> {
    toymin().with(|model| {
        let set = RuleSet::parse(model, &format!("rewrite r\n {rule}")).unwrap();
        let proof = format!("proof r\n{steps}");
        let proof = &steps::proofs(model, &proof).expect(&proof)[0];
        // The name works in the canonical text, too.
        let text = proof.text(model);
        assert_eq!(steps::proofs(model, &text).unwrap(), [proof.clone()]);
        let rule = &set.rules[0];
        let settings = StepSettings::with_built_in_fact(has_built_in_fact);
        let result = solve_in_steps(model, rule, About::Rule, proof, settings, LIMIT);
        result.map(|result| result.answer)
    })
}

/// A fact with the text that agents see, proved with bits from the use alone.
#[test]
fn each_says_what_agents_read() {
    for fact in BUILT_IN {
        let (header, body) = fact.text.split_once('\n').unwrap();
        let (conditions, statement) = body.rsplit_once('\n').unwrap();
        let ask = |statement: &str| {
            let steps = format!(
                "  fact same {header}\n  {conditions}\n    use {} $x $y\n  {statement}\n    \
                 with bits\n  use same $a $b\n",
                fact.name
            );
            prove("(add $a $b)\n (add $b $a)", &steps, true).unwrap()
        };
        assert_eq!(ask(statement), Answer::Proved);
        // It is no proof of something else.
        let answer = ask(&statement.replacen("(eq $x", "(eq $y", 1));
        assert!(matches!(answer, Answer::Unknown(_)), "{answer:?}");
    }
}

/// Agents read each of them as a block, which is the notation for their own facts.
#[test]
fn each_is_written_as_it_is_read() {
    toymin().with(|model| {
        for fact in BUILT_IN {
            // No fact of an agent can have its name.
            let block = fact.block().replacen(fact.name, "same", 1);
            let block = format!("  {}", block.replace('\n', "\n  "));
            let proofs = steps::proofs(model, &format!("proof r\n{block}\n")).unwrap();
            let [same] = &proofs[0].facts[..] else {
                panic!("one fact: {block}");
            };
            assert_eq!(same.text(model), block);
        }
    });
}

/// The prover alone only knows the fact for the operands of the rule.
#[test]
fn a_use_is_for_other_values() {
    // The unsigned fact proves a rule about signed numbers, in cases.
    let steps = REMS_PROOF.replace("use division", "use divide-unsigned");
    assert_eq!(prove(REMS, &steps, true), Ok(Answer::Proved));
    let wrong = REMS.replace("(mul (divs $a $b) $b)", "(mul (divs $a $b) (and $b -2))");
    let answer = prove(&wrong, &steps, true).unwrap();
    assert!(matches!(answer, Answer::Wrong(_)), "{answer:?}");
    // Whoever switches the facts off gets no use of them, also not in another fact.
    let in_fact = "  fact f $x\n    use divide-signed $x $x\n    (eq $x $x)\n";
    for steps in [&*steps, in_fact] {
        let error = prove(REMS, steps, false).unwrap_err();
        assert!(error.contains("a step uses a built-in fact"), "{error}");
    }
}

#[test]
fn nobody_else_has_their_names() {
    toymin().with(|model| {
        let read = |text: &str| steps::proofs(model, &format!("proof r\n{text}"));
        for name in BUILT_IN.map(|fact| fact.name) {
            let error = read(&format!("  fact {name} $x\n    (eq $x $x)\n")).unwrap_err();
            let expected = format!("`{name}` is a built-in fact. Give yours another name");
            assert!(error.contains(&expected), "{error}");
            for (values, is_right) in [("$a", false), ("$a $b", true), ("$a $b $a", false)] {
                let proof = read(&format!("  use {name} {values}\n"));
                assert_eq!(proof.is_ok(), is_right, "{proof:?}");
                if let Ok(proof) = proof {
                    assert!(matches!(&proof[0].steps[..], [Step::Use(used)] if used.fact == name));
                    assert!(proof[0].uses_built_in());
                }
            }
        }
        // A part of a name is none.
        for unknown in [
            "divide $a $b",
            "divide-signe $a $b",
            "divide-unsignedly $a $b",
        ] {
            read(&format!("  use {unknown}\n")).unwrap_err();
        }
        let own = "  fact divide $x\n    (eq $x $x)\n  use divide $a\n";
        assert!(!read(own).unwrap()[0].uses_built_in());
    });
}

/// The fact says nothing about a division by 0, so the rule stays wrong there.
#[test]
fn a_use_keeps_its_condition() {
    let rule = "(add (mul (divu $a $b) $b) (remu $a $b))\n (add $a $b)";
    let answer = prove(rule, "  use divide-unsigned $a $b\n", true).unwrap();
    assert!(matches!(answer, Answer::Wrong(_)), "{answer:?}");
}
