# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

**Q172 and Q173 belong to B2,** the part that decides whether a submission of an LLM is accepted.

### Q172. May a submission turn a covered optional entry into one that the work list cannot decide?

**What waits:** the last tests and the review of B2, from about 22:15 on 29 December 2026.

[Decided](decisions.md#harnesses-for-the-llm): the server refuses every change "that opens or breaks an entry that was covered", because nothing may get worse. This does not name `undecided`, which came later. An optional entry has this state if the list gives up after a fixed number of rewrites. Then the compiler may work, or never finish. `vb generate` still accepts such rules for optional entries. For required ones, `undecided` already counts as open.

- **a. No, the submission is refused (recommended).** Before, the entry was certain to work. Afterwards, the compiler may never finish. The answer shows the chain of rewrites, so the agent can change its rule. An open or broken entry may still become `undecided`.
- **b. Yes, and the answer only says so.** This is what the branch does now, until there is an answer.

### Q173. When does the tool ask whether a rule may move the stack pointer?

**What waits:** the join of B2 with the stack pointer check, in the night to 30 December 2026.

[Decided](decisions.md#costs-before-the-proof): "format and rule checks, random tests, costs, proof". The stack pointer check adds a question to the solver, with its own time limit: may this rule move the stack pointer? The solver is asked only about rules that write it more than once if their result is there. The work list and the checks of `vb generate` need the answer, so it has to come before them, and also before the costs.

- **a. Format and rule checks, random tests, this question, work list and checks of `vb generate`, costs, proof (recommended).** A wrong rule is refused before the solver is asked anything. The decision gets one more sentence: this question comes before the costs.
- **b. The same, but with the random tests directly before the costs.** This changes less in the order of today, but the solver may be asked about a wrong rule first.
- **c. Two checks.** The first one takes such a rule as one that may not move the stack pointer. The real question comes with the proof, and then the work list is calculated again. So the solver is never asked before the costs. But a rule that is only useful for the stack pointer would be refused in the first check.

### Q171. Should the random tester also use other registers for each instruction?

**What waits:** nothing at the moment. The part would follow after the corrections of the prover are merged, on 30 December 2026.

On 29 December, reviews found [three ways to prove a wrong rule](trust.md#5-known-gaps-today). The first one is corrected on a branch. The random tester is there to notice such mistakes, because it does not use the prover's code. But for the first two, it accepted the wrong rules too, with 1000 inputs each. For the third one, this was not checked.

**Why** (found by reading the code): the tester gives each value of a rule one register and keeps it there. So two values that are needed at the same time never share a register. The compiler can put them into one register if they are equal, and it can move a value to another register between two instructions. The prover looks at both cases, in [two proofs](prover.md), but the tester only at one.

- **a. Yes (recommended).** For some of its inputs, the tester chooses new registers before each instruction, and values that are equal may share one. Equal values are tried often. The code for this exists already: it checks the solver's counterexamples. The tests get the wrong rules of all three kinds, and the tester has to refuse each. How much slower it gets is measured first.
- **b. No.** Mistakes of this kind in the prover are then found only by reviews, or by the comparison of all inputs on small ISAs in the tests.

The next one is Q174.
