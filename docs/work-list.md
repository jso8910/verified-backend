# Work list

**State: a first version is built**, `RuleSet::missing` in `crates/rules/src/select.rs`. The rest is [step 3](next-steps.md). What is not marked as decided, here or in [decisions](decisions.md), is Claude's proposal, and an open question until the designer approves it.

## What it does

The LLM needs to know what to write, and the tool must know when it is finished. The list says which operations of an ISA have no rule yet.

## How it works

An entry of the list is an operation, not an instruction of LLVM's IR. LLVM translates IR into operations such as `G_ADD`, which are the same for all backends. Each backend says which ones its CPU can do, and LLVM's legalizer rewrites the others until only those are left.

Today, `operation.rs` has one list for all ISAs. That is not enough (decided on 28 December 2026): OpenRISC can rotate, and Lanai can count ones and zeros, but rules cannot use these instructions directly. The list must depend on the ISA:

| Phase | Entries | Where they come from |
|---|---|---|
| 1. Core | 24: any constant, the address of a symbol, `copy`, 8 for arithmetic and shifts, 2 sign extensions, 5 loads, 3 stores and 3 branches | The same for every ISA. LLVM rewrites the others into these, so they must exist. |
| 2. More operations | Multiplication, division, comparisons, `select`, rotation, minimum, counting zeros and so on | A catalogue of all operations that LLVM can make, reduced to those that this ISA can do. |
| 3. Larger patterns, in the [optimization harness](harnesses.md#optimization-harness) | Several operations in one instruction, or a special case, such as adding a constant, a load with an offset, or a shift and an addition | Open. Depends on the ISA. |

**Finding out what an ISA can do needs no LLM** (decided on 28 December 2026). The specification says what each instruction does, and the catalogue what each operation means. The tool compares every form with every operation, for all values, and lists the matches. `crates/model` already finds jumps, calls and returns this way. An operation then becomes legal exactly if there is a proved rule for it, as it is for multiplication today. An LLM can still suggest an operation that takes two or three instructions, if that is better than what LLVM would write.

The same search can go further. The meaning of a single instruction, such as "add a register and a shifted register", is already a pattern of phase 3. So the tool can write many rules with one instruction by itself, and prove them like all others. What is left for the LLM is what needs several instructions. See [the search that runs first](harnesses.md#the-search-runs-first).

Not solved: an instruction that adds with a carry passes a flag from one operation to the next. Rules can pass flags only between their own instructions.

An entry can need several rules. The hand-written RV32IM rules use three for constants. It can also need a `rewrite` instead, if the ISA has no such instruction.

### What the first version checks

It goes through the 24 entries of phase 1. An entry is covered if a rule for its operation applies to any operands. A `rewrite` counts only if everything in its replacement is covered too, and a rewrite into itself never counts. For constants, it tries many numbers. `vb check-rules` prints what is missing, and `vb generate` refuses such a rule file.

It lacks:

- **All constants and offsets.** It tries many numbers, so it can miss one that no rule covers. Z3 can decide this for all of them.
- **What frames, spills and copies need.** For example, a copy must not need a third register. Today such a gap appears only when LLVM compiles a program.
- **Rules that are never used**, because another rule always wins or because LLVM never makes such a pattern. These are not wrong, but they are wasted work, and nothing reports them.
- **What is only slow.** An operation with a fallback, such as a multiplication that calls a library function, is optional. The list should show it if the ISA might do better.
- **A form that a program can read**, with the pattern that a rule needs for each entry.

## What is trusted

The list decides only whether something is missing, not whether a rule is correct. A mistake in it can lead to an error while compiling a program, or to slower code, but not to a wrong program. The meanings of the operations are trusted, as for the [prover](prover.md#what-is-trusted).

## How to test

- **Now:** `cargo test -p rules` has rule sets with gaps and with rewrites that never end. `cargo test -p cli` checks that the hand-written rules are complete.
- **Later:** the tool must find operations of OpenRISC and Lanai without help, and sets of rules without optional entries must still compile all test programs.
