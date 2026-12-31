# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## The search: Q508

It blocks the merge of `runner-answers` ([#135](https://github.com/jso8910/verified-backend/pull/135)), since 31 December 2026.

### Q508: do undecided candidates stay too, if a repeated search runs out of time?

Decided (Q441): if a repeated search of the same shape runs out of time, the rules that complete searches proved are kept, and the pattern is still named as not searched. The decision says nothing about candidates that the solver could not decide in time in these complete searches. The branch keeps them too.

They never count as rules. What changes is what an agent sees: the work list can then say `undecided` with these candidates, instead of `not_searched`. The author reports this. I read the change, but did not try it.

- **a (recommended): keep them.** An agent sees which rule is nearly there, and can help the prover with steps. The search did find them, so nothing wrong is said.
- **b: drop them.** Then the work list says `not_searched` as before.

The next one is Q509.
