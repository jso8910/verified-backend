# Work list

**State: a first version is built**, `RuleSet::missing` in `crates/rules/src/select.rs`. [The catalogue](#the-catalogue) of operations is built too. The rest is [step 3](next-steps.md). The design is [decided](decisions.md#legalization), except for phase 3.

## What it does

The LLM needs to know what to write, and the tool must know when it is finished. The list says which operations of an ISA have no rule yet.

## How it works

An entry of the list is an operation, not an instruction of LLVM's IR. LLVM translates IR into operations such as `G_ADD`, which are the same for all backends. Each backend says which ones its CPU can do, and LLVM's legalizer rewrites the others until only those are left.

`operation.rs` has one catalogue for all ISAs. The list of what an ISA should have must depend on the ISA (decided on 28 December 2026): OpenRISC can rotate, and Lanai can count ones and zeros. This is not built, so nothing reports yet that a rule for them would help:

| Phase | Entries | Where they come from |
|---|---|---|
| 1. Core | 24: any constant, the address of a symbol, `copy`, 8 for arithmetic and shifts, 2 sign extensions, 5 loads, 3 stores and 3 branches | The same for every ISA. LLVM rewrites the others into these, so they must exist. |
| 2. More operations | Multiplication, division, comparisons, `select`, rotation, minimum, counting zeros and so on | [A catalogue](decisions.md#legalization) of all 32-bit integer operations with one result, without those that LLVM never makes, reduced to those that this ISA can do. |
| 3. Larger patterns, in the [optimization harness](harnesses.md#optimization-harness) | Several operations in one instruction, or a special case, such as adding a constant, a load with an offset, or a shift and an addition | Open. Depends on the ISA. |

**Finding out what an ISA can do needs no LLM** (decided on 28 December 2026). The specification says what each instruction does, and the catalogue what each operation means. The tool compares every form with every operation, for all values, and lists the matches. `crates/model` already finds jumps, calls and returns this way. An operation then becomes legal exactly if there is a proved rule for it, as it is for multiplication today. An LLM can still suggest an operation that takes two or three instructions, if that is better than what LLVM would write.

The same search can go further. The meaning of a single instruction, such as "add a register and a shifted register", is already a pattern of phase 3. So the tool can write many rules with one instruction by itself, and prove them like all others. What is left for the LLM is what needs several instructions. See [the search that runs first](harnesses.md#the-search-runs-first).

Not solved: an instruction that adds with a carry passes a flag from one operation to the next. Rules can pass flags only between their own instructions.

An entry can need several rules. The hand-written RV32IM rules use three for constants. It can also need a `rewrite` instead, if the ISA has no such instruction.

### The catalogue

`operation.rs` has 73 operations. 34 of them are the special ones that calculate one 32-bit result from 32-bit integers. An ISA needs no rule for them. If there is one, the operation is legal and the rule selects it. If not, LLVM's legalizer writes it with others, exactly as before the catalogue had it. [Rule files](rules.md#operations) says what each one gives.

A test compares each meaning with LLVM's own code for the operation, for special and random operands. For seven there is no such code, so their meanings are compared only with a separate calculation in Rust:

| Operations of LLVM | Compared with |
|---|---|
| `G_ROTL`, `G_ROTR`, `G_FSHL`, `G_FSHR`, `G_SMIN`, `G_SMAX`, `G_UMIN`, `G_UMAX`, `G_ABS`, `G_ABDS`, `G_ABDU`, `G_UADDSAT`, `G_SADDSAT`, `G_USUBSAT`, `G_SSUBSAT`, `G_USHLSAT`, `G_SSHLSAT`, `G_CTLZ`, `G_CTTZ`, `G_CTLZ_ZERO_POISON`, `G_CTTZ_ZERO_POISON`, `G_CTLS`, `G_CTPOP`, `G_BSWAP`, `G_BITREVERSE`, `G_SCMP`, `G_UCMP` | LLVM's own code |
| `G_UAVGFLOOR`, `G_UAVGCEIL`, `G_SAVGFLOOR`, `G_SAVGCEIL`, `G_CLMUL`, `G_UBFX`, `G_SBFX` | A separate calculation in Rust |

LLVM makes the averages, `G_UBFX` and `G_SBFX` only if they are legal, so a program never needs a rule for them.

**LLVM never makes `G_CLMUL`, `G_ABDS` and `G_ABDU`** (`Operation::is_made_by_llvm`), neither from LLVM IR nor in its own rules. So a rule for them has no effect today, and they must not become entries of a list. For example, `llvm.clmul.i32` is an error on OpenRISC, although there is a rule for `clmul`. A `rewrite` or `combine` rule of ours could make them.

**A wrong combining rule of LLVM is not used for saturating shifts** (`G_USHLSAT`, `G_SSHLSAT`): `shift_of_shifted_logic_chain`, for two shifts with an `and`, `or` or `xor` in between. So our `Combiner.cpp` applies none of LLVM's combining rules to the two operations. This [exception](decisions.md#a-wrong-combining-rule-in-llvm) can go away with a version of LLVM that has [the fix](https://github.com/llvm/llvm-project/pull/241191).

LLVM also uses a rule for smaller values, by extending them first, but not for rotations, funnel shifts, `G_SCMP`, `G_UCMP` and averages: its legalizer cannot do that.

Left out, with the reason:

| Operations | Why |
|---|---|
| `G_SMULFIX`, `G_UMULFIX`, `G_SDIVFIX`, `G_UDIVFIX` and their `SAT` versions | They have a constant scale. LLVM's documentation leaves the direction of rounding open, so they have no single meaning. The designer decided to leave them out (29 December 2026). |
| `G_TRUNC_SSAT_S`, `G_TRUNC_SSAT_U`, `G_TRUNC_USAT_U` | The result has fewer than 32 bits. |
| `G_SDIVREM`, `G_UDIVREM`, and additions, subtractions and multiplications with a carry or overflow flag | Two results |
| `G_PTRMASK`, `G_PTR_ADD` | The same as `and` and `add`, whose rules select them |

Plain C has no fixed-point numbers, but Clang's `-ffixed-point` and LLVM IR do. Without rules, this happens on every ISA:

| Operation | A program that uses it |
|---|---|
| `G_SMULFIX`, `G_UMULFIX` | Compiles with LLVM's own code, which rounds down. The test runs it with 32 bits, and accepts both directions. With 64 bits, it is refused like the others. |
| `G_SMULFIXSAT`, `G_UMULFIXSAT`, `G_SDIVFIX`, `G_UDIVFIX`, `G_SDIVFIXSAT`, `G_UDIVFIXSAT` | Is refused with an error that names the operation and the function. LLVM has no code for these in GlobalISel. |

### What the first version checks

It goes through the 24 entries of phase 1. An entry is covered if a rule for its operation applies to any operands. If there are rewrites of the operation, everything in the replacement of each one must be covered too, also for a rewrite only for some operands: the compiler tries no other rule after a rewrite. So one bad rewrite makes the operation count as missing, even if another rule covers it. For an operation with a number in a replacement, such as a rotation by 8, a rule for this number is enough. For constants, it tries many numbers, and follows rewrites into other constants.

This is stricter than necessary: a rewrite that leads back to its own operation is always refused, even if its condition makes that end. An example is an addition of a large constant that becomes two additions of small ones.

`vb check-rules` prints what is missing, and `vb generate` refuses such a rule file.

It lacks:

- **All constants and offsets.** It tries many numbers, so it can miss one that no rule covers. Z3 can decide this for all of them.
- **What frames, spills and copies need.** For example, a copy must not need a third register. Today such a gap appears only when LLVM compiles a program.
- **Rules that are never used**, because another rule always wins or because LLVM never makes such a pattern. These are not wrong, but they are wasted work, and nothing reports them.
- **Comparisons that are rewritten into each other forever.** RV32IM's rules rewrite `(eq $a $b)` into `(eq (xor $a $b) 0)`, which ends because a better rule takes a comparison with 0. Without that rule, the compiler would never finish. The other operations in such a replacement are checked.
- **What is only slow.** An operation with a fallback, such as a multiplication that calls a library function, is optional. The list should show it if the ISA might do better. It also does not say that a rule only for some operands, such as rotation by a constant, has no effect without one for all.
- **A form that a program can read**, with the pattern that a rule needs for each entry.

## What is trusted

The list decides only whether something is missing, not whether a rule is correct. A mistake in it can lead to an error while compiling a program, or to slower code, but not to a wrong program. The meanings of the operations are trusted, as for the [prover](prover.md#what-is-trusted).

## How to test

- **Now:** `cargo test -p rules` has rule sets with gaps and with rewrites that never end, and compares the meanings of special operations with results from LLVM's documentation. `special_operations` in `scripts/e2e.sh ISA mc` compares them with LLVM's own code, or runs the rules if there are some. `cargo test -p cli` checks that the hand-written rules are complete.
- **Later:** the tool must find operations of OpenRISC and Lanai without help, and sets of rules without optional entries must still compile all test programs.
