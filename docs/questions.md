# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q119. May the translation to whole numbers also know the lowest bits of a value, and zeros in front?

After a timeout, the prover tries whole numbers. The agent built this for [the decided operations](decisions.md#a-fact-about-division), and it now stops at two more:

- **The lowest bits of a value.** Every number in a rule needs this, because the prover calculates numbers with more bits, and then takes the lowest 32 (`Question::calculate` in `crates/prover/src/question.rs`, checked).
- **Zeros in front.** A comparison gives one bit, and a rule that uses its result as a 32-bit value needs them.

With both, a trial of the agent on OpenRISC proved three rules in at most 0.04 s that had no answer before. An example is "divide by 100, then by 10" to "divide by 1000". Bits alone gave no answer in 3 to 5 s. I did not repeat these measurements.

Both operations are already decided for [the intermediate steps](harnesses.md#intermediate-steps) (B9), as part of "cutting out and extending bits". Q114 had an option b that moved all of that and choices forward, which you did not choose. When I asked, I did not know that every rule with a number needs the first one.

- **a. Yes, both now (recommended).** They are exact: the lowest k bits are the remainder of a division by 2^k, and zeros in front do not change a number. The same tests and deliberate mistakes as for the other operations. Bits from the middle or the top, and choices, stay for B9.
- **b. Only the lowest bits.** Rules with numbers work, and rules that use the result of a comparison do not.
- **c. Neither before B9.** Until then, whole numbers after a timeout help only rules without numbers.

Blocks a part of the second pull request for division, and nothing in phase A.

### Q120. How does the short version of GCC's tests get below 30 minutes?

You decided that more of the largest programs take turns if it takes longer. The agent estimates 45 minutes on all eight ISAs together for GCC's tests, and 30 for TACLeBench. More turns do not help much, because the largest programs take turns already. Without its three large programs, the short version takes 16 minutes. The other 29 come from a few runs of 4 to 11 minutes, in which most of the computer waits for one program, such as `vla-dealloc-1` on toymixed.

ARM, toyshort and Lanai are measured, on a busy computer. For toyflags and toymixed, the agent used the numbers of toyshort. I did not repeat anything. The largest number of instructions stays 2,434 million, so the limit of 4,000 million is enough so far.

- **a. Seven programs take turns only on RV32IM, OpenRISC and ARM:** `20040811-1`, `pr43220`, `vla-dealloc-1`, `ammunition`, `mpeg2`, `pm` and `test3`. They need more than 500 million instructions on the ISAs without fast multiplication or division. Each still runs at every level on one ISA. The estimate is 18 minutes each for GCC's tests and TACLeBench. The complete version still runs them on all eight ISAs, in the background. What is lost: the short version never runs these seven on Lanai and the toys.
- **b. Turns on all eight ISAs, and 45 minutes for GCC's tests.** This changes the limit of 30 minutes.
- **c. As a, but only until [the simulator is faster](decisions.md#order-of-the-work-and-long-tests) (recommended).** Then the agent measures again, and the seven programs return to all eight ISAs if the short version stays below 30 minutes.

Blocks the last step of GCC's tests and TACLeBench (11).

The next one is Q121.
