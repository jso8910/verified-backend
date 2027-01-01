# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q640.

## Q637: may a rule with several instructions count as a replacement?

**The mistake:** an agent removes a rule and adds a better one. If no visible program notices this, the tool asks whether the rules that are left write the pattern just as cheaply ([Q552](decisions.md#runs-of-the-optimization-harness)). It never counts a rule that needs a register for an intermediate value, not even an exact copy of the removed one. So it refuses the change.

**Why:** the tool only counts rules that take all the registers that the other one takes, and it also looks at the registers of intermediate values. Those can never be the stack pointer. Q530 a chose this for *new* rules, where it only lets more through. For removed rules, it refuses too much.

**Checked:** with a small test on RV32IM, with the code of `14cafeb`. 220 of the 644 `select` rules of stage 4 have more than one instruction. In Sonnet 1, two submissions were refused because of it (events 13831 and 13926 of its log). No wrong rule can come through, and no program gets wrong. Only useless rules stay.

- **a (recommended):** only the registers of the inputs and of the result count, in all three places that use this comparison. Then a removal is allowed if what is left is as cheap. A new rule that costs more than an existing one waits more often, and the warning that a rule is never used finds more rules. LLVM always finds a register for an intermediate value as long as the rule may be used at all, which is compared separately.
- **b:** the same, but only for removed rules.
- **c:** it stays as it is.

**What waits:** only this change. The nine runs keep their version in any case, so all nine have the same mistake.

## Q638: which version of the compiler measures the nine runs on the hidden half?

All nine runs use commit `6b259f66`. Main has changed since then, and [constants that are calculated again](decisions.md#undefined-values) will soon change the generated compiler too. [The command for the hidden half](decisions.md#test-programs) measures with the version that it is built from.

- **a (recommended): the version of the nine runs.** I make a branch from `6b259f66` with only this command added. Then the hidden half sees the same compiler that the agents worked with and that the numbers of the visible half come from. The proofs of the runs should still be valid.
- **b: main at that time.** Then the numbers fit the compiler of the next runs better, but not the numbers of the visible half. All ten sets of rules must be proved again first. If main's prover refuses one rule, the command stops before it measures anything.

**Checked** (by the reviewer of the command): its change can be applied to `6b259f66`, and the templates of the compiler, the simulator and LLVM are the same there. Not checked yet: that it compiles there and accepts the proofs. Both can be tried without a hidden program.

**What waits:** only this measurement, which comes after the ninth run and the designer's own message.

## Q639: what if something goes wrong while the hidden half is measured?

The measurement is allowed once. The review found cases that no decision covers.

1. **An error with one run that has nothing to do with a program,** for example if its compiler cannot be built. Today the command then stops, and the means of all runs before it are lost.
   - **a (recommended):** this run gets no means and a note, and the others go on. Nothing about single programs is shown, as in Q630.
   - **b:** it stops as today.
2. **The computer stops a program,** for example because compiling took more than 120 seconds on a busy computer. Today this counts as a failed program, so the run gets no means. If it happens with the 650 start rules, no run gets any.
   - **a (recommended):** the same set is measured again, at most twice. If it still happens, the command says only that the computer stopped something. This never repeats a wrong result, or a program that does not end in the simulator.
   - **b:** it stays as it is.
3. **A second start.** Today only the word `once` is needed, and nothing stops a second start.
   - **a (recommended):** if the log in git already has a line for this ISA, the command refuses. Another word allows it, and only after your own message.
   - **b:** only the order counts, as today.

**What waits:** the merge of the command, which should be ready before the ninth run ends.
