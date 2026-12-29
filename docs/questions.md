# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q124. Reading or writing outside of a vector, because of an undefined index

Found while checking [LLVM's own combining and legalizing](decisions.md#one-value-one-calculation). It is about `v[i]` for a vector `v` and an index that is not constant, which works since #33.

- **What LLVM does:** it turns this into a load or store in memory. To stay inside the vector, it calculates the index as `i & 3`, for example. It may do this early, also where the program does not use the result, as in `n > 31 ? a : v[x << n]`.
- **What our proofs promise:** if `x << n` is undefined because `n` is too large, a proved rule may give any number for `(x << n) & 3`. I proved such a rule for RV32IM myself. It gives a number above a million.
- **Together,** the program could read outside of the vector, or for `v[i] = x`, write there. Nobody has run a program that goes wrong this way, or knows whether C code can lead to it. The agent found no hand-written rule that causes it. Rules by an LLM could.
- **It is a mistake in LLVM 23.1.7:** `clampVectorIndex` in `LegalizerHelper.cpp` does not fix the index with a `freeze`. LLVM's older instruction selector does, with a comment that says why (`LegalizeDAG.cpp`). I found no report of it, and main has the same code today.

- **a. A small step of our own puts a `freeze` on every variable index, before LLVM's first combining (recommended).** Then the index is one number in a register. It costs at most a copy for each such access, and `llvm/fixed.patch` does not change.
- **b. The `freeze` only in our own legalizer, and LLVM's combining rule `combine_extracted_vector_load` is switched off.** This loses an optimization, and a new version of LLVM can add another such rule.
- **c. The proofs ask for more:** a rule must also be right if an undefined operand is some unknown number. This covers all cases of this kind, also those that nobody found. But it changes the prover, and refuses rules that are right today. Nobody has checked how many.

With a and b, tests on all ISAs use such a rule, and read and write.

Blocks the merge of #36, if it belongs there. I recommend that, because a proved rule could otherwise change memory outside of a vector.

### Q125. Is a constant also calculated only once?

You decided that a value which a replacement uses more than once is [always calculated once into a register](decisions.md#one-value-one-calculation). The agent left out constants: if the value is a constant, both uses see the same number anyway, and can keep it inside the instruction.

- **a. Constants are left out (recommended).** Otherwise, `x % 10` on OpenRISC could no longer use the multiplication by a constant.
- **b. Constants too.** Then there is no exception, and some code gets larger.

Blocks the merge of #36.

The next one is Q126.
