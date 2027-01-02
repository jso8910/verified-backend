# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q672.

## Q670: who sees how often a rule is used, and the tool for patterns?

You wanted both [soon](decisions.md#harnesses-for-the-llm). Both numbers come from the same measurement in the background as the shares of the rules. Without the option `--with-shares`, [this measurement doesn't run](harnesses.md#where-the-time-goes). On RV32IM, it took [22 and 27 seconds](harnesses.md#the-shares-of-the-rules).

- **a)** Only agents of optimizations that start with `--with-shares`. There is one switch for everything about the time of programs, and nothing more is measured.
- **b)** Agents of every optimization. Then the measurement in the background always runs, also without the shares.

**Recommendation: a.** After [the six runs with Haiku](decisions.md#runs-of-the-optimization-harness), you decide anyway whether later runs have the shares, and the answer then holds for all three.

**What waits:** the second half of the tool for patterns, probably from the afternoon of 2 January. The count is built beside the shares now, as in a, and changing that later is small.

## Q671: does the agent that writes the final report get the tool for patterns?

- **a)** No, as with the tool for the shares ([Q617](decisions.md#harnesses-for-the-llm)). It sees the shares and the number of uses in the list of rules.
- **b)** Yes, so it can describe what is left to improve. Each call costs tokens of the budget that is kept for the report.

**Recommendation: a.** The same work waits as for Q670.
