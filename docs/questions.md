# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Stored proofs about the stack pointer: Q498

**Q498: Is an old proof about the stack pointer forgotten too, if `vb prove` stops?** For some rules, the file with the proofs has two answers: that the rule is right, and whether its result may go into the stack pointer. If `vb prove` stops because a rule was proved in two different ways, it stores no new proofs, but it does store that an old proof is forgotten, if the repetition gave no proof ([decided](decisions.md#stored-proofs), Q474). This doesn't say what happens if the rule is proved again, but the solver has no answer in time about the stack pointer. I read the code: after a normal end, the file then says `sp-unknown`, and the compiler never puts the result there. After such a stop, the old `sp` would stay, and `vb generate` would still allow it. **Waits:** only the last word on this part of the branch `prover-answers`, before its merge. The work goes on, with b until you answer.

- **(a, recommended)** Yes. Before it stops, it also stores `sp-unknown` for such a rule. This is the stricter way, and equal to a normal end. It costs one more condition and one test.
- **(b)** No. Only a rule without any proof is changed. The old answer about the stack pointer was proved once, so it isn't wrong, but it can't be repeated in time.

The next one is Q499.
