# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## `combine` rules: `combine-costs`

### Q518: how far above the replaced operation does the compiler look when it compares costs?

It blocks nothing yet. The strict review of `combine-costs` starts with option a unless you choose another one before it. Asked on 31 December 2026, 11:44.

Decided is that a `combine` rule applies only where it makes the program cheaper, and that the compiler compares everything that uses the replaced value ([Q361 and "Costs before the proof"](decisions.md#details-of-the-pass-for-combine-rules)). As built, it looks at most 4 operations above the replaced one (`findRegion` in `StepCosts.cpp`, read). The reason: selection shows a rule at most 5 operations inside each other. But it cuts a longer expression from its outermost operation, so the real cuts can be at other places than those of the comparison.

Example, calculated by hand by the author and checked by Claude, but not run in a compiler: an instruction for `X` costs 3, one for `X(X(a))` costs 1, one for `Z` costs 1, and one for `W` costs 2. A rule replaces `X(Z(a))` by `W(a)`, and 6 more `X` stand above it. The comparison sees four of them: 6 cycles before and 4 after, so the rule applies. For the whole expression, it is 7 before and 10 after.

This needs an instruction that does two of the same operation in a chain, and a long chain. Whether a real ISA has such a case was not checked. A second way to the same result: the condition of a `select` starts again with 4 levels, so one rule can reach further than the comparison looks.

The code stays correct in every case. Only its speed can suffer, and the limit of 7 steps for each operation (Q371) still ends every loop. The optimization harness measures each change with whole programs before it accepts it, so a rule that makes the visible programs slower there is refused anyway.

- **a (recommended by the author and Claude): leave it at 4,** and name both cases in the document. If a run shows a program that gets slower because of it, b follows.
- **b: look up to the real outermost operation.** Right in both cases, but the time can grow with the square of the length of an expression. Not measured.
- **c: leave it at 4, but start again at the condition of a `select`.** This corrects only the second case.

The next one is Q519.
