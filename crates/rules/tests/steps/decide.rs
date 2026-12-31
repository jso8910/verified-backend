//! Both questions about a rule, with the random inputs before them.
use std::time::Duration;

use prover::{Answer, Decision, Method, StepSettings, decide_in_steps, random_inputs};
use rules::{
    RuleSet,
    stack_pointer::StackPointer,
    steps,
    test::{About, Failure},
};

use crate::{
    REMU,
    common::{LIMIT, Target, Toy, toymin},
};

/// A step that says nothing.
const SAME: &str = "  fact same $x\n    (eq $x $x)\n    with bits\n  use same 1\n";

fn toymixed() -> Toy {
    (toy_isas::toymixed::machine(), toy_isas::toymixed::abi())
}

fn arm() -> Toy {
    (isa_arm::machine(), isa_arm::abi::aapcs32())
}

/// Random inputs never find an example here, for either question. So the solver answers.
#[track_caller]
fn decide(target: Toy, rule: &str, steps: &str, has_built_in: bool, limit: Duration) -> Decision {
    target.with(|model| {
        let rule = &RuleSet::parse(model, rule).expect(rule).rules[0];
        for about in [About::Rule, About::StackPointer] {
            let tested = random_inputs(model, rule, about);
            assert!(!matches!(tested, Err(Failure::Example(_))), "{tested:?}");
        }
        let proof = &steps::proofs(model, &format!("proof {}\n{steps}", rule.name)).unwrap()[0];
        let settings = StepSettings::with_built_in_fact(has_built_in);
        let decided = decide_in_steps(model, rule, proof, settings, limit);
        decided.unwrap().0
    })
}

fn of_stack_pointer(decision: &Decision) -> StackPointer {
    assert_eq!(decision.answer, Answer::Proved);
    let answer = decision.stack_pointer.as_ref().expect("it is open");
    answer.as_ref().unwrap().0.for_stack_pointer()
}

/// `$b` is in the result's register first, and is wrong there if `$a` comes after it. That
/// needs one value of `$x`, which random inputs do not find.
#[test]
fn the_solver_gets_the_question_about_the_stack_pointer() {
    let rule = "select r
  (select (eq (add $x 305419889) 0) $a $b)
  ADDI32 rd=$c rs1=$x imm=305419889
  CMOVZ rd=$b -> $dst rs1=$a rs2=$c
";
    let decision = decide(toymixed(), rule, SAME, true, LIMIT);
    assert_eq!(of_stack_pointer(&decision), StackPointer::MustNot);
}

/// `$a` never comes after `$b`, but only the fact says so: bits alone have no answer.
#[test]
fn the_steps_help_with_the_stack_pointer() {
    let rule = "select r
  (select (ne (mul (add $x $y) (sub $x $y)) (sub (mul $x $x) (mul $y $y))) $a $b)
  ADD_R rd=$s rn=$x rm=$y
  SUB_R rd=$d rn=$x rm=$y
  MUL rd=$p rm=$s rs=$d
  MUL rd=$xx rm=$x rs=$x
  MUL rd=$yy rm=$y rs=$y
  SUB_R rd=$q rn=$xx rm=$yy
  CMP_R rn=$p rm=$q
  MOV_R_COND rd=$b -> $dst rm=$a cond=ne
";
    let steps = "  fact squares $x $y
    (eq (mul (add $x $y) (sub $x $y)) (sub (mul $x $x) (mul $y $y)))
    with whole-numbers
  use squares $x $y
";
    let decision = decide(arm(), rule, steps, true, LIMIT);
    assert_eq!(of_stack_pointer(&decision), StackPointer::May);
}

/// Bits need it for this rule. Without it, they leave the rule to whole numbers.
#[test]
fn the_built_in_fact_can_be_left_out() {
    let method = |has_built_in| {
        let limit = Duration::from_secs(if has_built_in { 20 } else { 2 });
        let decision = decide(toymin(), REMU, SAME, has_built_in, limit);
        (decision.answer, decision.times.method())
    };
    assert_eq!(method(true), (Answer::Proved, Some(Method::Bits)));
    assert_ne!(method(false).1, Some(Method::Bits));
}

#[test]
fn no_time_is_no_proof() {
    for limit in [Duration::ZERO, Duration::from_nanos(1)] {
        let decision = decide(toymin(), REMU, SAME, true, limit);
        assert!(
            matches!(decision.answer, Answer::Unknown(_)),
            "{decision:?}"
        );
    }
}
