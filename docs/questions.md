# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Q544: does the tool `compile` also leave out the frame pointer?

**What waits:** the small change for [Q542](decisions.md#compared-with-other-compilers), which the first real optimization run needs. It is being built now, and everything else in it goes on.

Agents of both harnesses can compile a small program of `tests/c` with `compile`, and read its instructions. This tool does not measure anything, so Q542 does not cover it. Without a change, agents see instructions for a frame pointer in every function, which the measured programs no longer have.

- **a) (recommended) Yes, in both harnesses.** Agents see the same kind of code that is measured. It changes what the agents of the selection harness see, too, but no prompt. One line of code.
- **b) Only in the optimization harness.** This needs a setting that says which harness asks.
- **c) No.**

**Checked by the author of the change,** by reading: `compile` has its own call of the compiler (`Trials::program` in `crates/harness/src/compiler.rs`), and both harnesses use it.

The next question is Q545.
