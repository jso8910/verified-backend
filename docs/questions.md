# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q143. Does the runner ask for partial messages, to count tokens?

The budget needs the number of output tokens while an agent works. Claude Code's documentation says that this number is only a placeholder until the final result ([cost tracking](https://code.claude.com/docs/en/agent-sdk/cost-tracking)). Our own test showed the same. So a run can use clearly more than its budget before the runner notices.

- **a. Add `--include-partial-messages` (recommended).** Then each answer ends with a message that has the usage ([streaming](https://code.claude.com/docs/en/agent-sdk/streaming-output)). It also shows that an agent which thinks for a long time is not stuck. It is missing if the connection breaks, so the final result still corrects the count. Not tested yet with version 2.1.358, which has the option.
- **b. Keep the options as they are,** and accept that output is counted late.

`--model` joins the documented options in any case, because the runner must name the model. Blocks the exact counting in B5.

### Q144. What does the second attempt at unsolved entries look like?

Decided: if budget is left at the end, a new agent tries each unsolved entry once more. Not decided: one entry for each agent or several, and with which limit.

- **a. Groups again, with a new limit of the same size for each entry (recommended).** The entries are grouped by the same table as before, because entries of one kind often need the same instructions. The budget of the run still limits everything.
- **b. One agent for each entry, with a new limit.** More attention for each entry, but every agent reads the instructions again.
- **c. Groups, but only with what is left of the old limit.** An entry that used up its limit then gets no second attempt.

Blocks the second attempt in B5.

### Q145. When does the runner try again after a rate limit without a time?

The message about a rate limit usually says when it resets, but this field is optional ([its type](https://code.claude.com/docs/en/agent-sdk/typescript)).

- **a. A setting, with 15 minutes as its first value (recommended).** The number is a guess. A try that is refused should cost almost nothing, but this is not checked.
- **b. Stop the run, and wait until somebody continues it.**

If the message says that the included usage is exhausted and credits are required, the run always stops, and never buys anything. Blocks a small part of B5.

### Q146. Does the log of a run contain everything that an agent writes?

The log has each call, answer and proof. The text and the thinking of an agent are only in Claude Code's own files, which it deletes after some time (`cleanupPeriodDays`). You want all output of a full run analysed.

- **a. Yes, in the log of the run (recommended).** Results of tools are left out, because the log has them already. The size is not measured yet.
- **b. Yes, in a file of its own beside the log.** The log stays short, but two files have to be read together.
- **c. No.**

Blocks this part of B5.

### Q147. Which settings of the computer may reach an agent?

- **a. Only a fixed list (recommended):** `HOME`, `PATH`, the language, the proxy and `CLAUDE_CONFIG_DIR`, besides what the runner sets itself. `CLAUDE_CODE_DISABLE_CLAUDE_MDS=1` keeps every `CLAUDE.md` and the automatic memory away from the agents. Then two runs do not differ because of who started them.
- **b. Everything,** except a list of variables that are known to change something.

With a, **an `ANTHROPIC_API_KEY` is not passed on,** so agents always use the subscription. Otherwise Claude Code would use the key and charge for it, even if somebody is logged in ([environment variables](https://code.claude.com/docs/en/env-vars)). Blocks this part of B5.

### Q148. How does the work list learn what an ISA can do in one instruction?

The tool will compare every instruction with every operation, and prove the matches. The work list then names the instruction at an optional entry that has no rule. This search takes time, which is not measured yet. But `vb generate`, the harness after each change, and many tests build the work list too.

- **a. Only when asked (recommended).** A new command, `vb find-operations ISA --seconds LIMIT`, prints the matches as rules. `vb work-list ISA FILE --seconds LIMIT` runs the same search first. `LIMIT` is the time for each proof, as in `vb prove`. Without it, the list says that nothing was searched, so nobody takes a missing instruction for "there is none". A run of the harness searches once at its start, and uses the result for every list.
- **b. Always.** The list is always complete, but every `vb generate` and every test waits for the search.

Blocks only the connection to the work list. The search itself continues.

The next one is Q149.
