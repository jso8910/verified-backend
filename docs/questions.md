# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q174. How do the values inside a pseudo-instruction count in the order of rules?

**What waits:** the last tests of the new order of rules, from about 23:00 on 29 December 2026. No hand-written rule changes its place in either case, says the agent that built the order.

[Decided](decisions.md#rules-that-change-less): at the same cost, the rule that needs fewer additional registers at the same time wins. If `$t1` is only read to make `$t2`, and `$t2` only to make `$dst`, the rule needs none, because each value can take the place of the one before.

Some rules become one pseudo-instruction, which is expanded only after LLVM has chosen the registers. Then no value takes the place of another one: `crates/rules/src/pseudo.rs` gives each value a register of its own, except for an old value that an instruction replaces. The two counts differ for 10 hand-written rules, all on OpenRISC. For `abds`, it is 1 by the decision and 2 in LLVM. For `addsats`, it is 3 and 8. (The code and `abds` are checked. The other numbers come from the agent.)

- **a. For such rules, count what LLVM really reserves (recommended).** The criterion is there to save registers. Otherwise a rule can win because of a saving that does not happen.
- **b. Count what the instructions need, for all rules.** This is the decision word for word, and what the branch does now.
- **c. b, and a later part lets values inside a pseudo-instruction share registers.** Then b is right for all rules, and rules like `addsats` need far fewer registers. But this changes code that decides which registers must differ, so it needs a careful review. It can also follow after a.

The next one is Q175.
