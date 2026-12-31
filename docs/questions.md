# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

**What waits:** a small part of the texts and answers for the first real optimization, since 31 December 2026, 13:05. The rest of that work goes on.

## Q523: How do questions count for the limit of 5?

An agent may have at most 5 open questions to the orchestrator (Q425). This number was a proposal, and the practice run should show whether it fits. Each rule that fits no list counts as one question.

In the practice run, one agent sent 11 rules for branches together, and later 6 more while 5 questions were open. Both submissions were refused (source: the log of the run). But the orchestrator decides once for all rules of an idea with the same outermost operation, so one answer would have been enough for each. For 5 rules that were allowed, it answered one question, and its other four answers got an error, because everything was answered already.

- **a (recommended):** rules of one idea with the same outermost operation are one question. They count once for the limit, and the orchestrator sees them together. The limit stays 5. What needs an answer does not change, and neither does who gives it.
- **b:** they still count one by one, but the limit becomes 20.
- **c:** nothing changes. Agents must split such submissions.

## Q524: What does the orchestrator hear while it waits?

`wait_for_news` tells the orchestrator about questions, finished agents and accepted changes. It does not mention reports of agents, or submissions that were refused or not accepted. Both are only in `overview`. In the practice run, an agent asked in a report which programs count. The orchestrator did not look, and never reacted.

- **a (recommended):** a new report gives one short line as news: who reported a problem, and that `overview` shows it. Refused submissions stay only in `overview`, because each piece of news costs a call of the orchestrator.
- **b:** also one line for each submission that was refused, or measured and not accepted.
- **c:** nothing changes.

The next question is Q525.
