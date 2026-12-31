# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Q531: does a yes for an idea hold for two agents that share it?

**What waits:** no merge. It should be decided and built before the first real run (since 31 December 2026, 13:37).

This happens rarely: an agent leaves two submissions with one idea and the same outermost operation, and in the next round, they go to two agents of different areas. If the orchestrator then changes the lists so that neither rule fits one, both rules need an answer. Today, one yes covers both, because the answer is stored for the idea and not for an area. The reviewer of `after-practice-c` showed this with a test on that branch. For `main`, it follows from reading the code. The orchestrator is told to judge by the area of the agent, so it can say yes to a rule in an area that it did not think of.

- **a (recommended):** a yes or no holds only for the area that the question names. Two areas are two questions. An agent that takes over the same area keeps the answer. If an idea moves to another area in a later round, the orchestrator may be asked once more.
- **b:** one answer holds for both. Then the question must name both agents and both areas.

Neither changes what counts as proved, or the measurements that a rule needs. The branch gets a smaller correction at once, which both options need: each agent hears only about its own rules.

The next question is Q532.
