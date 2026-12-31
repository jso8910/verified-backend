# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Q530: does a rule with a temporary register count as one that can be used everywhere?

**What waits:** nothing. The author of `combine-harness` has built option a (since 31 December 2026, 13:23).

[Q527](decisions.md#runs-of-the-optimization-harness) says two things that differ in one case. A new `select` rule is compared only with rules that can be used wherever it can, and the choice is the one that the warning "it is never used" makes. This warning asks that all registers of the other rule can be the ones that the new rule takes, also its temporary registers. The stack pointer is never a temporary register. So if a new rule can take the stack pointer, a rule with a temporary register does not count for it, although it could be used in all the same places. A test on toymin shows it: a rule with 9 cycles goes on beside one with 2 cycles that has a temporary register.

- **a (recommended):** it stays like the warning. A few more rules go on to the proof and the measurement, which still decide about them. So a dearer rule costs time, but it cannot make a program wrong.
- **b:** temporary registers do not matter for this choice, neither here nor for the warning. More useless rules wait, and the work list warns about more rules, on all ISAs. How many is not measured, and the change touches code that `costs-3` changes too.

The next question is Q531.
