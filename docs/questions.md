# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q258: what changes after the practice run?

**Waits for it:** the next run with an LLM. The building can start at once.

[The practice run](harnesses.md#the-practice-run) covered everything, but its log shows six places where agents lost time or tokens. Each proposal can be accepted alone:

1. **The prompt says:** "Write rules only for your own entries. `work_list` also shows those of other agents." Three of eight agents tried others.
2. **The prompt allows several entries in one submission:** "Submit simple rules together, at most about 15. Submit difficult ones alone, because one wrong rule refuses the whole submission." It says "one entry at a time" now, nobody did that, and larger submissions saved calls.
3. **The prompt says:** "Claude Code may tell you a limit in dollars. It is a safety net for the whole run. Do not skip steps because of it." The other way would be to run without this second limit.
4. **Answers of the tools:** a refusal names all problems at once, not only the first name that exists already. If all entries of an agent are covered, each answer says so. The warning "it is never used" has the number of the rule.
5. **Order of the groups:** agents get the loads and stores of stack frames only after the group with the general ones has ended, and only those that are still open. In this run, that would have saved 42% of the tokens. On an ISA where the general rules don't cover them, the run takes a little longer.
6. **Optional entries:** you allowed the run for the 54 required entries, and the runner added 10 optional ones, because it does so in every run. They cost 0.5 cents. Should a run have a setting for "only required entries"? I recommend it, with the optional ones switched on normally.

**Recommendation:** all six.

The next one is Q259.
