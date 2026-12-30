# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q163. Does the proof refuse a rule whose first and last value are both unaligned?

[Decided](decisions.md#the-stack-pointer-inside-a-rule): on Lanai, the proof refuses a step from one unaligned value to another, but only wrong steps inside a rule. The decision does not name this case: a rule adds 16 in two steps of 8, and starts at an unaligned value. Then the first value, the step and the last value are all unaligned. Here the whole distance is wrong, and not a step.

- **a. The proof allows it, as for a rule that writes the stack pointer once (recommended, and built).** The simulator refuses it in the tests, and the compiler never asks for such a distance. A rule cannot know whether the stack pointer is aligned, so with b, no rule with several steps could move it on Lanai at all, not even between two aligned values.
- **b. The proof refuses it too.** Then only rules that write the stack pointer once can move it on Lanai.

The next one is Q164.
