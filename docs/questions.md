# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q664.

**Nothing waits for an answer now.** Q664 should be answered before the next optimization run whose result counts.

## Q664: A library function that fails with the accepted rules for a reason that the rules do not have

- **Decided before (Q439):** if a library function compiled with the accepted rules, it must also compile with a submission.
- **The gap:** if the compiler ran out of memory for a library function with the accepted rules, the tool only writes a note, and keeps this result until other rules are accepted. If a submission then really breaks this function, nobody notices, and the submission can be accepted. Programs that need the function then get an error when they are compiled, never a wrong result. This comes from reading the code (`compare` in `crates/harness/src/measuring.rs`). For removing rules of the start, which uses the same code, a test has shown it. No run is known where it happened.
- **What the tool does already:** if a program fails because of the tool, it measures once more, and then says that the rules are not the reason (Q422). For library functions it does not: one that fails only with the submission counts against the submission, also if memory was the reason.

**a) (recommended)** Treat library functions like programs, on both sides: if one fails and the rules are not the reason, measure once more, then say that the tool failed. The correction is small, because removing rules of the start has this check already. But if a function always fails like this, no submission gets numbers any more, and the log says why.
b) Leave it, and describe it as a known gap.

It blocks no merge.
