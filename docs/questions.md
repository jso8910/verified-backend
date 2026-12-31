# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Q533: what if a `combine` rule and one of LLVM's rules undo each other?

**Waits for the answer:** a small part of the optimization harness. No merge waits. Without an answer before the first run on RV32IM, that run would accept such rules without any message.

A `combine` rule of ours can turn `a - 5` into `a + -5` because that is cheaper, and one of LLVM's rules can turn it back at once. The two then go on until [the limit of steps](decisions.md#details-of-the-pass-for-combine-rules) (Q371). The program stays correct, but the compiler does useless work, and the function keeps whichever form it has at the limit. Comparing costs prevents this only between our own rules, because LLVM's rules don't compare costs.

- **a) (recommended) The harness refuses such a submission.** It compiles the visible programs anyway. If a function reaches the limit only with the new rules, the submission is refused, and the answer names the function and the last rules. The agent can then choose another form.
- **b) The submission is accepted if it makes the programs better,** and the answer and the report of the run name the circle.
- **c) Nothing now.** Our own tests of a run's rules fail at the limit, so we would see it after the run.

**Checked on 31 December 2026:**

- The compiler has a hidden option that makes reaching the limit an error and names the last rules (`FailsAtLimit` in `crates/emit/templates/Combiner.cpp`). The harness does not use it.
- The agent that writes the random mixes saw such a circle with costs switched on, for `against_llvm`, a rule of our tests that exists for this. Claude has not run it again.

**Not checked:** how often real rules do this, and how much longer such a function takes to compile. A circle in a program that is not among the visible ones would stay unseen with a) and b) too.

The next question is Q534.
