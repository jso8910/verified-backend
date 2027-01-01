# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q610.

**Q609: does a value between two rules count as overwritten?** Two of your decisions contradict each other in one case. By [Q520](decisions.md#choosing-by-the-cost-of-whole-expressions), separate rules win over one large rule with the same instructions if the cycles are equal. By [Q591](decisions.md#rules-that-change-less), fewer overwritten operands win. An example is `(a + b) + (c + d)` on an ISA whose `add` replaces its first operand, such as our test ISA `toyshort`:

| | Cycles | Overwritten operands | Additional registers |
|---|---|---|---|
| Three separate rules | 3 | 3 | 0 |
| One large rule with the same three instructions | 3 | 2 | 1 |

The separate rules also overwrite the value between two rules, which nobody else needs. So the large rule now wins, although it saves nothing and may need one register more. Both ways are proved.

- a) Yes. The code stays as it is, and the sentence of Q520 is corrected: separate rules win only if both overwrite equally many operands.
- b) No, like its register in Q520. This fits the reasons of both decisions best. But both searches, in the compiler and in Rust, then need another lower bound. This is new strict code, and the search on Lanai and ARM waits for it.
- c) Yes, and in a large rule such values count too. Then both ways are equal here, and Q520 holds again.

**Recommended:** a, like the reviewer. On Lanai and ARM, this concerns almost only conditional instructions, and on RV32IM and OpenRISC no rule of stage 4 overwrites an operand. If a measurement later shows a loss on another ISA, b can still be built.

**Source:** the strict review of Q591 (#170) measured the example with a test. How often this happens in programs is not measured.

**Waits:** the merge of Q591, and with it the new search on Lanai and ARM.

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

**Q603: what do the runs wait for?** All of them use the same version of the tool. **Corrected on 1 January, 13:20:** this question said that the new order of rules (Q591) changes the results. That is wrong on RV32IM: none of its 650 rules overwrites an operand (counted with the new code).

- a) For everything that is almost ready: the faster checks and the check of flags (#166, #163), the new order of rules (Q591), cycles in `compile` (Q581), the warning about library calls (Q592, Q598) and the final rules (#169). But at the latest until 2 January, 12:00. Then the runs use what is merged.
- b) Only for #166 with #163.
- c) For nothing.

**Recommended:** a. None of them is really necessary for RV32IM. But Q581, Q591 and Q598 change what the agents see, so they have to come before all runs or after all. The second trial with constants (Q588) is not awaited: it is only a measurement, and you decide later what is built.

**Source:** the tokens are counted in the log of [the first run on RV32IM](harnesses.md#the-first-real-run-rv32im). The prices are from Anthropic's page on 1 January. The share of the week compares the local logs (810 dollars since 31 December, 9:00) with the 31% that Claude Code shows. Nearly all of this was Opus, so it is not checked whether Haiku and Sonnet count in the same way.

**Waits:** only these runs. They could start on 2 January if the answers are there by then.

**Q604 to Q606: three gaps when another optimization finds a rule contradicted.** A contradiction means that the prover said both "proved" and "wrong" about the same rule. So there is a mistake in our tool, and the rule must not be used. The review of the final rules (#169) found these gaps in [your decision about it](decisions.md#more-details-of-the-optimization-harness) (Q594). No run until now had a contradiction.

**Q604: does an optimization look at the other logs once more after it has written its final rules?** It looks before it writes. If another optimization finds a contradiction in this short moment, the files still say "proved".

- a) Yes. If there is a contradiction now, the rule is marked as wrong in the files, and the command refuses.
- b) No, the gap stays and is documented.

**Recommended:** a. Whoever finds a contradiction writes it to its log first, and then marks it in the files that exist. So one of the two always sees the other. It costs little time, because only logs are read.

**Q605: what does `--continue` do if another optimization has found a contradiction about a rule that this one has accepted?** Today it says nothing. The agents can use the whole budget, and only the final rules are refused.

- a) It refuses at once, before any agent works.
- b) It warns you and goes on. Somebody must then remove the rule before the final rules can be written.
- c) Nothing changes, and the gap is documented.

**Recommended:** a. A new optimization already refuses if a rule of its run is contradicted (Q483), and a contradiction in its own log ends an optimization for good (Q355). The reviewer recommends b, because the work can still be saved if the rule is removed. But the results would then come from a tool with a known mistake.

**Q606: when are two rules the same rule?** Today only the name of the rule does not count. If the same rule calls a value `$other` instead of `$a`, a contradiction about it is not noticed.

- a) Names of values do not count either, everywhere where contradictions are compared. This is a small strict change of its own, and not urgent.
- b) It stays as it is, and the gap is documented.

**Recommended:** a. Both are the same rule for the prover. Until then, the second rule has its own proof, so this gap alone does not make a wrong rule count as proved.

**Source:** the reviewer tried the cases of Q605 and Q606 with small tests on `toymin`. The gap of Q604 comes from reading the code, and nobody has seen it happen.

**Waits:** nothing. #169 is merged with these gaps documented. The changes come afterwards, together and with a strict review.

**Q607 and Q608: how do the rules of the new search on Lanai and ARM get into our rules?** You ordered this search for Q591. It starts when the new order of rules is merged, and uses the existing command for a run with only the search, without an LLM. Only the operations are taken that have rules which overwrite an operand: 94 of 766 rules on Lanai and 88 of 3,033 on ARM. All of these old rules come from the search, and none from an agent.

**Q607: which origin do the new rules have?** Today `vb generate` refuses a file with rules of two runs, because [a run uses only its own rules](decisions.md#a-run-uses-only-its-own-rules).

- a) They count as a later part of the same run, with an origin of their own such as `search:stage4-lanai/again`. This is like `--search-again`, which replaces one rule in an optimization (Q569). The log of the run gets the old and the new rules. This is a small strict change.
- b) The search starts a new run, and only its rules are used. Then the rules from the agents of stage 4 are missing, and a new run with an LLM has to fill the gaps.

**Recommended:** a. It was the search of the same ISA, only with another order, and it is visible which rules are from the second part.

**Q608: which old rules are replaced?**

- a) Only those for which the new search found a better one in the new order. All others stay.
- b) All rules that overwrite an operand.

**Recommended:** a. For some operations, a rule that overwrites an operand can be the best or the only one. In both cases, the work list must be complete afterwards.

**Source:** the numbers are counted with the new code, on the rules in `rules/ISA/stage4-ISA`. That all old rules come from the search is the count of the author of Q591, and I have not repeated it.

**Waits:** the use of the new rules, and the measurement with them. The search itself does not wait for it.
