# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

All of these are about phase C, [the optimization harness](next-steps.md#6-optimization-harness). They are from 30 December 2026. No work of phase B waits for them.

## Best answered first

### Q283. What do agents learn about the visible benchmark programs?

Decided: they see executed instructions and size for each program, and how often the benchmark uses each rule. `compile` never offers a program of the benchmark, "also not later, unless the designer decides it" (Q266). So nothing shows an agent, or the orchestrator that divides the areas, where the time goes.

- **a) (recommended)** The tool makes a table of the most executed patterns, with up to three operations: their share of the cycles, and in how many groups of programs they occur. No code and no names of programs. The number of groups helps against rules that fit only one program. Each instruction already has the number of its rule ([time of a trial](harnesses.md#time-of-a-trial)), so the simulator can count. The part that finds the operations around it is new, and not tried.
- b) Also the assembly of the most executed functions. It helps most, but invites rules for single programs, and changes Q266.
- c) Only the numbers for each program, as decided. Agents then guess from their own knowledge.

The designer has an own wish here, and works it out with vb-advisor (30 December 2026).

**What waits:** the table, and the first text of the prompts.

## Before the optimization harness is built

### Q286. How are subagents started?

- **a) (recommended)** The runner starts each one as a process of its own, as in the selection harness. The orchestrator asks for it with a tool of our server, and waits for news with another one. The server then knows each agent from a header that only the runner writes (`crates/server/src/calls.rs`). The token limits, notes, replacements and rate limits of the runner stay as they are. A crash stops one agent.
- b) With Claude Code's own tool `Agent`. A dummy server showed that subagents then have only our tools ([tools of the optimization harness](harnesses.md#tools-of-the-optimization-harness)). But all of them are in one process with one header. How the server would tell them apart, and whether the runner could limit each one, is not checked. Areas depend on this.

**What waits:** the runner of the optimization harness.

### Q287. What exactly does a list of an area look like?

Decided: the outermost operations, if needed with their operands. The more specific entry wins, and the server refuses lists that overlap without that. The proposal is Claude's to make ([areas](decisions.md#areas-of-the-optimization-harness)).

- **a) (recommended)** Each entry is a pattern in the notation of our rules, at most two operations deep, with `_` for anything and `#_` for a constant: `(mul _ #_)`, `(add _ (shl _ #_))`, `(add _ _)`. A rule belongs to an entry if its left side fits it, also with swapped operands where the order does not matter. "More specific" means that everything that fits one entry fits the other too. If two entries overlap, the server names a pattern that fits both, and accepts the lists once an entry for exactly this common part exists.
- b) Only outermost operations. Simplest, but "multiplication by a constant" is not possible, which the decision names.
- c) A fixed list of areas in the tool. No overlaps, but the orchestrator cannot divide an area in a new way.

It is the same for `select` and `combine` rules, so an agent can submit both together.

**What waits:** the areas.

### Q288. Who may change a rule that fits no list?

Decided: an added rule belongs to the area of its operation, and the orchestrator decides about rules that fit no list. Not decided is who may change such a rule later. The same holds for rules of the search and of the selection harness.

- **a) (recommended)** If the orchestrator allowed the idea, the rule belongs to its author until the end of the round. After that, and for all other rules without a list, each change is again a rule that fits no list: the orchestrator decides.
- b) Everybody may change it, and only the check for outdated versions protects it.

**What waits:** the areas.

### Q289. May a change be accepted that no visible program notices?

Decided: a mean above 1 is refused. If the mean is exactly 1 and the size is the same, nothing is said.

- **a) (recommended)** Adding is allowed: the rule is proved and cheaper by the costs, so it may help other programs. The answer says that no visible program uses it. **Removing or replacing** is allowed only if the rules that are left cover every case at no higher cost, by the same check as for waiting rules. Otherwise an agent could remove a rule that only hidden programs need, without noticing.
- b) Both are refused. Then the rules follow the visible programs more closely.
- c) Both are allowed.

**What waits:** accepting a change.

### Q290. Which programs must pass before a change is accepted, and what if one fails?

Decided: a change that makes "any test program" fail is refused. GCC's tests take up to 30 minutes in their short version ([decided](decisions.md#order-of-the-work-and-long-tests)).

- **a) (recommended)** For each change: `tests/c` and the visible benchmark, at `-O2` and `-Os`. After the run: the hidden half and the complete GCC tests. A wrong result with proved rules is a mistake in our tool, so it stands first in the report, and the designer hears about it. After a correction, the programs are compiled again with the same rules, as already decided.
- b) As a), and also GCC's short version after each round. This finds mistakes earlier, but each round waits up to 30 minutes.
- c) A wrong result also stops the run at once.

**What waits:** accepting a change.

### Q291. What happens to unfinished work, and how is the budget divided?

An agent can crash, reach its limit, or be stopped by the end of the budget, with a measured submission that nobody accepted. Decided: only an agent accepts, and an idea is handed over only if it waited because of its cost.

- **a) (recommended)**
  - **After a crash,** one new agent takes over the area in the same round, with all notes and measured submissions.
  - **Before its limit,** the runner tells the agent to accept its best submission or to leave it, as it asks for a note today.
  - **What is still left** can go to the agent of the area in the next round, with its note, like a waiting idea. Nothing is ever accepted automatically. The report lists the rest.
  - **Budget:** one for the run, a limit for each agent, and a number of rounds. The orchestrator can give an agent less, but not more. The runner keeps a part back, so that the orchestrator can always write the final report, and starts no round for which the rest is too small.
  - **Who knows:** subagents do not hear their budget (Q202). The orchestrator sees which share is used.
- b) The server accepts the best measured submission automatically. Nothing gets lost, but no agent has looked at the result.
- c) What was not accepted is lost.

The numbers (tokens, rounds, the reserve, "improves less than a limit", "clearly slower") are proposed after the practice run, because nothing is measured yet.

**What waits:** the runner of the optimization harness.

### Q292. Names, versions, and what an optimization starts from

- **Name.** One selection result can be optimized several times. A file may have rules from only one run (Q221). **Recommended:** an optimization is a part of its run, `RUN/NAME`, with a log and a folder of its own. The origin of its rules names both, and a file may have the rules of one run and one of its parts. The other way is a new run name, which needs an exception to Q221.
- **Start. Recommended:** only if every required entry has a rule and all programs of Q290 pass. The result of `vb run search` is enough if it is complete, because then nothing is left for agents.
- **Continue with another version. Recommended:** an optimization does not continue if something changed that can change a measurement: the compiler, LLVM, the simulator, the cost tables or the programs. A selection run may continue then (Q270). The reason: old and new numbers would be mixed. The other way is to measure everything again, and to mark the run as not comparable.

**What waits:** the names and versions before accepting a change, the rest before the first run.

## Before its first run

### Q293. Which runs, and with which models?

Decided: models for this harness get a plan of their own before step 6, one model for each run, and four settings in the experiment.

- **a) (recommended)** Each stage starts only when the designer says so, with a budget proposed from the stage before.
  1. A practice run on OpenRISC with Haiku 5.5, one round, whose results do not count. OpenRISC, because it is not one of the two ISAs of step 6, and one measurement takes about a quarter of the time that it takes on toymin (80 and 307 seconds of processor time for the whole benchmark, measured on 30 December 2026).
  2. RV32IM and ARM once each, with areas, and the model that stage 3 of the selection harness chooses. The orchestrator has the same model.
  3. The experiment: areas, board, both and neither, three times each on both ISAs. That is 24 runs, all from the same selection result for each ISA.
- b) As a), but the experiment with two settings only, areas and board: 12 runs.
- c) As a), with a stronger model for the orchestrator. It decides more, but this is an exception to "one model for each run".

**What waits:** nothing before the first run. The message board can be built after stage 2.

The next one is Q295.
