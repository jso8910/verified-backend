# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Stored proofs about the stack pointer: Q498

**Q498: Is an old proof about the stack pointer forgotten too, if `vb prove` stops?** For some rules, the file with the proofs has two answers: that the rule is right, and whether its result may go into the stack pointer. If `vb prove` stops because a rule was proved in two different ways, it stores no new proofs, but it does store that an old proof is forgotten, if the repetition gave no proof ([decided](decisions.md#stored-proofs), Q474). This doesn't say what happens if the rule is proved again, but the solver has no answer in time about the stack pointer. I read the code: after a normal end, the file then says `sp-unknown`, and the compiler never puts the result there. After such a stop, the old `sp` would stay, and `vb generate` would still allow it. **Waits:** only the last word on this part of the branch `prover-answers`, before its merge. The work goes on, with b until you answer.

- **(a, recommended)** Yes. Before it stops, it also stores `sp-unknown` for such a rule. This is the stricter way, and equal to a normal end. It costs one more condition and one test.
- **(b)** No. Only a rule without any proof is changed. The old answer about the stack pointer was proved once, so it isn't wrong, but it can't be repeated in time.

## What counts for the limits of steps: Q499

**Q499: What exactly do the limits for the steps of a proof count?** [Decided](decisions.md#steps-of-a-proof-in-a-submission) are at most 64 steps for each rule, 8 KiB of text, and three times the solver's limit for all facts of a rule together (Q465). The agent that builds this found two points that this leaves open. I checked the first one in the documentation, which says that [the question about the stack pointer proves the facts once more](harnesses.md#intermediate-steps). A limit can only refuse a rule, so none of the options accepts anything wrong. **Waits:** the merge of the branch `prover-answers`, as for Q498. It is built with 1a and 2a until you answer.

1. **The time.** Some rules have two questions: whether the rule is right, and whether its result may go into the stack pointer. Each of them proves the facts.
   - **(a, recommended)** Each question has three times the limit for its facts, so a rule with both can take twice as long as you decided. Then the answer to the second question doesn't depend on how long the first one took.
   - **(b)** Both share three times the limit. This is what the decision says word by word. If the first question needs almost all of it, the second one stays without an answer, and the compiler never puts the result into the stack pointer.
2. **Steps and text.**
   - **(a, recommended)** Each fact, each use of a fact, also inside another one, each `unknown`, each `then` and each case counts as one step. The text counts as the tool writes and stores it, so comments and additional spaces don't count.
   - **(b)** The same steps, but the text counts as the agent has sent it.

The next one is Q500.
