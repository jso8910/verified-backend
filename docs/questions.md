# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q249: how large may one rule be?

**Waits for it:** nothing now. It is needed before the first full run with an LLM.

A submission may have 64 KiB in one single rule. The time limit of a proof only counts from the first question to the solver on. The work before that has no limit: a rule with 800 instructions took 19 seconds, and one with 1,800 more than 60, with a limit of 5 seconds. So one agent can keep a processor busy for a long time. The name of a rule can have about 60,000 characters. Source: measured by the author of the attacks on `toymin`. The largest hand-written rule has 10 instructions, and the longest name 48 characters.

**Options:** (a) at most 50 instructions in one rule, and at most 100 characters in its name, checked when a rule file is read. (b) The time limit also covers the work before the solver, and names stay as they are. (c) Both.

**Recommendation:** a. It is simple, and gives an agent a clear error. The numbers are a guess, far above every hand-written rule.

The next one is Q250.
