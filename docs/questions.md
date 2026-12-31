# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Attacks between agents: `attack-answers`

### Q516: does a no to removing a rule also forbid to replace it?

It blocks the merge of `attack-answers` ([#137](https://github.com/jso8910/verified-backend/pull/137)), and so the practice run, since 31 December 2026, 11:18. It follows from Q510 (the last answer counts) and Q434 (a yes to replacing does not allow removing).

Example: an agent may replace an old rule of somebody else by a better one. Later, it asks with the same idea to remove this rule, and the orchestrator says no. As the branch is now, the agent then may not replace the rule either until the end of the round (read in `Areas::decide`, `crates/harness/src/areas.rs`).

- **a: a no to removing forbids both.** This is built. It is simpler, and at most a good improvement is lost.
- **b (recommended by Claude): a no to removing forbids only removing.** An earlier yes to replacing stays, and without one, the orchestrator is asked. A no to replacing still forbids both.

## Choosing by cost: `costs-3`

### Q517: what does the compiler do if a limit stops it inside a larger expression?

It blocks the merge of `costs-3` and [#112](https://github.com/jso8910/verified-backend/pull/112), since 31 December 2026, 11:20. The practice run does not wait for it.

The strict review found programs that the finished compiler refuses with an error, although `vb work-list` says that all of their operations are covered. No wrong code comes out. Both cases ran on `toymin` with rewrites that the reviewer wrote for this, and Claude repeated them:

1. **The limit of 20 rewrites inside each other.** If `abs`, `min` and `max` exist only as a chain of seven rewrites, `min(max(min(max(abs(a), b), c), d), e)` is refused, and one operation fewer compiles. The rewrites of an operand count on top of those around it, but the work list looks at each operation alone. The compiler on main has no such limit (read, not run).
2. **The limit of 1,000,000 steps.** With two rewrites that only change a constant, again and again, `sext8(a ^ 1000) + sext8(b)` is refused. After the limit, the compiler follows no more rewrites ([Q410.3](decisions.md#choosing-by-the-cost-of-whole-expressions)), and `sext8(b)` has no other way.

Decided is only that the compiler stops with an error if it found no way at all (Q367).

- **a (recommended by the reviewer and Claude): it searches once more for the outermost operation alone,** with its operands in registers, as the work list does. LLVM then selects the operands one by one. So "covered" is true again. The code can be slower at this place, and the second search needs time too. It is like the second search for few registers (Q410.4). Not built or tried.
- **b: rewrites are counted from 0 for each operand.** This solves only the first case.
- **c: leave it,** and say in the documents that a covered operation can fail inside a larger expression.

The next one is Q518.
