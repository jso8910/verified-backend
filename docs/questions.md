# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q186. How does the log count calls over a limit?

**Waits:** the merge of the server (B4, #43), and so the first small test with a real LLM. From about the morning of 30 December 2026.

The log of a run says for each refused submission why it was refused, with one of a few kinds, such as a wrong rule or a rule that cannot be read. None of them fits a call that is over a limit of the run, for example a submission of more than 65,536 bytes. So the author of B4 added a new kind, `limit`, which is built and not approved. (Source: `crates/harness/src/log.rs` on the branch, checked.)

- **a) One kind, `limit`, for all limits (recommended).** Each line in the log also has the text of the error and the name of the tool, so an analysis can still tell the limits apart.
- **b) One kind for each limit.** It is easier to count, but every new limit changes the format of the log.
- **c) Count them as "cannot be read".** Then a submission that is too long looks like a mistake in the notation.

### Q187. Is a rewrite that leads back to itself refused at once?

**Waits:** nothing. If the answer comes before the first small test with a real LLM, it is built before that.

An example is the rewrite `(rotl $a #c)` to `(rotl $a #c)`. It is correct, but the compiler would apply it forever. Today such a rule is refused only if it breaks an entry that is covered. While its entry is open, it is added without a warning. Later, it blocks a correct rule for the same entry, with the message that `rotl` "leads back to itself forever". (Source: the author of B4 submitted this rule to the harness. The check for the message is in `crates/rules/src/compiler.rs`, checked.)

- **a) Refuse it at once (recommended),** also while the entry is open, and name the chain of rewrites. A rewrite that never ends helps no entry. This is only for chains that surely never end. A chain that is just long stays allowed.
- **b) Add it with a warning.**
- **c) Leave it as it is.** The agent sees the message later, and can replace the rule.

### Q188. May one test of whole numbers get more time?

**Waits:** the join of whole numbers (unit 5) with the corrected prover. Not urgent.

The test `whole_numbers_come_after_bits` gives each proof 2 seconds. It failed 3 of 6 times while the computer was very busy, because a right rule was not proved in time. The author measured 0.3 to 7 seconds for it. (Source: the report of the author. The limit of 2 seconds is in `crates/rules/tests/proofs.rs` on the branch, checked.) A higher limit needs you, because of the rule that nobody raises a limit to make a test pass.

- **a) 20 seconds for the parts where only whole numbers run (recommended),** as in the other tests of whole numbers. The part where bits must time out first keeps its 2 seconds, and gets a simpler rule for whole numbers. The test checks the same as before. A slower prover would be noticed later in this test.
- **b) Leave it.** It then fails sometimes on a busy computer, and runs again alone.

The next one is Q189.
