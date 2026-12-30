# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q171. Should the random tester also use other registers for each instruction?

**What waits:** nothing at the moment. The part would follow after the corrections of the prover are merged, on 30 December 2026.

On 29 December, reviews found [three ways to prove a wrong rule](trust.md#5-known-gaps-today). The first one is corrected on a branch. The random tester is there to notice such mistakes, because it does not use the prover's code. But for the first two, it accepted the wrong rules too, with 1000 inputs each. For the third one, this was not checked.

**Why** (found by reading the code): the tester gives each value of a rule one register and keeps it there. So two values that are needed at the same time never share a register. The compiler can put them into one register if they are equal, and it can move a value to another register between two instructions. The prover looks at both cases, in [two proofs](prover.md), but the tester only at one.

- **a. Yes (recommended).** For some of its inputs, the tester chooses new registers before each instruction, and values that are equal may share one. Equal values are tried often. The code for this exists already: it checks the solver's counterexamples. The tests get the wrong rules of all three kinds, and the tester has to refuse each. How much slower it gets is measured first.
- **b. No.** Mistakes of this kind in the prover are then found only by reviews, or by the comparison of all inputs on small ISAs in the tests.

The next one is Q172.
