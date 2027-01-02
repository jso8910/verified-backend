# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q667.

**Q665 must be answered before the six runs of Q645 start.** Nothing waits for it before that. Q666 blocks nothing, but no run of the comparison may start after 3 January, 12:00.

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

Most of the difference between the two runs of Opus has one cause: Opus 2 kept three bad `select` rules of the start. Removing them brought 3.8% fewer cycles in Opus 1. [The tool will soon remove such rules itself](decisions.md#runs-of-the-optimization-harness), before the agents start (Q644).

a) **(recommended)** No third run. It would mostly test again whether an agent finds these three rules, and soon that no longer depends on the agent. Sonnet was as good for about a quarter of the price, and more even. Which model finds better new rules is a question for runs after Q644, such as those planned in Q648.
b) One more run each, with the same version and limits: at most $24 and $48, and about three hours. Three runs are still few, but one unusual run then counts less.
c) Only a third run of Opus, at most $48, because only its two runs differ much.
