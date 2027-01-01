//! Rules that the prover does not decide alone, with steps that prove them. The scripted
//! client of `harness` submits the same.

pub const REMU: &str = "rewrite remu
  (remu $a $b)
  (sub $a (mul (divu $a $b) $b))
";

pub const REMU_PROOF: &str = "proof remu
  fact division $x $y
    if (ne $y 0)
    (eq $x (add (mul (divu $x $y) $y) (remu $x $y)))
    with whole-numbers
  use division $a $b
";

/// The fact that [`REMU_PROOF`] proves and uses.
pub fn division() -> &'static str {
    let (fact, _) = REMU_PROOF.split_once("  use").unwrap();
    fact.strip_prefix("proof remu\n").unwrap()
}

/// Without its header.
pub const REMS: &str = "(rems $a $b)\n (sub $a (mul (divs $a $b) $b))";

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

/// For or1k, from products of 16 bits.
pub const MULHU: &str = "select mulhu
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
