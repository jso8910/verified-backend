# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q563.

**Q562, what remains: does "Lanai's flags after a false condition are unknown" (Q409) also mean `select`?** The effect is built now, and only its use for `select` depends on this. `select` has a condition too and can set flags. But it always writes its result, and the flags come from this result. So the writer and the coordinator read [Q409](decisions.md#an-unknown-value-and-a-load-that-is-thrown-away) as not being about `select`.

- a) `select` is not meant, and its flags stay as they are.
- b) `select` is meant too, and its flags become unknown.

Recommendation: a.
