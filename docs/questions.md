# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Additional register classes in the trial compiler: Q315

**Waits:** nothing yet. It should be answered before runs whose results count. #76 is merged without it, and names the gap.

**Q315: What does `vb trial-rules` do if the trial compiler has a register class that the present rules do not need?** This is the opposite of [Q309](decisions.md#harnesses-for-the-llm). It happens when a rule is removed after LLVM was built: Lanai has 7 classes with all hand-written rules, and 6 without the comparisons. The final compiler would then have only the 6. The programs stay correct, but LLVM could choose other registers in a trial, so its measured cycles could differ a little from those of the final compiler. Nobody has seen yet that this really changes a program. The final measurements use the final compiler, so they are not affected. Source: the author of #76, who tried it with Lanai. Claude has not repeated it.

- **(a)** It accepts this, and only the documentation says so.
- **(b)** It refuses, and LLVM must be built again. A build is then useless as soon as such a rule is removed. This needs more work, because `vb generate --for-trials` keeps old classes on purpose.
- **(c, recommended)** It accepts this, and prints a warning that the cycles may differ from the final compiler.

The next one is Q316.
