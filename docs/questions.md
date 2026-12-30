# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q183. How are builds and end-to-end tests of the unseen ISA protected?

**What waits:** the rest of B10, which has to be finished before anybody writes the specification of the unseen ISA. Nothing waits for it tonight. **Only a message of the designer in the coordinator's chat answers this one,** because it is about the unseen ISA.

[Decided](decisions.md#the-warning): commands and tests print only "passed" or "not passed" for it, and every file about it starts with the warning. The first part of B10 is written on the branch `unseen-protection`, and not reviewed yet. It does this for the commands that only read. `vb generate` and `scripts/e2e.sh` refuse the unseen ISA completely for now, because they write files, and some of them cannot start with a warning, such as compiled programs.

**1. Where do these files and logs go?**
- **a. In one folder of their own, `target/unseen-isa` (recommended).** It has a file with the warning at its top. Every text file in it also starts with the warning, such as generated C++, and logs of failed tests. Programs that cannot have one are only in this folder. Normal searches leave it out, like `docs/unseen-isa`. The LLVM build gets such a folder too. The terminal shows only "passed" or "not passed".
- **b. The same, but no log is kept at all.** Then nobody can read details by accident. But whoever analyses a failure later has to repeat the test.

**2. What is the option called that shows details?**
- **a. `--show-unseen-details` (recommended),** as it is written now. It says what it does.
- **b. `--unseen-details`.**

The next one is Q184.
