# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Costs of whole expressions

**Q521. What does the finished compiler do when the search reaches its limit of steps?** The merge of `costs-3` waits for this, and later the merge of the costs for `combine` rules.

- **Decided so far** (Q367, Q410.3): it takes the best way that it has found, follows no more rewrites, and stops only if there is no way. The reason was that fewer programs fail to compile.
- **What the review found:** two correct rewrites are enough to reach the limit of 1,000,000 steps on `toymin`: `a - b` as `a + ~b + 1`, and `a + b` as `a - (0 - b)`. No program was wrong, but:
  - `a + b` becomes 31 instructions instead of 1, or 13 with fewer other rules. Rewrites are tried first, so the search never reaches the rule for `add`.
  - `(b + c) ^ sext8(a)` did not compile. **Corrected at 12:20:** it does with the second search of Q517, which the reviewed version did not have. The author tried this. So the open problem is slow code.
- **How likely it is:** the hand-written rules do not reach the limit in our tests. `vb work-list` says "not decided" for `add` and `sub` with these two rewrites, so such rules would not count as complete. How often rules of an LLM reach it is not known. In `tests/c` on all eight ISAs, no expression needed more than 9,769 steps, and random expressions needed at most 11,677.
- Source: the review of `costs-3` on 31 December 2026, with examples that can be repeated, and measurements by the author of `costs-3`. The coordinator has read both, and did not repeat them.

Options:

- **a) Search again from the start, with few rewrites inside each other** (at most 1, then 2, then 4), each time with a new count of steps, and take the cheapest way that was found. The second search of Q517 stays as the last step. **Recommended,** also by the reviewer and the author. Nobody has built it. But today's search with a limit of 1, 2, 4 or 8 rewrites gives 1 instruction for `a + b`. A search that reaches the limit takes about 0.35 s, so the worst case is about 1.4 s for one expression.
- **b) Try rules with instructions before rewrites.** By reading, this corrects `a + b`, but other expressions can still get slow code.
- **c) Leave it as decided.**

**With a), should the tool search in the same way when it calculates costs?** It predicts what the compiler does, for example for the warning that a rule is never used. **Recommended: yes.** Otherwise it gives no cost, or a wrong one, for exactly these expressions. This does not change which operations count as covered: "not decided" stays.

The next question is Q522.
