# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Q541: may the compiler read constants and casts below its limit of 4 operations?

**What waits:** the merge of `combine-costs`, and so the first run on RV32IM. It waits from now on. [The decision on Q526](decisions.md#details-of-the-pass-for-combine-rules) says that you hear it if a test shows that a step still makes a long chain slower. The second review found such a test on 31 December.

When the compiler chooses instructions for an expression, it looks at most 4 operations deep and takes what is below as a value in a register. This has two effects that the comparison of costs gets wrong. No program is wrong, only slower:

1. **A constant below the limit** counts as needed in a register. An example is `(((((a & 255) + x) ^ c) + d) ^ 285)`. The comparison thinks that 255 needs an instruction of its own, but later the compiler writes one `andi`. So a step "saves" an instruction that never existed, and the code gets one instruction longer.
2. **A cast between a pointer and a number** uses up one of the 4 operations, although it needs no instruction. A step can add such a cast, and the comparison does not know that. In one example with random costs, it expected 5 fewer and got 11 more.

- **a) (recommended) Constants and casts do not count for the limit,** for choosing instructions and for comparing costs. Choosing instructions gets a little better too. After this, `scripts/compare-costs.sh` and `mc` run again for the changed compiler.
- **b) Keep both, and document them.** Then many steps on long expressions save nothing, and some make the code longer.

**Checked:** both reasons in `Operations.cpp`, and that copies already do not count for the limit. **Measured by the reviewer,** in random programs for toymin with 14 plausible rules: of 126 functions with a changed expression, 16 got longer. With both corrections it was 2 of 48. The reviewer did not follow the last 2. The two compilers can also differ through LLVM's own rules.

The next question is Q542.
