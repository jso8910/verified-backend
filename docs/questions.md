# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

Q280 to Q293 are about phase C, [the optimization harness](next-steps.md#6-optimization-harness). They are from 30 December 2026. No work of phase B waits for them.

## Best answered first

The first work of phase C could start with these answers.

### Q280. May the first units of phase C start beside phase B?

Phase B was allowed to start before the end of phase A, only with places for writers that phase A did not need ([decided](decisions.md#harnesses-for-the-llm)). Nothing says this for phase C. Three units need nothing from the harness of phase B: the cost of whole expressions, and `combine` rules in the rule format and the prover, and in the compiler. A fourth one, the measurement for [`search_sequence`](next-steps.md#proposal-search_sequence-also-searches-for-operations), needs only the draw of the hidden half, so that nobody looks at programs that are hidden later.

- **a) (recommended)** Yes, for these four, with places that phase B does not need. The first three get strict tests and reviews, and nearly everything else in phase C needs them.
- b) Only the measurement, which changes nothing in the tool.
- c) No, phase C starts when phase B is finished.

**What waits:** the three units from now on, and the measurement from the draw on.

### Q281. In which order does the compiler choose, once it compares whole expressions?

The backend will choose by the cost of the whole expression ([decided](harnesses.md#costs)). [The order of today](decisions.md#rules-that-change-less) (Q164 to Q168) starts with "most operations" and has `select` before `rewrite`, and says that the question comes again at this point.

- **a) (recommended)** 1. fewest cycles for the whole expression, 2. fewest additional registers, 3. fewest bytes, 4. fewest changed flags, 5. most operations, constants and symbols covered, 6. the order of the file. A `rewrite` costs as much as the best instructions for its result, so it needs no place of its own.
- b) The same, but "most operations" stays first. Then a large, expensive rule still wins over two cheap ones, which the decision wanted to avoid.

**Also: a value that is used several times.** Today a rule may cover its operation at each use, so it can be calculated more than once (`tree` in crates/emit/templates/InstructionSelector.cpp has no check for this).

- **c) (recommended)** Its cost counts as 0, because it may be in a register anyway. A rule may still cover it if that costs no more. Example: `x = b << 2` in `a + x` and `c + x`. Two instructions that shift and add cost as much as two additions, cover more, and make the shift unnecessary.
- d) Its full cost counts at every use. Then an expensive value, such as a product, can be calculated twice.

This is a rule of thumb and not always the best for a function. The first unit of phase C measures both on programs in `tests/c`.

**What waits:** the cost of whole expressions, from now on. Answer with two letters, such as "a, c".

### Q282. May choosing by the cost of whole expressions change the compiler between runs that are compared?

Comparing the cost of whole expressions (Q281) changes which rule the compiler takes, on all ISAs. So the size and speed of programs from selection runs before and after it cannot be compared.

- **a) (recommended)** No run waits for this change. If it is merged after a run, the programs of that run are compiled and measured again with the same rules, before anything is compared. This is already decided for mistakes in the compiler ([order of the work](decisions.md#order-of-the-work-and-long-tests)).
- b) The runs of [stage 3](next-steps.md#stages) wait for it.

**What waits:** the merge of this change.

### Q283. What do agents learn about the visible benchmark programs?

Decided: they see executed instructions and size for each program, and how often the benchmark uses each rule. `compile` never offers a program of the benchmark, "also not later, unless the designer decides it" (Q266). So nothing shows an agent, or the orchestrator that divides the areas, where the time goes.

- **a) (recommended)** The tool makes a table of the most executed patterns, with up to three operations: their share of the cycles, and in how many groups of programs they occur. No code and no names of programs. The number of groups helps against rules that fit only one program. Each instruction already has the number of its rule ([time of a trial](harnesses.md#time-of-a-trial)), so the simulator can count. The part that finds the operations around it is new, and not tried.
- b) Also the assembly of the most executed functions. It helps most, but invites rules for single programs, and changes Q266.
- c) Only the numbers for each program, as decided. Agents then guess from their own knowledge.

**What waits:** the table, and the first text of the prompts.

### Q284. Who sees results of the hidden half, and when?

Decided: the final report has the hidden programs, no agent reads the secret file, and git gets it after the last run. But step 6 is done only "when a run improves programs that the agents never saw", and the experiment compares its settings by them. Both need results before the last run. If somebody who develops the tool sees single programs and then changes the tool or a prompt, these programs are not hidden any more.

- **a) (recommended)** After a run that counts, a command measures the hidden half and shows only totals: the geometric mean of cycles and of size, for all, integer and floating-point groups. The designer opens the file for it. The names and the numbers of single programs come after the last run. Practice runs never use the hidden half.
- b) Nothing before the last run. Safest, but then step 6 and the experiment have no result until the end.
- c) Everything after each run that counts.

With a), "results always show every program" (decided) holds for the hidden half only after the last run.

**What waits:** the command that measures the hidden half.

### Q285. At which levels is a change measured?

Decided: the mean of new cost divided by old cost, over groups, and a change with a mean above 1 is refused. A change that only makes code smaller is allowed. The level is not decided. One change for the visible half at `-O2` and `-Os` takes an estimated 20 to 40 seconds on RV32IM, and more than 60 on toyflags (from the measurements for the list of the benchmark, 30 December 2026). The numbers are exact and have no noise.

- **a) (recommended)** Speed means the cycles at `-O2`. Size means the bytes at `-Os`. The other two numbers are always shown.
- b) Both levels count equally, for speed and for size. A change could then make `-O2` slower if `-Os` gets faster.
- c) As a), and a change that makes `-Os` slower overall is refused too. This is stricter, and refuses rules that help only at `-O2`.

**What waits:** measuring and accepting a change.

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

## Before the evaluation of runs is merged

### Q294. Is this form of the breakdown of a run right?

`vb breakdown RUN` turns the log of a run into the breakdown for `docs/runs/`. [What it evaluates](next-steps.md#what-to-evaluate) is decided, but not these points. All are built this way, except the second half of 5:

1. **It is a command of its own** that prints Markdown. Somebody reads it before it goes into git.
2. **Difficulty** is the number of instructions in the shortest known rule for an entry, also if this rule is only for some constants. The report says so.
3. **Quality against a hand-written rule** compares only the number of instructions, because the log has no costs. Costs can follow later.
4. **Cost of a kind of entry** is the tokens of all agents that had such entries. The log knows tokens only for each agent, and an agent has up to 10 entries. So the rows overlap, and the report says that too.
5. **Versions:** the log of each new run names the specification, Z3 and the hash of the tool that the search uses. The git commit, and whether files were changed, would be added, because that hash does not cover the harness and the prompts.
6. **Accepted rules for each million tokens** ([decided](decisions.md#refused-submissions-in-the-reports)) counts single rules and weighted tokens.
7. **Hidden programs:** a text of an agent that names any program or suite of the benchmark is left out, with its line in the log instead, because nobody may know which programs are hidden. Some names are normal words, such as `cover`, so harmless texts are left out too. How many that is in a large run is not known.

- **a) (recommended)** All as described. How the last run shows the hidden half and the unseen ISA is decided when that run is prepared.
- b) Something else for single points: name the number.

An example is the breakdown of the practice run, which is not in git. Claude can show it.

**What waits:** the merge of this command. The first full run does not wait for it.

The next one is Q295.
