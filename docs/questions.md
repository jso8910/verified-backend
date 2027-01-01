# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q612.

**Q610: which way of making constants again gets built?** LLVM can calculate a cheap constant again where it is needed, instead of keeping it in a register or saving it in memory. The second trial (Q588) had a variant that helps on all eight ISAs. The numbers compare the means of all programs in our comparison with today's compiler: cycles at `-O2` / bytes at `-Os`.

| ISA | a) Both steps | b) The smaller change | c) Both steps and a new pseudo-instruction |
|---|---|---|---|
| RV32IM | -1.7% / -3.0% | -1.9% / -2.7% | -1.9% / -3.8% |
| ARM | -3.7% / -4.9% | -2.4% / -3.6% | -3.9% / -4.9% |
| OpenRISC | -1.0% / -1.5% | -1.2% / -1.9% | -0.9% / -0.8% |
| Lanai (rules by hand) | -1.3% / -4.2% | -1.2% / -4.4% | -1.5% / -5.3% |
| The four toy ISAs | -0.4 to -1.5% / -2.0 to -4.3% | -0.4 to -1.1% / -2.7 to -4.5% | toymin 0.0% / -2.3%, the others as a |

- a) LLVM may calculate constants again, also addresses in the stack, and counts some as cheap as a copy. Its pass `Localizer` moves constants to their uses, except those that are loaded from memory. In the trial, this variant is called DFk.
- b) The same without the addresses, and without counting constants as cheap as a copy (DAk).
- c) As a, and a constant of several instructions stays one pseudo-instruction until registers are chosen (DFkp). It gains nothing in cycles on toymin, and two existing tests need a change.
- d) Nothing is built.

**Recommended:** a, like the author of the trial. On RV32IM, it saves almost half of the instructions that store registers in memory or load them again in `tests/c` (8,188 before, 4,530 after, and 4,127 with Clang, without `long_branch.c`). The price: programs with floating point get up to 0.9% larger at `-Os` on RV32IM and 0.4% on OpenRISC.

**What is not tested:** the tests with C programs (`mc`) ran only with c, and not with a. All comparisons ran the programs, and none gave a wrong result because of our compiler. The final version is a change of the generated compiler: a strict review, tests on all eight ISAs, and deliberate mistakes.

**Q611: is the pseudo-instruction of c tried again later?**

- a) No.
- b) Yes, in a later trial, only for constants whose first instruction no other constant shares.

**Recommended:** a, until the size on RV32IM matters more. Compared with Q610 a, it saves 0.8% of the bytes there and 1.1% on Lanai, and nothing on ARM.

**Source:** the report of the second trial, measured on the server on 1 January 2027 with the rules of stage 4 on RV32IM, ARM and OpenRISC. I have not repeated the measurements.

**Waits:** building it, and nothing else. [The nine runs](progress.md#the-nine-runs-that-compare-three-models) do not wait for it, as you decided in Q603.
