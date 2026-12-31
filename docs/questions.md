# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Two smaller questions: Q382 and Q383

**Q382: What if a `vb prove` works on the files of a run while the run replaces them?** **Waits:** nothing tonight. It is needed before the runs whose results count in the end. Reviewing [#107](https://github.com/jso8910/verified-backend/pull/107) showed the gap, and a test confirms it: the run finds that two answers about a rule contradict each other, and marks the file with the proofs. Then `vb prove` saves its older proofs, and the mark is gone. The log of the run keeps the contradiction. This only happens if somebody proves the files of a run that is not finished.
- **(a)** The run takes the lock of the file too. While a `vb prove` works, the run writes nothing and shows an error, and can try again.
- **(b, recommended)** `vb prove` checks before each save that the rule file is still the one that it has locked. Otherwise it saves nothing and fails. So a run never fails because of somebody's `vb prove`. A very short time between the check and the save stays open.
- **(c)** It stays, and the documentation names it as a known gap.

**Q383: Does somebody check what an agent could have seen in the test file for unseen ISAs?** **Waits:** nothing. This question needs the designer's own message to the coordinator. The writer of `compile` opened parts of `crates/cli/tests/unseen.rs` and edited it, and does not remember whether they said anything about the unseen test ISA itself (newest row in [the log of exceptions](decisions.md#log-of-exceptions)). The file is outside the protected folders. The writer knows of no change to the tool because of it.
- **(a, recommended)** The designer looks at the file and tells the coordinator only whether it has details of the ISA, but not which ones.
- **(b)** An agent that does nothing else reads the file and answers only yes or no.
- **(c)** Nobody checks, and the log says "not known".

The next one is Q384.
