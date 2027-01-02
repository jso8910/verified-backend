# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q666.

**Q665 must be answered before the six runs of Q645 start.** Nothing waits for it before that.

## Q665: Two details of the six runs of Q645

The designer [ordered these runs](progress.md#the-six-runs-with-and-without-where-the-time-goes): three with "where the time goes" and three without.

**1. Do the runs without it get the table of Q646?** This table shows, after a submission that makes programs slower, which rules are used more or less than before. It uses the same counting as "where the time goes", and [Q646](decisions.md#harnesses-for-the-llm) makes it a normal part of the answer.

a) **(recommended)** Yes, all six runs have it. The only difference is then the tool `time_shares` and the shares in `list_rules`, and whether to switch these on is what we want to know.
b) No, the three runs without it have no such numbers at all. The difference is larger and easier to see, but nobody knows then which part helped.

**2. Order and limits.**

a) **(recommended)** Alternating: with, without, with, without, with, without. If something changes during the night, for example the service of the LLM, it then affects both kinds. Everything else is as in the comparison of three models: medium effort, 12,000,000 weighted tokens (at most $1.20 for Haiku), 3 rounds, 4 agents at once, 8 in a round, and the same limits for areas, orchestrator and report. GCC's complete tests run after each run.
b) First the three with it, then the three without.
