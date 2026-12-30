#!/usr/bin/env bash
# Trial only. Deliberate mistakes in the fast version: which does the comparison find?
cd "$(dirname "$0")/../.." || exit 1
f=crates/sim/src/trial.rs; cp $f target/trial.rs.good
try() { # NAME OLD NEW
  python3 -I - "$2" "$3" <<'P' || { echo "$1: TEXT NOT FOUND"; return; }
import sys
s=open('target/trial.rs.good').read(); a,b=sys.argv[1:]
if s.count(a)<1: sys.exit(1)
open('crates/sim/src/trial.rs','w').write(s.replace(a,b,1))
P
  scripts/sim-trial/build.sh >target/mistake.log || { echo "$1: does not build"; cp target/trial.rs.good $f; return; }
  found=
  for x in rv32im/Rv32im or1k/Or1k arm7tdmi/Arm7tdmi; do for p in md5-O2 sha-O0 quicksort-O2 ${MORE-}; do
    o=$(target/debug/examples/trial ${x%/*} target/elf/${x#*/}/$p.elf compare-address-steps 200000 2>&1)
    [[ $o == same* ]] || { found="${x%/*} $p: $(grep -v '^$\|^thread\|^note' <<<"$o" | head -1 | cut -c1-90)"; break 2; }
  done; done
  single=
  for isa in rv32im or1k arm7tdmi toyflags lanai toyshort; do
    o=$(target/debug/examples/trial $isa address instructions 10 2>&1 | grep -v "^no instr")
    [[ $o == same* ]] || { single="$isa: $(grep -v '^$\|^thread\|^note\|^no instr' <<<"$o" | head -1 | cut -c1-110)"; break; }
  done
  o=$(target/debug/examples/trial rv32im - operations 2>&1)
  [[ $o == same* ]] && o="NOT FOUND" || o=$(grep "left == right" <<<"$o" | cut -c1-120)
  echo "$1 | operations: $o" >>target/mistakes-operations.txt
  echo "$1 | programs: ${found:-NOT FOUND} | single instructions: ${single:-NOT FOUND}"
}
try "carry without the carry in" "u128::from(a) + u128::from(b) + u128::from(c) > mask" "u128::from(a) + u128::from(b) > mask"
try "overflow of a subtraction with the wrong operand" "sign((a ^ b) & (a ^ difference))" "sign((a ^ b) & (b ^ difference))"
try "shift right by the width gives the value" "Op::ShiftRight if b >= width.into() => 0" "Op::ShiftRight if b > width.into() => 0"
try "signed shift fills with zeros" "(signed(a, width) >> b.min(63)) as u64 & mask" "a >> b.min(63)"
try "loads are always little-endian" "u64::from_be_bytes(all)" "u64::from_le_bytes(all).swap_bytes() >> 1"
try "the PC without the read offset" "let value = address.wrapping_add(machine.pc_read_offset)" "let value = address.wrapping_add(0)"
try "a delay slot is left out" "let next = target.filter(|_| slots == 0);" "let next = target;"
try "a register is written before the others are read" "if register_effects == 1
                    && parts.effects.len() == 1" "if register_effects >= 1
                    && !parts.effects.is_empty()"
try "the cycles of a branch that is not taken" "[with, without, any]" "[with, with, any]"
try "what a guard protects counts as known afterwards" "t.known.truncate(known);" ""
try "undefined cases are ignored" "t.step(Op::Stop, 1, [a, 0, 0])?;" "let _ = a;"
try "alignment is not checked" "if machine.strict_alignment && address" "if false && address"
cp target/trial.rs.good $f
