//! Proofs in steps, and what must never happen with them.
#[path = "../common/mod.rs"]
mod common;
mod decide;
mod facts;
mod text;
mod unknown;

use std::time::{Duration, Instant};

use prover::{Answer, InSteps, solve_in_steps};
use rules::{
    RuleSet,
    steps::{self, Proof},
    test::About,
};

use common::{LIMIT, Target, Toy};
use facts::MULHU_PROOF;

fn or1k() -> Toy {
    (isa_or1k::machine(), isa_or1k::abi::abi())
}

fn riscv() -> Toy {
    (isa_riscv::machine(), isa_riscv::abi::ilp32())
}

/// Proves one rule with the steps for it, without the built-in fact about division.
/// `change` can break the steps in a way that the reader would refuse.
#[track_caller]
fn prove_changed(
    target: impl Target,
    rule: &str,
    proof: &str,
    limit: Duration,
    change: impl FnOnce(&mut Proof),
) -> Result<InSteps, String> {
    let (text, steps) = (rule, proof);
    target.with(|model| {
        let set = RuleSet::parse(model, rule).expect(rule);
        let mut proofs = steps::proofs(model, proof).expect(proof);
        let ([rule], [proof]) = (&set.rules[..], &mut proofs[..]) else {
            panic!("one rule at a time: {rule}");
        };
        change(proof);
        let start = Instant::now();
        let result = solve_in_steps(model, rule, About::Rule, proof, false, limit);
        // Only a test that fails shows this.
        println!("{text}\n{steps}\n{result:?} after {:?}\n", start.elapsed());
        result
    })
}

#[track_caller]
fn prove(target: impl Target, rule: &str, proof: &str) -> Answer {
    let result = prove_changed(target, rule, proof, LIMIT, |_| {});
    result.expect(rule).answer
}

/// The answer is unknown, with this text for both people and agents.
#[track_caller]
fn is_unknown(answer: &Answer, expected: &str) {
    let Answer::Unknown(open) = answer else {
        panic!("{answer:?} should be unknown");
    };
    for text in [&open.reason, &open.for_agents] {
        assert!(text.contains(expected), "{text} has no {expected}");
    }
}

#[track_caller]
fn is_wrong(answer: &Answer, expected: &str) {
    let Answer::Wrong(example) = answer else {
        panic!("{answer:?} should be wrong");
    };
    assert!(example.contains(expected), "{example} has no {expected}");
}

const REMU: &str = "rewrite remu
  (remu $a $b)
  (sub $a (mul (divu $a $b) $b))
";

const REMU_PROOF: &str = "proof remu
  fact division $x $y
    if (ne $y 0)
    (eq $x (add (mul (divu $x $y) $y) (remu $x $y)))
    with whole-numbers
  use division $a $b
";

const MULHU: &str = "select mulhu
  (mulhu $a $b)
  SRLI rd=$ah ra=$a shamt=16
  ANDI rd=$al ra=$a imm=0xffff
  SRLI rd=$bh ra=$b shamt=16
  ANDI rd=$bl ra=$b imm=0xffff
  MUL rd=$hh ra=$ah rb=$bh
  MUL rd=$hl ra=$ah rb=$bl
  MUL rd=$lh ra=$al rb=$bh
  MUL rd=$ll ra=$al rb=$bl
  SRLI rd=$c ra=$ll shamt=16
  ADD rd=$m ra=$hl rb=$c
  ANDI rd=$ml ra=$m imm=0xffff
  ADD rd=$n ra=$lh rb=$ml
  SRLI rd=$mh ra=$m shamt=16
  SRLI rd=$nh ra=$n shamt=16
  ADD rd=$s ra=$hh rb=$mh
  ADD rd=$dst ra=$s rb=$nh
";
