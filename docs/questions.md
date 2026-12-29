# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

None, except for [Q37](#before-the-search-of-phase-b).

## Before the search of phase B

### Q37. Costs of instructions

[The proposed tables](instruction-costs.md) give each kind of instruction a cost, with the place in a manual. Until you approve them, every instruction costs 1, as decided, so nothing here is provisional.

1. **Are the processors right?** Ibex for RV32IM, ARM7TDMI for ARM, OR1200 for OpenRISC, and LLVM's own timings for Lanai, which has no public ones.
2. **ARM's multiplications depend on the size of a factor.** Recommended: count them as for a factor of 16 bits, so `mul` costs 3. The alternative is the slowest case, 5, which would replace more multiplications with shifts and additions.
3. **May an instruction have a second cost, for when its condition is false?** A branch that is not taken costs 1 on Ibex and ARM, and a taken one 3. On ARM, a skipped conditional instruction costs 1.
   - **a. Yes (recommended).** The simulator knows whether the condition was true, so the numbers of the benchmark become more exact. Comparing two sides of a rule uses the higher cost, because nobody knows the condition there.
   - **b. No, one number for each instruction.** Simpler, but a loop's last branch and every skipped instruction count too much.

Blocks the search and the costs in phase B. Phase A does not need it.
