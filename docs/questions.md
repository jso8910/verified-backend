# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Costs of whole expressions

**Q521. What does the finished compiler do when the search reaches its limit of steps?** The merge of `costs-3` waits for this, and later the merge of the costs for `combine` rules.

- **Decided so far** (Q367, Q410.3): it takes the best way that it has found, follows no more rewrites, and stops only if there is no way. The reason was that fewer programs fail to compile.
- **What the review found:** two correct rewrites are enough to reach the limit of 1,000,000 steps on `toymin`: `a - b` as `a + ~b + 1`, and `a + b` as `a - (0 - b)`. No program was wrong, but:
  - `a + b` becomes 31 instructions instead of 1. Rewrites are tried first, so the search never reaches the rule for `add`.
  - `(b + c) ^ sext8(a)` does not compile. On `toymin`, only a rewrite can write `sext8`, and none is followed after the limit. Q517 (the second search for the outermost operation alone) is not in the reviewed version. Whether it is enough here was not tried.
- **How likely it is:** the hand-written rules do not reach the limit in our tests. `vb work-list` says "not decided" for `add` and `sub` with these two rewrites, so such rules would not count as complete. How often rules of an LLM reach it is not known.
- Source: the review of `costs-3` on 31 December 2026, with examples that can be repeated. The coordinator has read the report, and did not repeat them.

Options:

- **a) Search again from the start, with few rewrites inside each other** (at most 1, then 2, then 4), each time with a new count of steps, and take the cheapest way that was found. By reading, `a + b` is then 1 instruction again, and `sext8` compiles. It costs at most a few times as much time, and only after the limit. **Recommended,** also by the reviewer. Not tried yet.
- **b) Try rules with instructions before rewrites.** This corrects `a + b`, but not `sext8`.
- **c) Leave it as decided,** and say in the error that the limit was the reason.

The next question is Q522.
