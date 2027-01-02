# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q664.

**Nothing waits for an answer now.** Q663 must be answered before the next run of a harness with the new compiler.

## Q663: a new sentence about comparisons in the prompts of both harnesses

`prompts/shared/rule-format.md` says: "A comparison or a `select` without a rule becomes a branch. That is correct, but slower." This gets wrong with [Q651](decisions.md#choosing-by-the-cost-of-whole-expressions): a branch, or the opposite condition, then also wins against a rule that costs more. Both harnesses share this text, and [the prompt of the selection harness stays the same](decisions.md#details-of-the-optimization-harness) except for what you allow.

- **a)** Replace it in both harnesses by: "A comparison or a `select` needs no rule: the compiler can also use a rule for the opposite condition, or a branch around a copy. If one of these costs less than your rule, your rule is not used."
- **b)** Leave it. Then an agent may not understand why its `select` rule changes nothing.

**Recommendation: a.**
