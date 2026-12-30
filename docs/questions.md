# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q161. How long may one question to the solver take when the compiler is generated?

[Decided](decisions.md#target-model-): more than 5 seconds for one question is an error, so that the model never depends on the speed of the computer. `vb generate` and `vb work-list` use the same 5 seconds to find out which rules apply for which constants (`TIMEOUT` in `crates/rules/src/paths.rs`).

The reviewer of #29 saw this test fail once and pass three times with the same input. The probable cause is this limit, because it counts real time: at a load of about 33 on 16 threads, the slowest question took 2.0 seconds, and the load had been about 60 before. The text of the error was not kept, so this is not proved. The answer is never wrong, but a good set of rules can be refused on a busy computer.

- **a. 60 seconds in both places (recommended).** It costs nothing if the answers are quick, and is the same number as for [the search for operations](decisions.md#operations-that-one-instruction-can-do).
- **b. A limit that counts the solver's steps instead of time.** Then the result is the same on every computer. It needs a change in `isa-spec`, and numbers that must be measured first.
- **c. As it is,** and a run that fails this way is repeated.

Does not block #29, if its last tests pass.

The next one is Q162.
