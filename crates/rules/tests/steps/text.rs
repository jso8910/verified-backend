//! Proofs written as text, as a file with stored proofs has them.
use rules::steps;

use crate::{
    MULHU_PROOF, REMU_PROOF,
    common::Target,
    examples::{REMS_PROOF, division},
    or1k,
};

/// Everything that a proof can have, in the one notation.
const EVERYTHING: &str = "proof r
  fact one $x
    if (ne $x 0)
    if #(1 << 4)
    (geu $x 1)
    with bits
  fact two $x $y
    if $y
    use one $x
    use one -5
    (eq (add $x $y) (add $y $x))
    with whole-numbers
  fact none
    1
  unknown $q (divu $a #(c + 1))
  use one $q
  use none
  then (add $q 1)
  then (add 1 $q)
    with bits
  then $q
    with whole-numbers
  case (lts $q 0)
    unknown $r (sub r1 $q)
    use two $r #c
  case $b
  case else
    use two $b 4294967295
";

/// Q465. The limit was chosen with the numbers of the examples.
#[test]
fn every_part_of_a_proof_is_a_step() {
    or1k().with(|model| {
        let count = |text: &str| steps::proofs(model, text).unwrap()[0].count();
        assert_eq!(count(REMU_PROOF), 2);
        let rems = format!("proof rems\n{}{REMS_PROOF}", division());
        assert_eq!(count(&rems), 1 + 12 + 4);
        assert_eq!(count(MULHU_PROOF), 9);
        // Three facts with two uses, six steps, three cases with three steps.
        assert_eq!(count(EVERYTHING), 3 + 2 + 6 + 3 + 3);
    });
}

#[test]
fn a_proof_is_written_as_it_is_read() {
    or1k().with(|model| {
        let text = |text: &str| {
            let proofs = steps::proofs(model, text).unwrap();
            let [proof] = &proofs[..] else {
                panic!("one proof: {text}");
            };
            let written = proof.text(model);
            assert_eq!(&steps::proofs(model, &written).unwrap()[0], proof);
            written
        };
        for same in [EVERYTHING, REMU_PROOF] {
            assert_eq!(text(same), same);
        }
        // With lines that go on in the next one.
        text(MULHU_PROOF);
        // Comments, spaces and other ways to write a number do not count.
        let other = EVERYTHING
            .replace("\n    ", "\n       ")
            .replace("\n  ", "\n   ")
            .replace("4294967295", "0xffff_ffff ; all")
            .replace("(sub r1 ", "(sub sp ")
            .replace("(eq (add $x $y) ", "(eq (add $x $y)\n");
        assert_ne!(other, EVERYTHING);
        assert_eq!(text(&other), EVERYTHING);
    });
}
