# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## A larger budget after the end of an optimization: Q497

**Q497: How does a run go on after the orchestrator has ended it?** Decided is that you may [raise the budget of an optimization run](decisions.md#the-runner) that ended because too little was left for another round (Q407). The agent that joins the harness read the code on 31 December: the orchestrator then hears that no round fits any more, ends the run itself, and another agent writes the final report. So your larger budget would come after both, and the code has no way back from there. **Waits:** nothing. The first runs only need it if one ends for this reason.

- **(a, recommended)** The raise is allowed if the log shows that a round was refused for this reason. A new line in the log opens the run again, and a new orchestrator leads it, with the text that a replaced one gets too. The old report stays in the log, and a new one is written at the end. The number of rounds stays as at the start, so this only helps if some were left.
- **(b)** The same, but no second report is written. This saves its tokens, but the final report then says nothing about the later rounds.
- **(c)** No way back. A new run starts from the rules of the old one, and Q407 only holds for the rare end before the first round.

The next one is Q498.
