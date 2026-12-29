# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q76. When are "nearly all" inputs of a rule skipped?

[Decided](decisions.md#random-inputs-and-the-prover): if nearly all random inputs of a rule are skipped, the tester says so instead of reporting a pass. The number was to be proposed after measuring.

An input is skipped if the rule does not apply to it, or if C does not define the result. Each of the 581 hand-written rules got inputs until 1,000 had passed:

| Skipped inputs for each one that passed | Rules |
|---|---|
| 0 | 241 |
| up to 3 | 171 |
| 3 to 19 | 156 |
| 19 to 99 | 12 |
| 252 | 1 |

The highest one is `add_inverted` on ARM, because its constant must fit after all bits are inverted. A rule of the reviewer that only applies to the constant 50 skips 3,227.

Options:

- **a. More than 1,000 skipped inputs for each one that passed (recommended).** This is 4 times above the highest hand-written rule, and 3 times below the example.
- **b. 500.** Stricter, but only 2 times above `add_inverted`.
- **c. 100.** `add_inverted` would then fail, although it passed for 1,000 inputs.

In `vb check-rules`, such a rule is an error. In `vb prove`, the solver still decides, and the counts are shown with its answer.

Blocks the merge of the prover.
