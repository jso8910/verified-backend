# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q651.

**The most urgent is Q650:** [#179](https://github.com/jso8910/verified-backend/pull/179) waits for it since 1 January 2027, 20:41. No run waits.

## Q650: must a removed rule also be unnecessary beside all other rules?

[Q649](decisions.md#harnesses-for-the-llm) is built, and we counted what it changes for the rules of stage 4. On RV32IM, ARM and Lanai, no rule can wrongly be removed. **But on OpenRISC, the tool would now allow the removal of 16 rules that are needed.** All of them choose between two values with a comparison, such as `a != -2 ? b : c`:

- With its own rule, this takes 2 cycles. Without it, the other rules take 4, because they load the constant first.
- Since Q649, the rule that loads the constant does not count as a replacement, because it needs an intermediate value.
- So no rule is left for this choice, and the tool calculates with its last resort: the opposite condition, for 2 cycles. It says "the same cost", and the rule can be removed.
- But the real compiler still has the rule that loads the constant, and [a last resort never wins against a rule](decisions.md#choosing-by-the-cost-of-whole-expressions). So the real code gets slower, from 2 to 4 cycles.

Programs stay correct. The cause is older than Q649: if fewer rules count, the tool can find a cheaper way that the real compiler does not take. Before Q649, this happened for no rule of stage 4. **When I asked Q649, I wrote that option a can only refuse more removals. That was wrong.**

The author found this by comparing each rule with all other rules. I have checked the cause in the code, but I have not repeated the count.

- **a)** The tool makes both comparisons: with the rules that can replace this one everywhere, as now, and with all other rules, like the real compiler. A rule can only be removed if neither of them gets slower. The same holds for `vb better-rules`, and the warning "never used" only comes if both agree. A new rule is accepted if it is better in one of them.
- **b)** The number for the stack pointer only counts for the rule that writes the final result. This is more exact, but a larger change, and the cause stays for other cases.
- **c)** Take Q649 back, and document the stack pointer as a known limit. The cause stays here too.

**Recommendation: a** (the author's too). For removals, it is only stricter than now. It costs time: this part of the check takes up to about twice as long (an estimate from the code, not measured). We measure it before the merge, and count again that no needed rule of stage 4 can be removed.
