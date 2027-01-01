# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q604.

**Q599 to Q603: how are Haiku 5.5, Sonnet 5.6 and Opus 5.6 compared in the optimization harness?** You approved [a proposal](decisions.md#runs-of-the-optimization-harness) for this on RV32IM. The recommended plan is nine runs, three for each model, all from the 650 rules of stage 4. It would cost about 110 dollars at API prices, which is about 4% of the week until 3 January, 18:00. The limits allow at most 220 dollars, or 8.4% of the week. Reading the logs costs more on top: perhaps half a percent to one percent of the week for each run, which is a guess. **No run starts without your own message in the coordinator's chat.**

| One run | Haiku 5.5 | Sonnet 5.6 | Opus 5.6 |
|---|---|---|---|
| The tokens of the first run on RV32IM at today's prices (calculated) | $0.66 | $11.60 | $23.19 |
| Likely (a guess from these numbers) | $0.60 | $10 | $26 |
| At most, with the limit of 12 million weighted tokens | about $1.20 | $24 | $48 |

**Q599: how many runs for each model?**

- a) One.
- b) Three, in three blocks. Each block has one run of each model.
- c) One block, and then you decide about the others.

**Recommended:** b. No run was ever repeated with the same version, so nobody knows how much results vary by chance. One run for each model shows only very large differences. You can also stop after each block.

**Q600: do these runs count as final results?**

- a) No. They choose the model for the next optimization runs, and the hidden half of the benchmark stays closed.
- b) Yes. Then the important part of the deliberate mistakes in our own code (`cargo-mutants`) must be finished first, and the command for the hidden half must be built.

**Recommended:** a. The tool still changes, and b cannot be finished before 3 January.

**Q601: which limits does each run have?**

- a) The same number of weighted tokens as the first run, for all models: 12 million, of which at most 400,000 for an area.
- b) The same number of dollars for all models.
- c) As a, but 600,000 for an area and about 17 million for the run.

**Recommended:** a. It has worked before. The report shows the gain at each cost, so the models can be compared at the same number of dollars too.

**Q602: does the first run with Haiku on RV32IM count as one of its three?**

- a) No, it is only shown beside them.
- b) Yes. This saves about 60 cents and 45 minutes.

**Recommended:** a. It used an older version of the tool, the compiler and the prompts.

**Q603: what do the runs wait for?** All of them use the same version of the tool.

- a) For the order of rules that overwrite an operand (Q591), the faster checks and the check of flags (#166, #163), cycles in `compile` (Q581), the warning about library calls (Q592, Q598) and the final rules (#169).
- b) Only for Q591 and for #166 with #163.
- c) For nothing.

**Recommended:** a, but b if the others are not merged by 2 January, 12:00. Q591 changes which rules the compiler takes, so results without it are soon out of date. The second trial with constants (Q588) is not awaited: it is only a measurement, and you decide later what is built.

**Source:** the tokens are counted in the log of [the first run on RV32IM](harnesses.md#the-first-real-run-rv32im). The prices are from Anthropic's page on 1 January. The share of the week compares the local logs (810 dollars since 31 December, 9:00) with the 31% that Claude Code shows. Nearly all of this was Opus, so it is not checked whether Haiku and Sonnet count in the same way.

**Waits:** only these runs. They could start on 2 January if the answers are there by then.
