# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q224: may the practice run with Haiku start?

**Waits for it:** only the run itself, from the moment when the two changes below are merged. The designer starts it with a message in the coordinator's chat.

**What it is:** [stage 2 of the plan](next-steps.md#stages): `toymin` once with Haiku 5.5. Its results do not count. It shows whether agents understand the instructions, and where they get stuck.

- **Entries:** all 54 required ones of the work list (24 for selection, 30 for frames). The LLM also gets those that the search could solve, because more entries show more about the instructions.
- **Budget:** 5 million weighted tokens for everything together, which is 0.50 dollars at API prices. At most 150,000 for each entry. The first small test used about 15,000 for each of two easy entries.
- **Weekly limit:** probably less than 0.1 %. This is an estimate from the cost of the agents that work on the tool.
- **Settings:** medium effort, which is the default of Haiku 5.5, and four agents at once. A second attempt with a new agent for each entry that is still open, as decided.
- **What must be merged first:** the changes to the runner (Q200 to Q205: a stuck agent, the budget with unfinished answers, `/usage` before the start), and the answers about the harness (Q198, Q206, Q215, Q218). Not needed: the joint test of phase A.
- **Afterwards:** Claude reads the whole log, and reports what agents misunderstood, which entries are unsolved and why, and what it cost for each entry. Changes to the prompts are proposed, not made.

**Options:** (a) yes, with these numbers, as soon as both changes are merged. (b) Yes, with other numbers. (c) Ask again when everything is ready.

**Recommendation:** a. The budget is a hard limit, and what is learned about the instructions helps everything that comes after it.

The next one is Q225.
