# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Costs of whole expressions

**Q522. Two details of the new search after a limit (Q521).** The merge of `costs-3` waits for them since 31 December 2026, 12:41. The author builds the rest meanwhile. All facts come from the author's reading of the code. The coordinator has not checked them separately.

**1. Does the compiler also search again at the limit of depth?** Q521 names only the limit of steps. The search also stops at 200 operations inside each other (Q418, Q502), "like at the limit of steps", with the best way so far. So the code can be slow in the same way.

- **a) Yes, in the compiler and in the tool.** The harm and the cure are the same. **Recommended,** also by the author.
- **b) No,** only at the limit of steps.

**2. What cost does the tool give after the limit?** The compiler compares four searches: the unfinished first one, and those with at most 1, 2 and 4 rewrites. The tool cannot repeat the first one exactly, because it looks at all constants at once, and so it counts other steps.

- **a) The cheapest of the three searches that it can repeat.** One that reaches the limit in the tool does not count. The compiler can then be cheaper than the tool says, if its first search found something better before it stopped. It can only be dearer if one of the three reaches the limit in the compiler and not in the tool. The documents say that this number is an estimate. It decides only whether a rule is worth a proof, or gets a warning, and never whether it is right. **Recommended,** also by the author.
- **b) Repeat the first search too,** only for expressions without unknown constants. This is much more code, and both must then count every step in the same order.
- **c) No cost after the limit,** as before Q521. Then such a rule waits, although the compiler could use it.

For Q521, the time in the question was too low: with the second search of Q517, one expression can need eight searches, so about 2.8 s in the worst case and not 1.4 s. This only happens after a limit.

The next question is Q523.
