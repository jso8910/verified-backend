# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## For phase B, the selection harness

### Q12. The rest of the harness design

[Harnesses](harnesses.md) marks what is decided. Are the other parts of [the selection harness](harnesses.md#selection-harness) and of [what both share](harnesses.md#both-harnesses) approved? The ones that matter most:

- [One pseudo-instruction for each description](harnesses.md#time-of-a-trial), instead of one for each rule, so that a trial rarely needs a new build of LLVM.
- The final backend keeps compiled tables. A test compares its output with that of `llc` reading the rules from a file.
- `vb prompt` prints everything that an agent gets, and each run logs it.

Recommended: yes. Blocks most of phase B.

### Q13. One server for all agents of a run, or one each

All agents change the same set of rules.

- **a. The runner starts one server, and all agents connect to it (recommended)**, over HTTP on this computer only, with a random key for each run. All rules are then in one place.
- **b. Claude Code starts a server for each agent**, and these share files with locks. No network, but more that can go wrong.

Either way, recommended: use `rmcp`, the official Rust library for MCP, instead of our own code for the protocol.

Blocks the server.

### Q14. What the search does with its results

- **a. Proved rules are added at once, the cheapest for each entry (recommended).** An LLM works only on what is left. An agent can still replace such a rule.
- **b. An LLM looks at every result first.** Uses tokens for entries that are already solved.

Recommended limits: try every single instruction and every sequence of two, then three while time is left. The time for each entry is proposed after measuring.

Blocks the search.

### Q24. May the search find the same rules in every run

Every run must [find its rules again](decisions.md#a-run-uses-only-its-own-rules). An LLM's answers vary. But the search is a fixed procedure: for the same ISA and enough time, it finds the same rules each time, although it really searches again.

- **a. That is fine (recommended).** The search is also the baseline that shows what the LLM adds, and a baseline should not vary. Backends still differ in everything that an LLM writes.
- **b. The search tries candidates in a random order for each run**, and takes the first good one. Backends then differ more, but may be slower for no reason, and runs are harder to compare.

Blocks the search.

### Q15. Which tools are built first

[Harnesses](harnesses.md#tools) says that the first version can do without `search_sequence` and `compile`.

- **a. All eight tools in phase B (recommended).** The search exists by then, and `compile` shows which rules LLVM never uses.
- **b. Six first**, and the other two after the first runs.

Blocks the end of phase B.

### Q16. How the selection harness divides its work

Recommended, all as settings:

- Four agents at once, because proofs and LLVM builds need the same processor.
- A limit on tokens for each entry, so that one hard entry cannot use up the budget. If budget is left at the end, a new agent tries each unsolved entry once more, and sees the earlier attempts.
- Required entries first. Agents get an optional entry only if the search finds that the ISA has a related instruction. For the others, LLVM's own expansion stays.

Blocks the runner.

### Q17. Where runs and their rules are stored

- **Logs:** recommended `~/Research/compiler/vb-runs`, or `$VB_RUNS`. They are outside every worktree, so removing one cannot delete them.
- **Rules and proofs of a finished run:** recommended `rules/ISA/RUN.rules` in git, one file for each run, because runs never share rules.

Blocks the runner.

### Q18. Models and repetitions for step 5

Which models write the rules in full runs, how often is each run repeated, and how are tokens weighted?

- Recommended: Sonnet 5.6 for every ISA, three times each, and Opus 5.6 three times on RV32IM to compare.
- Recommended weights, in proportion to prices: input 1, writing to the cache 1.25, reading from it 0.1, output 5. The current prices are checked first.

Blocks only step 5. The budgets come with the proposal of the runs.

## For phase C, the optimization harness

### Q19. When library functions are measured

The measurement is decided, as part of generating the backend. But `vb generate` runs before LLVM is built, so there is no compiled library to measure yet.

- **a. Right after the selection harness has a working backend (recommended).** The tool builds the library with it, measures each function on fixed inputs, and stores the numbers with the run. They stay the same during the optimization, so that costs can be compared.
- **b. Again after every accepted change.** More exact, but the costs of all rules then move all the time.

The time of a division depends on its inputs. Recommended: the average over a fixed mix of small, large and special numbers.

### Q20. Where the costs of instructions come from

The ISA specification gives the cost of each instruction, but no specification has any yet.

- **a. From the manual of a real processor (recommended).** ARM's comes from the ARM7TDMI manual. For RV32IM the designer names a processor. Without one, every instruction costs 1.
- **b. Every instruction costs 1.** Then few `combine` rules can ever be better.

### Q21. A submission that reaches the limit of combining steps

- **a. It cannot be accepted (recommended)**, and the agent sees which rules undo each other. Then such a conflict cannot reach the final compiler.
- **b. It can be accepted**, and the final report lists it.

### Q22. Which programs stay hidden from the LLMs

Recommended: agents see measurements of the programs in `tests/c` and of half of Embench. The other half is only for the final result. The halves are chosen at random and written down before the first run.

### Q23. The rest of the optimization harness

Are the parts of [its design](harnesses.md#optimization-harness) that are not marked as decided approved, such as that the server keeps a copy of the note as it was when an idea was submitted? Recommended: yes. Settings, models and the plan for the [experiment](harnesses.md#experiment-areas-or-a-message-board) come with the plan for phase C, because the results of step 5 can change them.
