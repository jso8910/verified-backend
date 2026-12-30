# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q170. What happens to a rule in which one instruction overwrites a fixed register with another value and also reads it?

**What waits:** the final tests of the stack pointer check, from about 22:15 on 29 December 2026. It holds up #35, the inputs for narrow conditions, stored proofs, and the corrections from the review of main.

**The case:** in `ADD rd=$a -> r5 ra=r5 rb=$b`, the instruction changes `$a` in place, and the result goes into `r5`. So the compiler has to copy `$a` to `r5` before the instruction. But the instruction also reads `r5`. Then `r5` would need two values at the same time, its old one and the copy of `$a`.

**Why it matters: the prover can prove a wrong rule of this form.** An agent found one while it corrected [the first mistake of this kind](trust.md#5-known-gaps-today). Its example needs a toy ISA that was changed for it: an `add` that does something else if two of its registers are the same. No wrong program is known.

Today, each part does something else (read in the code):

| Part | What it does |
|---|---|
| Prover, one register for each value | Reads the copy |
| Prover, new registers for each instruction | Assumes that both values are equal, and so proves too little |
| Random tester | Writes `r5` twice. The later operand wins. |
| LLVM, before registers are allocated | Its comment says that this "will not work". Only debug builds check it (`TwoAddressInstructionPass.cpp`, from line 1634). |
| Our compiler, after registers are allocated | Stops with an error (`Rules.cpp`, line 731 on main) |

**Checked since then:**
- The prover on main says "proved" for three rules of this form, with one, two and three instructions. The random tester passes 1000 inputs for each.
- **No answer affects a rule that we have.** The model of each ISA was used to check all 621 hand-written rules on main, also for registers that an instruction reads without naming them. None has this form. But every rule may read `sp`, so an LLM could write one with `-> sp`.
- The wrong case needs no bad luck. After the copy, LLVM's pass also replaces the other uses of `$a` in this instruction by `r5` (`TwoAddressInstructionPass.cpp`, lines 1725 to 1735, read in the code). Nobody has compiled a wrong program with it.

- **a. Refuse it when the rule is checked (recommended).** This holds for registers that an operand names, and for those that the instruction reads by itself. The error says to copy the old value in an instruction before. Prover, tester and compiler then never see such a rule. Nothing is lost, because the same calculation can be written with one more instruction.
- **b. Only the prover answers "unsupported".** The tester still runs such a rule in its own way, and the agent hears only after the random tests that it cannot be used.
- **c. Give it a meaning:** the instruction reads the copy. Then all five parts have to do the same, also LLVM's pass, which does not promise it.

The next one is Q171.
