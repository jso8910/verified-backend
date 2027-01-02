# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q669.

**Q665 must be answered before the six runs of Q645 start.** Nothing waits for it before that. Q668 must be answered before #184 is merged, which these runs need too, probably from about 2:00 on 2 January. Q667 must be answered before the next run with Sonnet or Opus. Q666 blocks nothing, but no run of the comparison may start after 3 January, 12:00.

## Q665: Two details of the six runs of Q645

The designer [ordered these runs](progress.md#the-six-runs-with-and-without-where-the-time-goes): three with "where the time goes" and three without.

**1. Do the runs without it get the table of Q646?** This table shows, after a submission that makes programs slower, which rules are used more or less than before. It uses the same counting as "where the time goes", and [Q646](decisions.md#harnesses-for-the-llm) makes it a normal part of the answer.

a) **(recommended)** Yes, all six runs have it. The only difference is then the tool `time_shares` and the shares in `list_rules`, and whether to switch these on is what we want to know.
b) No, the three runs without it have no such numbers at all. The difference is larger and easier to see, but nobody knows then which part helped.

**2. Order and limits.**

a) **(recommended)** Alternating: with, without, with, without, with, without. If something changes during the night, for example the service of the LLM, it then affects both kinds. Everything else is as in the comparison of three models: medium effort, 12,000,000 weighted tokens (at most $1.20 for Haiku), 3 rounds, 4 agents at once, 8 in a round, and the same limits for areas, orchestrator and report. GCC's complete tests run after each run.
b) First the three with it, then the three without.

## Q666: A third run for Sonnet and Opus?

[The six runs](harnesses.md#three-models-compared-on-rv32im) have ended. The designer wanted this question if Sonnet and Opus are within one percentage point. They are, as means of two runs:

| | Cycles at `-O2` | Bytes at `-Os` | Cost of both runs |
|---|---|---|---|
| Sonnet 5.6 | -5.78% (-5.78, -5.78) | -4.71% (-4.49, -4.93) | $26.88 |
| Opus 5.6 | -5.41% (-7.14, -3.64) | -5.32% (-6.39, -4.24) | $95.57 |

Most of the difference between the two runs of Opus probably has one cause: Opus 2 kept three bad `select` rules of the start. Removing them brought 3.8% fewer cycles in Opus 1. [The tool will soon remove such rules itself](decisions.md#runs-of-the-optimization-harness), before the agents start (Q644).

a) **(recommended)** No third run. It would mostly test again whether an agent finds these three rules, and soon that no longer depends on the agent. Sonnet was as good for about a quarter of the price, and more even. Which model finds better new rules is a question for runs after Q644, such as those planned in Q648.
b) One more run each, with the same version and limits: at most $24 and $48, and about three hours. Because of Q667, each can cost about 2% more. Three runs are still few, but one unusual run then counts less.
c) Only a third run of Opus, at most $48, because only its two runs differ much.

## Q667: When does the budget count a shortened conversation?

With Sonnet and Opus, Claude Code replaces a long conversation by a summary. It reports the tokens for this only when the agent ends, so the runner notices them late. In Opus 2 these were 28 summaries with 1.51 million weighted tokens, 12% of the budget. The last agent had five of them, and the run ended at 101.7%: $48.81 instead of at most $48. In Sonnet 2 they were 0.52 million. Haiku is not affected, because its conversations end before (0 summaries in Haiku 2).

a) **(recommended)** The runner estimates these tokens as soon as the summary is there, and replaces the estimate by the exact number when the agent ends. Claude Code's message names the length before and after. The estimate takes the full price for reading, so it is rather too high. Runs then stop a little earlier, and nearly never above the limit. An agent's own limit counts them in time too.
b) As now, and each order for a run says that it can cost about 2% more.
c) The reserve for the report gets larger by the same amount. The total then holds more often, but agents still go above their own limits.

## Q668: How does the refusal of an early end name the ideas?

[Q647](decisions.md#runs-of-the-optimization-harness) says that the refusal names the areas that ended at their token limit, and the ideas in their notes. But the tool cannot tell which part of a note is an idea.

a) **(recommended)** It names the notes of each area, and says that a note can have ideas that nobody has tried yet, and how to read it. This is built. Agents give their notes names such as `const-rotate-funnel-3cyc` or `select-zero-arms`, so most names already say what the idea is. But some are only called `running-log` (names from Haiku 1 and 2).
b) It also shows the beginning of each note. The orchestrator then sees more without a further call, but the text gets longer, and the beginning is not always the idea that is left.
