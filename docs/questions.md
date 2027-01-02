# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q663.

**Nothing waits for an answer now.** Q662 must be answered before the next runs that show agents where the time goes (Q645).

## Q662: does a new build of LLVM end a measurement of "where the time goes"?

[Your decision](decisions.md#harnesses-for-the-llm) of Q657 says: if a submission stops this measurement, the finished programs stay in memory, and it goes on there as long as the accepted rules are the same.

A review found a case that Q657 does not name. A submission can need a new build of LLVM, for example for a rule with a new set of registers. If the submission is refused, the accepted rules stay the same, but the measurement goes on with the new build. Such a new set [can change which registers LLVM chooses](trust.md), also in programs that do not use the rule. So the numbers can come from two slightly different compilers. Nobody has seen this happen. It concerns no proof and no accepted rule, only the numbers that agents see.

- **a)** Keep the finished programs, as Q657 says, and describe this in the docs.
- **b)** Start again after every new build. Always right, and the simplest. A complete measurement takes 22 to 27 seconds on RV32IM, so little is lost.
- **c)** Start again only if the new build has other sets of registers. Loses less, but needs one more comparison.

**Recommendation: b.** The reviewer recommends c, because b also loses work if the new build only has more instructions.
