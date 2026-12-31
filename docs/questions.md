# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Assumptions of long proofs: Q495 and Q496

The prover asks the solver two things: can the claim be wrong, and can all assumptions be true at the same time? Decided is that [an example may answer the second question](decisions.md#details-of-proofs) if the solver runs out of time (Q414). The agent that builds this found on 31 December that this does not help Lanai's `bitreverse`, the rule that it was made for. **Waits:** the strict review of the prover's branch, probably from about 11:00 on 31 December. Both answers can come later, but then this part is reviewed twice.

**Q495: May one proof remember that its assumptions are possible?** A long rule is proved in parts, and `bitreverse` has more than 400 (measured by the agent). For each part, the solver gets both questions again (`Claim::check` in `isa-spec`, called for each part by `prove_each` in `crates/model`; the coordinator read both). No question is hard, and the slowest took 1.8 seconds, but together they reach 60 seconds.

- **(a)** Only what is decided. `bitreverse` stays without an answer.
- **(b, recommended)** After it was shown once that a list of assumptions is possible, by the solver or by an example, later parts of the same proof with exactly the same list only get the first question. The agent tried this: `bitreverse` is proved in 33.6 seconds, with the same limit. It cannot accept a wrong rule, because whether assumptions are possible does not depend on the part that is proved from them. The first question still always goes to the solver. A list does not count if products had any value in the question. This decides what counts as proved, so it gets the strict review, with deliberately contradicting assumptions.

**Q496: May an example also answer the last question of a proof?** At the end, the prover asks once more for an input for which the assumptions are true and the pattern has a result (`Question::show` in `crates/prover`). Q414 does not name this question.

- **(a, recommended)** Yes, if the solver runs out of time there too. The example has to make the assumptions true and give the pattern a result. So it has to show more than in Q414, not less.
- **(b)** No. A proof that only misses this stays without an answer.

## A larger budget after the end of an optimization: Q497

**Q497: How does a run go on after the orchestrator has ended it?** Decided is that you may [raise the budget of an optimization run](decisions.md#the-runner) that ended because too little was left for another round (Q407). The agent that joins the harness read the code on 31 December: the orchestrator then hears that no round fits any more, ends the run itself, and another agent writes the final report. So your larger budget would come after both, and the code has no way back from there. **Waits:** nothing. The first runs only need it if one ends for this reason.

- **(a, recommended)** The raise is allowed if the log shows that a round was refused for this reason. A new line in the log opens the run again, and a new orchestrator leads it, with the text that a replaced one gets too. The old report stays in the log, and a new one is written at the end. The number of rounds stays as at the start, so this only helps if some were left.
- **(b)** The same, but no second report is written. This saves its tokens, but the final report then says nothing about the later rounds.
- **(c)** No way back. A new run starts from the rules of the old one, and Q407 only holds for the rare end before the first round.

The next one is Q498.
