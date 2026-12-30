# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q162. May a step go from one unaligned value to another in the proof?

On Lanai, a value that is exactly the pushed bytes below an aligned address is allowed [in some places](decisions.md#the-stack-pointer-inside-a-rule). The simulator and the proof differ in one case. A rule starts at such a value, goes to another such value, and then to an aligned one. The simulator refuses this, because it never accepts a change from one unaligned value to another. The proof allows it, because the first value is unaligned.

No hand-written rule does this. If one did, the simulator would stop in a test.

- **a. The proof refuses it too (recommended).** Then an LLM never gets a rule accepted that fails later in a test. It is one more condition, and an ISA hardly needs such a rule: it can go to the aligned value directly.
- **b. As it is.** The tests would find such a rule, but only after it is proved and accepted.

The next one is Q163.
