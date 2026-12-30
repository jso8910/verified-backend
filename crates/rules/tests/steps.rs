//! Proofs in steps: helper facts of an agent, and what must never happen with them.
#[allow(dead_code)]
mod common;

use std::time::Duration;

use prover::{Answer, InSteps, solve_in_steps};
use rules::{RuleSet, steps, test::About};

use common::{LIMIT, Target, toymin};

/// The answer for one rule with the steps for it, without the built-in fact.
#[track_caller]
fn prove(target: impl Target, rule: &str, proof: &str) -> Result<InSteps, String> {
    prove_within(target, rule, proof, LIMIT)
}

#[track_caller]
fn prove_within(
    target: impl Target,
    rule: &str,
    proof: &str,
    limit: Duration,
) -> Result<InSteps, String> {
    target.with(|model| {
        let set = RuleSet::parse(model, rule).expect(rule);
        let proofs = steps::proofs(model, proof).expect(proof);
        let ([rule], [proof]) = (&set.rules[..], &proofs[..]) else {
            panic!("one rule at a time: {rule}");
        };
        solve_in_steps(model, rule, About::Rule, proof, false, limit)
    })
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

/// Bits alone have no answer.
#[test]
fn a_remainder_without_the_built_in_fact() {
    let result = prove(toymin(), REMU, REMU_PROOF).unwrap();
    println!("{result:?}");
    assert_eq!(result.answer, Answer::Proved);
}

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

const MULHU_PROOF: &str = "proof mulhu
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
    let or1k = (isa_or1k::machine(), isa_or1k::abi::abi());
    let start = std::time::Instant::now();
    let result = prove(or1k, MULHU, MULHU_PROOF).unwrap();
    println!("{result:?} {:?}", start.elapsed());
    assert_eq!(result.answer, Answer::Proved);
}
