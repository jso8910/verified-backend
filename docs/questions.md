# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Provisional choices to confirm

### Q38. How the prover asks about a sequence of instructions

**Provisional since 29 December 2026.** The review of unit 2 found two ways to get a false proof by a small mistake of the caller: forgetting to show the conditions that a sequence needs, and asking with a wrong width.

1. **One method asks a question about a sequence.** It passes the definitions itself, shows every condition first, and has an answer of its own for one that fails. The alternative is to leave this to each caller, with a comment.
2. **Some unusual instructions are refused in a sequence:** accesses that are not 1, 2, 4, 8 or 16 bytes, registers used with another width than their own, and two writes of one instruction to the same place, also if both values are equal. No ISA here needs them. The alternative is to describe them too, which is more work.

- **Why:** both are the strictest option, which refuses more.
- **Commit:** being written, on the branch `one-claim`. It will be named here.
- **To undo it:** remove the method and call the parts directly. For 2, extend `crates/model/src/sequence.rs`.

### Q39. Unaligned accesses

**Provisional since 29 December 2026.** A rule may do anything where [the pattern is undefined](decisions.md#prover), and an unaligned load or store counts as undefined. That is right only if none reaches the rules. The legalizer splits them if the ISA has `strict_alignment`, as all eight ISAs do. For an ISA without it, such as some of the random test ISAs, LLVM keeps unaligned accesses. A wrong rule for them could then be proved.

- **a. An unaligned access is undefined only if the ISA has `strict_alignment` (chosen).** Otherwise a rule must be right for unaligned addresses too, or it is refused.
- **b. Always split unaligned accesses.** Slower code on such ISAs.
- **c. Refuse such ISAs for now.** This would also refuse test ISAs that work today.

- **Why:** a refuses more rules than today and is exact. c refuses even more, but would take away tests that exist.
- **Commit:** part of unit 4, the prover. It will be named here.
- **To undo it:** the condition is in one place, where the operations say when they are undefined.

## Before the search of phase B

### Q37. Costs of instructions

[The proposed tables](instruction-costs.md) give each kind of instruction a cost, with the place in a manual. Until you approve them, every instruction costs 1, as decided, so nothing here is provisional.

1. **Are the processors right?** Ibex for RV32IM, ARM7TDMI for ARM, OR1200 for OpenRISC, and LLVM's own timings for Lanai, which has no public ones.
2. **ARM's multiplications depend on the size of a factor.** Recommended: count them as for a factor of 16 bits, so `mul` costs 3. The alternative is the slowest case, 5, which would replace more multiplications with shifts and additions.
3. **May an instruction have a second cost, for when its condition is false?** A branch that is not taken costs 1 on Ibex and ARM, and a taken one 3. On ARM, a skipped conditional instruction costs 1.
   - **a. Yes (recommended).** The simulator knows whether the condition was true, so the numbers of the benchmark become more exact. Comparing two sides of a rule uses the higher cost, because nobody knows the condition there.
   - **b. No, one number for each instruction.** Simpler, but a loop's last branch and every skipped instruction count too much.

Blocks the search and the costs in phase B. Phase A does not need it.
