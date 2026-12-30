# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q197. How are the hints for vectors switched off, so that a program's own vectors still work?

The final tests and the merge of [#38](https://github.com/jso8910/verified-backend/pull/38) with the clear errors wait for this, from now on. The first small test with a real LLM does not.

[Decided in Q193](decisions.md#c-features-that-are-refused): Clang makes no vectors out of loops for our targets, but vectors that a program writes itself still work. An agent built this by telling LLVM that our targets have no vector registers. That has a side effect: LLVM also switches off another optimization, `VectorCombine`. The coordinator checked this in LLVM's source (`VectorCombine::run`).

Because of it, two of GCC's test programs that calculate with vectors are refused now, with a clear error: `scal-to-vec1` at `-O1`, `-O2` and `-O3`, and `scal-to-vec2` at `-O2` and `-O3`. They worked there before. At `-O0` and `-Os`, both were refused before too. The agent compared all 1,514 programs at `-O1`, `-O2` and `-Os` on RV32IM, OpenRISC and ARM, and no other one is newly refused. The coordinator did not repeat this comparison.

- **a) Keep it, and list the two programs as refused.** The least work. But it changes Q193: some programs with their own vectors are refused until [calculations with vectors](decisions.md#calculations-with-vectors) are built.
- **b) Delete the hints from the loops instead, before LLVM's optimizer starts. Recommended.** This needs a small pass of our own in the generated compiler. LLVM's other optimizations stay as they were, so both programs should work as before. This is not tried yet, and the tests run again.
- **c) Undo it, and only correct the documentation.** Q193 allows this if the change becomes a lot of work. A hint can then still change how a sum of `float` values is rounded.

### Q199. Does `-Werror` make our warning for `-g` an error?

The merge of [#38](https://github.com/jso8910/verified-backend/pull/38) with the clear errors can wait for this, because it is a small change. It should be decided together with Q197, so that the final tests run only once.

[Decided](decisions.md#version-1) is that `-g` gives a warning, because the program is still correct without debug information. [Also decided](decisions.md#c-features-that-have-no-effect) is a warning for `-funwind-tables` and similar options, because some build systems always pass them. As it is built now, `-Werror` makes the first one an error, but not the second one. This is in the documentation of the branch, and an agent tested it. So a project that compiles with `-g -Werror` cannot be built.

- **a) Leave it, and document it.** Whoever uses `-g -Werror` has to remove one of the two.
- **b) The warning for `-g` never becomes an error. Recommended.** Many build systems pass `-g`, and the program is the same with and without it.
- **c) Both follow `-Werror`.** Then projects that always pass `-funwind-tables` with `-Werror` cannot be built either.

### Q196. How many operations with swappable operands may a pattern have?

Nothing waits for this. It belongs to the later corrections after the review of main, and it should be decided before the first full run with an LLM.

For an operation such as `add`, the compiler tries both orders of the operands. With several in one pattern, it tries all combinations, so each one more doubles the work. The rule check allows up to 32 nodes in a pattern, and does not limit these operations. An agent measured the compiler for toyshort at `-O0` (30 December 2026), for each place in a program that has the rule's shape:

| Such operations in the pattern | Combinations | Time |
|---|---|---|
| 8 | 256 | about 0.3 ms |
| 10 | 1,024 | about 1 ms |
| 12 | 4,096 | about 4 ms |
| 15 | 32,768 | about 42 ms |

The coordinator counted them in all our hand-written rules: none has more than 2.

- **a) No limit.** A rule with 15 such operations can make the compiler slow. An LLM could write one without noticing.
- **b) At most 10. Recommended.** The rule check refuses more, and says why. At 10, all combinations take about 1 ms.
- **c) Try the orders at each operation by itself,** so that the work no longer doubles. That changes the code that matches rules in the compiler, and its copy in the tool.

### Q198. Can a run continue if nobody knows whether one of its rules may move the stack pointer?

Nothing waits for this. The first small test uses what is decided now. It should be decided before the first full run with an LLM.

[A run asks this question again](decisions.md#details-of-the-selection-harness) for each accepted rule when it continues (Q184). Without an answer in time, the run does not continue. But a rule can also be accepted without ever having an answer (Q181). It then counts as a rule that may not move the stack pointer. If the solver never finds an answer for it, the run can never continue, even if no entry of the work list depends on the answer. This follows from the two decisions. It has not happened yet.

- **a) Keep it.** Such a run stays stopped until the solver has an answer.
- **b) Stop only if an entry of the work list depends on the answer. Recommended.** The reason for Q184 was that no covered entry gets lost unnoticed, and this still holds.
- **c) Write the answer into the log of the run,** and use it when the run continues. Then a corrected prover does not check it again.

A related point: at the end of a run, all proofs are repeated, but this question is not asked again. `vb generate` asks it itself, and stops without an answer. I recommend to leave it like that until [proofs are stored](decisions.md#stored-proofs).

The next one is Q200.
