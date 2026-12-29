# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

The first three are details of [comparing costs before the proof](decisions.md#costs-before-the-proof), and the last is about [areas](decisions.md#areas-of-the-optimization-harness). They block nothing before the optimization harness (step 6), except the last part of Q108, which concerns how selection chooses between rules.

### Q108. A rule at the same cost, but with smaller code: does the compiler compare size too?

You decided that such a rule is worthwhile. But before the compiler applies a `combine` rule, it compares the cost of the whole expression, and applies the rule only if that gets lower. So it would never use a rule that only makes the code smaller. If it also applied rules at the same cost, two of them could undo each other without end.

- **a. The compiler compares the cost first, and the size if the cost is equal (recommended).** Every step then makes the expression cheaper, or equally expensive and smaller. So the LLM's rules still end by themselves, as you decided. The same comparison chooses between selection rules with the same cost.
- **b. Such rules are used only with `-Os`.** Then the compiler needs two different comparisons.

### Q109. Several rules in one submission

An agent can submit a `combine` rule together with the selection rule that makes it worthwhile, such as `x * 5` to `x + (x << 2)` with ARM's addition and shift in one instruction. With only the current selection rules, the `combine` rule is not cheaper, so it would wait, although the submission as a whole is good.

- **a. The tool counts the submission's own selection rules as if they were accepted (recommended).** If one of its rules is still not worthwhile, the whole submission waits, and the answer names that rule. The agent can submit the others without it. So what is measured is always exactly what was submitted.
- **b. Only the current rules count.** The agent then has to submit the selection rule first and wait until it is accepted.

### Q110. A rule that is cheaper for only some of its constants

I read your text like this: a rule waits without a proof if it is cheaper for none of its constants. But an earlier decision says that a `combine` rule is used only if it is cheaper for all of them. So a rule that is cheaper for some would be proved, and then not used.

- **a. It waits without a proof too, and the answer says for which constants it is cheaper (recommended).** The agent can then submit it with a narrower condition, which is accepted at once.
- **b. It is proved, and waits then.** This may waste a slow proof and the helper.

### Q111. When is the orchestrator asked whether a rule is in scope?

You decided that the server checks the clear cases before the proof. The order for a submission is: format and rule checks, random tests, costs, proof, measurement. Only the unclear cases need the orchestrator, and each one costs tokens.

- **a. The server checks right after the format, and the orchestrator is asked only when the rule would go to the proof (recommended).** So it never spends tokens on a rule that is wrong, or that waits because of its cost. If a waiting rule becomes worthwhile later, it is asked then. The agent may hear that its rule is wrong before it hears that it is out of scope, which reveals nothing about others.
- **b. Both right after the format.** The agent hears sooner that an idea is out of scope, but the orchestrator reads many rules that never get further.

The next one is Q112.
