# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## A rule whose result is the return address: Q339

**Waits:** nothing. The stricter answer is built, in [#99](https://github.com/jso8910/verified-backend/pull/99), and can be changed later.

You decided that a rule must not use the register with the return address for a value in between (Q216), because the compiler then stops at every function with a call. One case is not clear: a rule writes its final result to this register, and a later instruction of the same rule reads it back. The compiler accepts this case (tried by the author of #99, not checked by anybody else yet).

**Q339: Is such a rule refused too?**
- **(a, recommended)** Yes. The words of your decision cover it, the error says what to do instead (use a new `$name`), and no rule of our public ISAs needs it.
- **(b)** No, only what the compiler really cannot handle is refused.

The next one is Q340.
