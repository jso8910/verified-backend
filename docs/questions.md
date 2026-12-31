# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## The test file for unseen ISAs: Q383

**Q383: Does somebody check what an agent could have seen in the test file for unseen ISAs?** **Waits:** nothing. This question needs the designer's own message to the coordinator. The writer of `compile` opened parts of `crates/cli/tests/unseen.rs` and edited it, and does not remember whether they said anything about the unseen test ISA itself (newest row in [the log of exceptions](decisions.md#log-of-exceptions)). The file is outside the protected folders. The writer knows of no change to the tool because of it.
- **(a, recommended)** The designer looks at the file and tells the coordinator only whether it has details of the ISA, but not which ones.
- **(b)** An agent that does nothing else reads the file and answers only yes or no.
- **(c)** Nobody checks, and the log says "not known".

The next one is Q387.
