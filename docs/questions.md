# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

None is urgent.

### Q268: may a run keep the solver's answers about the work list?

**Waits for it:** nothing. It should be answered before the first full run, because a run calculates the list after each submission.

The [work list](work-list.md) asks the solver whether the rules cover each entry. A faster version is being reviewed ([#72](https://github.com/jso8910/verified-backend/pull/72)): the list of ARM took 18 to 21 s and takes 6 s now, nearly all of it for 62 questions to the solver (measured by its author). Most questions are the same after the next submission.

- **a) The run keeps the answers** while the program runs. The key is the whole question, so an answer is only used for exactly the same question. An answer that came too late is not kept. The author estimates less than a second for the list of ARM, plus the time for new questions.
- b) Only the entries that a submission touches are checked. That needs a rule for which entries these are, and a mistake in it would hide a gap.
- c) It stays as it is.

**Recommendation:** a.

### Q269: may `vb work-list` read the stored proofs?

**Waits for it:** nothing.

Before `vb work-list` shows the list, it asks the solver for each rule whether its result may be in the stack pointer. That took 14 to 26 s on ARM in each call (measured by the author of #72). The [stored proofs](prover.md#stored-proofs) have this answer already.

- **a) It reads them,** if they are valid, like `vb generate`. It asks the solver only about the others.
- b) It stays as it is.

**Recommendation:** a.


The next one is Q270.
