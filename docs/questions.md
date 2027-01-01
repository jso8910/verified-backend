# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q641.

## Q640: does Q637 also hold for `vb better-rules`?

[Q637 a](decisions.md#runs-of-the-optimization-harness) decided that a rule with several instructions can count as a replacement, and that only the registers of the inputs and of the result count. The question named the three places that use this comparison today: new rules, removed rules and the warning that a rule is never used. The new command `vb better-rules` ([#179](https://github.com/jso8910/verified-backend/pull/179), not merged) is a fourth one. It puts better rules of a new search into a finished run, and it uses the same function.

**Checked** (by its reviewer, with a test on the server): today the command leaves out a better rule with an intermediate value if the old rule can take the stack pointer, and then says that the search found nothing better.

- **a (recommended): yes, the same comparison everywhere.** Every rule is still proved, and the work list is still checked for missing or worse entries.
- **b: no.** The command keeps the stricter comparison, and lists the better rules that it left out.

**What waits:** the merge of this command, and with it the allowed searches on Lanai and ARM (Q591).
