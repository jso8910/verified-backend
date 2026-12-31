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

The next one is Q517.
