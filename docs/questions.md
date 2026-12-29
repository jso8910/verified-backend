# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q121. Proved rules that together give a wrong program

**This is the most important one.** The review of [undefined values](decisions.md#undefined-values) found three rules for RV32IM that `vb prove` proves, and with which the compiler gives a wrong program. For `select(t < 0, a, b << b)` with `a = 7`, `b = 33` and `t = -2147483648`, the program must give 7, and it gives 73. I repeated the proofs with main, read the output of the wrong program, and read the code.

- **The cause:** a `rewrite` whose replacement uses an operand twice, such as `(add (and (sub $a $b) (shrs $t 31)) $b)` for a `select`. The proof gives `$b` one value. But the compiler puts the operation of `$b` into both places (`RuleSelector::replacement` in `Rules.cpp`), and each place then finds its own rule. If the operation has no defined result, such as a shift that goes too far, two proved rules may give two different numbers.
- **When it can happen:** only with a `rewrite` that uses an operand more than once, and whose pattern has a defined result although this operand has none. Among the operations, the reviewer found this only for `select`. The reviewer still looks for related cases.
- **Which rules are affected:** none of the hand-written ones. Of 41 rewrites on the eight ISAs, seven use an operand twice, all on OpenRISC, and none of them has a `select`. Rules by an LLM or the search could be affected. The mistake is older than the fix for undefined values, which does not solve it.

- **a. The compiler calculates such an operand once, into one register, and both places read it (recommended).** This is what the proof already assumes, so no proof changes. The operand can then no longer become part of a larger rule, which may cost an instruction in some places. The reviewer proposed this and has not tried it.
- **b. The prover lets an undefined operand have another value at each use.** It then refuses such a `rewrite`. The compiler does not change, but useful rules that replace a `select` by calculations are lost.

With both, the three rules become a test on every ISA that they fit, and [what is trusted](trust.md#2-the-prover) names the gap until then.

**When:** I recommend now, as part of the undefined values and before phase B, because this makes a wrong program from proved rules. It means one change in `Rules.cpp`, another review of it, and new end-to-end tests. On the three ISAs, those took 23 minutes for the last version, on a busy computer.

Blocks the merge of the undefined values, and so the merge of the stack pointer check.

### Q122. Is the cost of the fix for undefined values accepted?

You wanted to hear about it if it is more than 0.1%. Over all programs, it is less on each of the three ISAs that are measured. I calculated this again from the raw counts:

| ISA | Instructions, average of the programs | Instructions, all together | Code size, average |
|---|---|---|---|
| OpenRISC | +0.009% | +0.005% | +0.011% |
| ARM | +0.028% | +0.003% | +0.018% |
| toyshort | +0.011% | +0.060% | +0.023% |

Two single levels are above 0.1%, each because of one program: ARM at `-O1` with +0.123% on average (`loops_goto`, +4.2%), and toyshort at `-Os` with +0.110% for all instructions together (`aha-mont64`, +1.5%). In both, a large loop needs more registers than there are, and the 0 takes one. The other five ISAs are still being measured.

- **a. Accept it (recommended).** If another ISA is above 0.1% over all programs, I ask again.
- **b. As a, and later a unit of its own lets LLVM calculate a constant again,** instead of storing it on the stack. The generator does not tell LLVM today that this is possible. It could help all programs, but nobody has measured how much.

Blocks the merge of the undefined values.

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

The next one is Q123.
