# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## The visible half of the benchmark: Q402 and Q403

**Q402: How does the tool learn which programs are visible?** **Waits:** every measurement with the real benchmark, so the practice run of the optimization harness (C9), where time goes (C5) and C0. The parts that are being built now use invented programs and `tests/c`. The draw wrote both halves into [the secret file](testing.md#benchmark-programs), and nothing else has them. Nobody may open it, so at the moment no tool knows the visible half either. The coordinator found this in the script and the plans on 31 December.

One thing holds for every option: the list of all programs is public, so whoever knows the visible ones also knows the names of the hidden ones. Agents of a run see results of visible programs, and the coordinator reads the log. So the names can't stay secret from those who develop the tool. What can stay secret are the hidden programs' numbers.
- **(a, recommended)** A small command, reviewed first, writes only the visible names to `tests/visible-half.txt`, which goes into git. You run it once yourself, because it opens the secret file, and it takes the permissions away again. Afterwards, every tool reads only this public list, and nobody needs the secret file until the hidden half is measured. The agents of a run still have no access to files, and never see a list of all programs.
- **(b)** The program of the harness reads the secret file at the start of each run, and you open it each time. No list is in git, but the log of the first run shows the same names, and the secret file is opened often.
- **(c)** As a, but the list stays outside of git, beside the secret file and readable for the tool. This keeps the names from the public until the last run, but not from us.

**Q403: What may those who develop the tool measure until the last run?** **Waits:** comparing the next compiler versions, such as choosing by cost (C1), probably from the evening of 31 December. The decision says that [results before the last run are only totals](decisions.md#test-programs), because a program is not hidden any more if somebody sees its numbers and then changes the tool. But it only speaks about the command that measures the hidden half. `scripts/compare-quality.sh` compares two versions of our compiler, and names the best and the worst program out of all, also hidden ones.
- **(a, recommended)** Single programs only from `tests/c` and the visible half, as soon as Q402 has given the list. For all programs together, only means. The tests still run all programs, and a wrong result is always shown with its name, because correctness comes first.
- **(b)** Like a, but without means over all programs. This is stricter: even a mean could influence a change of the tool a little. But then nobody notices if a change helps only visible programs.
- **(c)** Developers may see everything, and only the LLMs of a run may not. This is easiest, but the hidden half then only shows whether agents fitted their rules to the visible programs, and not whether we did.

Until the answer, the coordinator and all agents do as in a, and look at no numbers of single benchmark programs at all.

## Names of three tools: Q404

**Q404: What are these tools of the optimization harness called?** **Waits:** the final prompts (C10), and the parts of C6 and C8 that build these tools, from the morning of 31 December. Until the answer, drafts use the recommended names, which are easy to replace. Q401 decided the orchestrator's tools, but three jobs that are decided have no tool with a name yet. The names reach the prompts, so this is no small detail that the coordinator may settle.

1. **Showing the result of a submission,** and waiting for it up to two minutes ([Q395](decisions.md#details-of-the-optimization-harness)).
2. **Showing the lists of all areas,** and whether a pattern is in the agent's own area, in another one or in none.
3. **What the orchestrator and the writer of the final report read** besides notes and rules: submissions with their results, reports of agents, and the share of the budget that is used.

- **(a, recommended)** For 1, `work_list` with the number of a submission: it already shows the agent's area and results. For 2, a new tool `list_areas`, with an optional pattern. For 3, one new tool `overview`. This adds only two tools, and each description stays short.
- **(b)** For 1, a new tool `show_submission`. For 2, a part of `work_list`. For 3, one tool for each kind. Each tool then does only one thing, but every agent pays for more descriptions in each call.

The next one is Q405.
