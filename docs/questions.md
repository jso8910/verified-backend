# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## The three small runs with an LLM: Q323

**Waits:** each of [the three runs](next-steps.md#stages). The tool is ready for the first one when the harness parts [#91](https://github.com/jso8910/verified-backend/pull/91), [#94](https://github.com/jso8910/verified-backend/pull/94) and [#95](https://github.com/jso8910/verified-backend/pull/95) are merged. The other two also need [#97](https://github.com/jso8910/verified-backend/pull/97). **Claude starts none of them without your own message for it in the coordinator's chat.** A message can also say "as soon as it is merged".

| | Run 1 | Run 2 | Run 3 |
|---|---|---|---|
| Model | Haiku 5.5 | Haiku 5.5 | Opus 5.6 |
| ISA | OpenRISC | `toymin` | `toymin` |
| Search first | no | yes | yes |
| Entries | all 54 required ones | about 21: 6 required, and 15 optional for which nothing fits | the same as run 2 |
| Budget, weighted tokens | 5 million | 5 million | 5 million |
| At most, at API prices | 0.50 dollars | 0.50 dollars | 20 dollars |
| Of the weekly limit, at most | below 0.1% | below 0.1% | about 1% |

- **Everything else as in [the practice run](harnesses.md#the-practice-run):** medium effort, four agents at once, at most ten entries for each, two attempts, 150,000 weighted tokens for each entry, and 60 seconds for each proof. That run used 526,098 tokens for 64 entries.
- **Why OpenRISC for run 1:** it is a real ISA, and LLVM has no backend for it (checked in the source of our version), so a model can copy less from memory than on RV32IM. The search alone covers 50 of its 54 required entries, so there is something to compare with. RV32IM would be easier for a model, and `toyshort` cannot be remembered at all, but is not a real ISA.
- **What the runs show:** run 1, whether Haiku alone could write a backend for a real ISA, and what the search is worth. Runs 2 and 3, whether an LLM finds rules where the search finds none, and whether Opus finds more than Haiku.
- **What they don't show:** one run of each kind says little about the difference between two models. The search only tries one and two instructions. All numbers about the speed of programs come from benchmarks that are only [partly representative](testing.md#benchmark-programs).
- **The share of the week is an estimate.** This week, about 2,400 dollars at API prices were 77% of the limit (added up from the logs of Claude Code on this computer). It assumes that the limit counts models by their prices, which Claude has not checked.

**Q323: May the three runs have this ISA and these budgets?**
- **(a, recommended)** Yes, as in the table.
- **(b)** Run 3 gets 2.5 million, so at most 10 dollars. Then runs 2 and 3 are harder to compare, because one may stop earlier.
- **(c)** Something else, for example RV32IM for run 1.

## What comes after the three small runs: Q324 and Q325

**Waits:** nothing now. The answers decide what is prepared after the small runs. [Stage 4](next-steps.md#stages) was "the chosen model, three times on each of the other ISAs".

**Q324: Does stage 4 stay?** The search now covers all 54 required entries on five ISAs, so most of these 18 or more runs would show little about the LLM.
- **(a, recommended)** One run on each of the four real ISAs (RV32IM, ARM, OpenRISC, Lanai), with the search first. The toy ISAs are left out. RV32IM is still compared with LLVM's own backend. A run is repeated only if its result looks strange.
- **(b)** It stays as it was, three times on each ISA.
- **(c)** It is dropped, and stage 5 comes directly after phase C.

**Q325: How is the model for stages 4 and 5 chosen?**
- **(a, recommended)** Stage 4 uses Haiku, unless Opus covers entries in run 3 that Haiku does not in run 2. Stage 5, the real test, uses what the large comparison in phase C shows.
- **(b)** Both wait for the large comparison in phase C.
- **(c)** You choose after the small runs, without a rule set before.

## An optional entry that was only partly searched: Q326

**Waits:** nothing. It matters for runs with the search whose results count.

You decided that an entry gets an agent if the time of the search was over ([Q316.3](decisions.md#the-search-inside-a-run)). The search looks at two forms of an entry, such as `(mul $a $b)` and `(mul $a #c)`, and each has its own limit of 30 minutes. The tool looks only at the first form. So if the time was over only for the form with a number, the entry says "nothing fits" and gets no agent. The reviewer found this in the code (`Found::add_to` in `crates/search`), and found no real case.

**Q326: Does such an entry get an agent?**
- **(a, recommended)** Yes, and the report names the form that was not searched to the end. This follows the reason of your decision: time that is over never means "nothing fits".
- **(b)** No, only the first form counts, and the documentation says so.

The next one is Q327.
