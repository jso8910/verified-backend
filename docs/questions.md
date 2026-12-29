# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q123. What happens to rules for frames that need more than three new registers at once?

In a function with a large frame, the compiler calculates offsets after registers are assigned. If no register is free then, it stores one in a slot on the stack. There are [three such slots](decisions.md#code-generation-) (`FrameLowering.cpp`, checked). A rule that keeps four or more new values at once can need more, and then the compiler stops with an error. It gives no wrong program. The work list and `vb generate` accept such a rule today.

The agent for the work list tried this on toymin with artificial rules and six functions: with three values, all compile. With four, one fails, and with five, three fail. By a rough count of the agent, no hand-written rule that frames use keeps more than one value. I did not repeat this.

- **a. The work list counts the values for the entries of frames (recommended).** If a rule needs more than three, the entry is open, and the reason names the rule and the number. The compiler does not change. This is a new condition, and it refuses some rules that are correct. An agent can write the rule with fewer values.
- **b. The same count, but the compiler gets as many slots as the rules need,** at least three. No rule is refused. Only frames in a compiler with such rules get larger. This is more work, because the reach of loads and stores near the stack pointer depends on the number of slots.
- **c. Always more slots, such as eight.** Then every function with a large frame needs more stack, and a rule with nine values would still fail.
- **d. Only the documentation names it.**

**When:** I recommend the second part of the work list, which follows the stack pointer check anyway. #29 is then merged without it, and its page names the gap. No rule that exists needs it before.

Blocks nothing now.

The next one is Q124.
