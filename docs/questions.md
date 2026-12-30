# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q196. How many operations with swappable operands may a pattern have?

Nothing waits for this. It belongs to the later corrections after the review of main, and it should be decided before the first full run with an LLM.

For an operation such as `add`, the compiler tries both orders of the operands. With several in one pattern, it tries all combinations, so each one more doubles the work. The rule check allows up to 32 nodes in a pattern, and does not limit these operations. An agent measured the compiler for toyshort at `-O0` (30 December 2026), for each place in a program that has the rule's shape:

| Such operations in the pattern | Combinations | Time |
|---|---|---|
| 8 | 256 | about 0.3 ms |
| 10 | 1,024 | about 1 ms |
| 12 | 4,096 | about 4 ms |
| 15 | 32,768 | about 42 ms |

The coordinator counted them in all our hand-written rules: none has more than 2.

- **a) No limit.** A rule with 15 such operations can make the compiler slow. An LLM could write one without noticing.
- **b) At most 10. Recommended.** The rule check refuses more, and says why. At 10, all combinations take about 1 ms.
- **c) Try the orders at each operation by itself,** so that the work no longer doubles. That changes the code that matches rules in the compiler, and its copy in the tool.

The next one is Q197.
