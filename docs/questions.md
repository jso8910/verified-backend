# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q638.

## Q637: may a rule with several instructions count as a replacement?

**The mistake:** an agent removes a rule and adds a better one. If no visible program notices this, the tool asks whether the rules that are left write the pattern just as cheaply ([Q552](decisions.md#runs-of-the-optimization-harness)). It never counts a rule that needs a register for an intermediate value, not even an exact copy of the removed one. So it refuses the change.

**Why:** the tool only counts rules that take all the registers that the other one takes, and it also looks at the registers of intermediate values. Those can never be the stack pointer. Q530 a chose this for *new* rules, where it only lets more through. For removed rules, it refuses too much.

**Checked:** with a small test on RV32IM, with the code of `14cafeb`. 220 of the 644 `select` rules of stage 4 have more than one instruction. In Sonnet 1, two submissions were refused because of it (events 13831 and 13926 of its log). No wrong rule can come through, and no program gets wrong. Only useless rules stay.

- **a (recommended):** only the registers of the inputs and of the result count, in all three places that use this comparison. Then a removal is allowed if what is left is as cheap. A new rule that costs more than an existing one waits more often, and the warning that a rule is never used finds more rules. LLVM always finds a register for an intermediate value as long as the rule may be used at all, which is compared separately.
- **b:** the same, but only for removed rules.
- **c:** it stays as it is.

**What waits:** only this change. The nine runs keep their version in any case, so all nine have the same mistake.

