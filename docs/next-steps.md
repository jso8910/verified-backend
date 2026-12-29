# Next steps

The deterministic parts are built and tested. What is missing is the part that gives the project its purpose: an LLM that writes the rules, and a prover that decides whether to use them. This page says what to build, in which order, and how to know that each step is done.

[Decisions](decisions.md) has what is already decided. Everything here that is not in that file is Claude's proposal, and open to change.

| Step | Result | Needs |
|---|---|---|
| [1. Operands that must differ](#1-operands-that-must-differ) | ARM can multiply | |
| [2. Prover](#2-prover) | Rules can be proved, and proved rules need no `--allow-unproved` | 1 |
| [3. Work list](#3-work-list) | The tool says exactly what the LLM still has to write | |
| [4. Selection harness](#4-selection-harness) | LLMs can submit selection rules, and nothing else | 2, 3 |
| [5. First experiments](#5-first-experiments) | A backend whose rules all come from an LLM, with measurements | 4 |
| [6. Optimization harness](#6-optimization-harness) | Faster code for each ISA: larger patterns and `combine` rules | 2, 5 |

## What exists already

- **The rule format** and its parser, in `crates/rules`. See [rule files](rules.md).
- **The meaning of every operation** in a rule, in `operation.rs`, as `isa-spec` expressions. The instructions have such expressions too, so both sides of a rule can go to Z3.
- **A random tester**, `vb check-rules`. It is a quick filter before a proof, and its error messages show the kind of counterexample that the LLM should see.
- **A list of missing operations**, `RuleSet::missing`.
- **Hand-written rules** for all eight ISAs, in [tests/unproved-rules](../tests/unproved-rules). They are the first test of the prover: it should prove them, or find mistakes in them.

## 1. Operands that must differ

Some instructions forbid the same register in two places. On the ARM7TDMI, `mul` must not have `Rd` = `Rm`, and `RdHi`, `RdLo` and `Rm` of `mull` must all differ (manual 4.7.1 and 4.8.1). `isa-spec` cannot say this yet, and accepts such instructions as valid.

The restriction belongs to the instruction, so it goes in the ISA specification and [not in the rules](decisions.md#rule-files-).

1. **`isa-spec`:** a condition that two fields differ, used by ARM's multiplications.
2. **Generator:** marks the result `@earlyclobber`. LLVM's register allocator then never gives it the register of an input. This is slightly stricter than ARM needs, and LLVM's ARM backend does the same. The generator sometimes reuses the register of an input for a result on purpose, and must not do that here.
3. **Rule check:** refuses a rule that forces two such operands into one register, for example by naming the same fixed register for both.
4. **Random tester and prover:** leave out assignments of registers that cannot happen.

**Done when** the ARM rules have `mul`, `mulhu` and `mulhs`, all ARM checks pass, and a test shows that a rule which forces equal registers is refused.

## 2. Prover

### What it must prove

For a `select` rule: take any registers that LLVM may choose, any values in them, any memory, and any constants and addresses to which the rule applies. If the pattern has a defined result, then running the instructions

- gives the pattern's value in `$dst`, or stores the same bytes, or branches in exactly the same cases and to the same label,
- changes nothing else, except registers and flags that the generator tells LLVM about,
- reads only memory that the pattern reads, because another address could be invalid or `volatile`, and
- consists of valid instructions, each with operands that fit.

For a `rewrite` rule: whenever the pattern has a defined result, every operation of the replacement has one too, and the values are equal. This needs no ISA.

### What needs care

| Subject | Why |
|---|---|
| Shared registers | `$a`, `$b` and `$dst` may be the same register or not. The rule must hold for every choice that LLVM can make. `registers.rs` already works out these choices for the tester. |
| Constants | They are unknown in the proof, limited by the rule's condition and by what the operands can hold. One proof then covers all of them. |
| Addresses of symbols | Unknown too. The proof uses the relocation's formula, so it also shows that `%hi` and `%lo` fit together. A value out of range is an error in the linker, not a wrong program. |
| Words near the code | The proof may assume that the word holds the value. `WordPlacement.cpp` is trusted to put it there. |
| Delay slots | The proof assumes a no-operation in them. The pass that fills them is trusted. |
| Fixed facts | Registers such as RISC-V's `x0` have a known value, and the stack pointer is aligned. The proof may use only facts that the ABI states. |
| Undefined results | Division by zero, shifts by 32 or more, and unaligned accesses. A rule may do anything there, but only if the *pattern* is undefined. |

### What the current code lacks

- `Z3EquivalenceManager` in `isa-spec` compares two programs with fixed encodings. A rule has unknown operands, and its left side is not a program. `crates/model/src/context.rs` already proves claims for all operand values, by treating an operand as a virtual register. The prover should share that code, not copy it.
- `Z3EquivalenceManager` stops after five seconds, whatever limit it is given. The prover needs a [longer limit](decisions.md#proof-timeouts-), so this must become an argument.
- **The random tester misses a kind of mistake.** It skips inputs for which the *replacement* has no defined result, although they are mistakes. It accepts `(shl $a $b)` to `(shl (shl $a 1) (sub $b 1))`, which is wrong for `$b` = 0. The tester should report this too.

### Answers and records

A proof has one of four answers, and only the first one lets a rule be used:

- **Proved.**
- **Wrong**, with a counterexample: registers, constants, memory, and what each side gave. The tool runs the counterexample in the evaluator first. If both sides agree there, the prover itself has a mistake, and that is an error.
- **Unknown**, because of a timeout. The [steps for timeouts](decisions.md#proof-timeouts-) come next.
- **Unsupported**, with the reason: the rule uses something that the prover cannot describe.

A rule that can never apply, because its condition is never true or no operand can hold its numbers, would be proved without saying anything. It is refused as an error.

The result is stored with a hash of everything that it depends on: the rule, the ISA specification, the ABI, the meanings of operations and the version of the prover. If one of them changes, the proof runs again. `vb generate` accepts only rules with a valid proof, and `--allow-unproved` stays for tests. Proved rules go in `rules/`, apart from the hand-written ones.

### How to test the prover

A prover that accepts a wrong rule is worse than none, so most tests use wrong rules:

- Change correct rules automatically: another instruction, swapped operands, a constant off by one, a missing or weaker condition, a wrong relocation, a needed register overwritten. Every change must be refused, or shown to be harmless by hand.
- One hand-written wrong rule for each row of the table above.
- For a toy ISA with few and narrow registers, try every input, and compare the answer with the prover's.
- The random tester must never find a mistake in a proved rule.

**Done when** every hand-written rule is proved, or listed with the reason why not, and the time for each proof is measured. The default timeout comes from these times.

### What stays trusted

A proof is about one rule, not about the backend. These parts are only tested:

- the ISA specification, the ABI and the meanings of operations
- `Rules.cpp`, which matches rules, and the Rust code that writes its tables. It also uses commuted operands, swapped and opposite comparisons, and offsets of 0, which no rule mentions. These few facts could be proved once for all ISAs.
- frames, calls, branches and all other templates
- LLVM itself, Z3 and the prover's own code

## 3. Work list

The LLM needs to know what to write, and the tool must know when it is finished.

An entry of the list is an operation, not an instruction of LLVM's IR. LLVM translates IR into operations such as `G_ADD`, which are the same for all backends. Each backend says which ones its CPU can do, and LLVM's legalizer rewrites the others until only those are left.

Today, `operation.rs` has one list for all ISAs. That is not enough (decided on 28 December 2026): OpenRISC can rotate, and Lanai can count ones and zeros, but rules cannot use these instructions directly. The list must depend on the ISA:

| Phase | Entries | Where they come from |
|---|---|---|
| 1. Core | 24: any constant, the address of a symbol, `copy`, 8 for arithmetic and shifts, 2 sign extensions, 5 loads, 3 stores and 3 branches | The same for every ISA. LLVM rewrites the others into these, so they must exist. |
| 2. More operations | Multiplication, division, comparisons, `select`, rotation, minimum, counting zeros and so on | A catalogue of all operations that LLVM can make, reduced to those that this ISA can do. |
| 3. Larger patterns, in the [optimization harness](#6-optimization-harness) | Several operations in one instruction, or a special case, such as adding a constant, a load with an offset, or a shift and an addition | Open. Depends on the ISA. |

**Finding out what an ISA can do needs no LLM** (decided on 28 December 2026). The specification says what each instruction does, and the catalogue what each operation means. The tool compares every form with every operation, for all values, and lists the matches. `crates/model` already finds jumps, calls and returns this way. An operation then becomes legal exactly if there is a proved rule for it, as it is for multiplication today. An LLM can still suggest an operation that takes two or three instructions, if that is better than what LLVM would write.

The same search can go further. The meaning of a single instruction, such as "add a register and a shifted register", is already a pattern of phase 3. So the tool can write many rules with one instruction by itself, and prove them like all others. What is left for the LLM is what needs several instructions. See [the search that runs first](#the-search-runs-first).

Not solved: an instruction that adds with a carry passes a flag from one operation to the next. Rules can pass flags only between their own instructions.

An entry can need several rules. The hand-written RV32IM rules use three for constants. It can also need a `rewrite` instead, if the ISA has no such instruction.

`RuleSet::missing` checks phase 1. It lacks:

- **All constants and offsets.** It tries many numbers, so it can miss one that no rule covers. Z3 can decide this for all of them.
- **What frames, spills and copies need.** For example, a copy must not need a third register. Today such a gap appears only when LLVM compiles a program.
- **Rules that are never used**, because another rule always wins or because LLVM never makes such a pattern. These are not wrong, but they are wasted work, and nothing reports them.
- **What is only slow.** An operation with a fallback, such as a multiplication that calls a library function, is optional. The list should show it if the ISA might do better.
- **A form that a program can read**, with the pattern that a rule needs for each entry.

**Done when** the tool finds, without help, that OpenRISC can rotate and that Lanai can count ones and zeros, and compiled programs use these instructions. Also, a set of rules without required entries compiles all test programs, and removing any needed rule from it adds an entry.

## 4. Selection harness

There are two harnesses, because the work is different (decided on 28 December 2026). This one makes a backend that works, with phases 1 and 2 of the [work list](#3-work-list). The [optimization harness](#6-optimization-harness) makes it faster.

### Structure

A swarm. Rust code starts one LLM process for each entry of the work list, several at once, and no LLM coordinates them. Entries that depend on each other go to the same worker, such as all loads.

None of the tools below has to be trusted, except the prover. A search with a mistake or a confused worker wastes time, but cannot make a wrong rule acceptable.

### Tools

These are all that a worker has: no shell, no files, no network, no direct access to a solver and no subagents.

| Tool | What it does |
|---|---|
| `work_list` | Shows what is missing, optionally only one phase. For one entry, also earlier attempts, counterexamples and the current rules for it. |
| `find_instructions` | Finds instructions by operation, operands, or registers and flags that they change, and shows their exact meaning. ARM has 1059 forms, too many for a prompt. |
| `check` | Compares a pattern or instructions with other instructions, without submitting. Can also run them on given values and show each step. |
| `submit_rule` | Runs all checks and the proof, then adds the rule. Can replace a rule of the LLM in one step. Can take [intermediate steps](#intermediate-steps). |
| `remove_rule` | Removes a rule that an LLM added |
| `search_sequence` | The superoptimizer. Searches for a cheaper sequence, or fills the gaps in one, such as "`LUI`, then `ADDI`: find the constants". |
| `compile` | Compiles sample programs with the current rules. Shows the assembly, the size, the number of executed instructions, and which rules were used. |
| `report_problem` | [Reports](#reports-from-agents) anything that gets in the way: the specification, the rule format, the harness itself, or a general complaint. Also gives up on an entry, with a reason. |

The first version can do without `search_sequence` and `compile`.

- The prompt has the [rule format](rules.md), with examples from another ISA.
- `check` is the prover, called without submitting. A second checker would drift away from the first.
- Every submission also analyses all rules together, for rules that hide one another or rewrite forever. The LLM cannot skip this.
- `search_sequence` uses the same [costs](#costs) of instructions as the optimization harness, then their size.
- Left out on purpose: a tool that finds the missing condition of a rule, because counterexamples usually show it, and one that suggests intermediate steps, because the LLM can do that.

### Reports from agents

Both harnesses have `report_problem` (decided on 28 December 2026). A report has one of these kinds:

| Kind | Examples |
|---|---|
| Specification | An instruction's meaning looks wrong |
| Rule format | It cannot express a rule that the agent needs |
| Harness | A tool fails, an error message is confusing, a feature is missing |
| General complaint | Not enough information, unclear instructions, or any idea for an improvement |
| Giving up | The agent cannot solve an entry, and says why |

- **The agent keeps working** after a report, except on an entry that it gives up.
- **A report changes nothing by itself**, neither the specification, nor the prover, nor a rule.
- The log links each report to the calls before it, so that people can see what happened.
- The prompts ask agents to report problems and complaints, even small ones.

**At the end of each run, the reports are grouped and summarized**: duplicates together, with how many agents reported each, and what could be improved. In the optimization harness the orchestrator does this, and its prompt says so. The selection harness has no orchestrator, so the agent that [runs it for the designer](#5-first-experiments) does it. All original reports stay in the log.

### Intermediate steps

Decided. If a proof times out, the LLM can split it. The tool proves each part, so a wrong split does no harm. There are two kinds:

- **A step in between.** Instead of "A equals C", prove "A equals B" and "B equals C".
- **Cases.** Prove the rule for constants below 0, then for the others. The tool also proves that the cases cover everything.

### Rules for the tool

- **Only the prover adds a rule.** No tool can skip it, and `--allow-unproved` is not available.
- **Errors must help.** They name the place in the rule. For a wrong rule they show the counterexample and the values after each instruction.
- **Text from outside is data.** Names and comments from an ISA specification must not be able to act as instructions to the LLM. The limits above hold even if they do.
- **Everything is logged:** each request, answer and proof, with the model and its version, tokens and time. A run can be stopped and continued.
- **A [budget](#budget-rate-limits-and-context) in tokens.** When it is used up, the tool stops and says what is missing.
- **Nothing is hidden.** The final report lists what is proved, unknown, given up and handled by a fallback, and all [reports from agents](#reports-from-agents).

### Time of a trial

Measured on 28 December 2026, on a computer with 16 threads that was also running something else. One rule changed, 6 jobs, release build of LLVM with shared libraries.

| Part | RV32IM | ARM |
|---|---|---|
| Generate the target | 0.2 s | 12 s, almost all to derive the model |
| Rebuild, if only the rule table changes | 2.5 s | 2.4 s |
| Rebuild, if the rule needs a new pseudo-instruction | 14 s | 14 s |
| Compile Embench at two levels, from C | 6 s | |
| The same, from saved LLVM bitcode | 2.3 s | |
| Compile and run Embench, in the simulator and QEMU | 17 s | |

- A rebuild with a pseudo-instruction takes about 70 s of processor time. In the hand-written rules, 6 of 65 need one on RV32IM, and 40 of 82 on ARM, where comparisons pass a value in flags.
- The model of an ISA does not depend on the rules, so a server derives it once.
- Clang's own output does not depend on the rules either. A trial needs only `llc`, on saved bitcode.

**`llc` reads the rules from a file for trials** (decided on 28 December 2026). One build then serves all workers at once, which matters more than the seconds. It should cost little speed, because the fixed C++ code already searches a table of rules at run time, and only reading the file is new. Proposal: the final backend keeps compiled tables, and a test compares the output of both.

Pseudo-instructions need a change first. LLVM needs a description of each one, with its operands and the flags that it changes, and TableGen compiles these into LLVM. Today every such rule has a pseudo-instruction of its own, but most have the same description: ARM's 40 have 4 different ones, and RV32IM's 6 have one. So proposal: one pseudo-instruction for each description, with the number of the rule as an operand. The tool computes a rule's description from its pattern and the ISA specification: results, inputs with the registers that each allows, constants, changed flags, and which registers must be equal or different. If LLVM was built with the same description, the rule uses that pseudo-instruction. Otherwise the tool adds one and builds LLVM again. The size of a pseudo-instruction then comes from the rule, not from LLVM's table.

A rule with several instructions needs no pseudo-instruction, unless they pass a value in flags or a fixed register. The code makes a new virtual register for each value in between.

### Connection to the LLM

Each harness has an MCP server of its own, and the command that starts it names which (decided on 28 December 2026), for example `vb mcp selection` or `vb mcp optimization`. Tools that both have share their code. Claude Code runs without any others. Tested with version 2.1.358 and a dummy server: the model then had only the server's tool.

```sh
claude -p "PROMPT" --mcp-config vb.json --strict-mcp-config \
  --tools "" --allowedTools "mcp__vb__*" --permission-mode dontAsk \
  --setting-sources "" --disable-slash-commands --system-prompt "..." \
  --autocompact 150000 --output-format stream-json --verbose
```

- These options limit what the LLM can reach. They do not make a rule correct, so the server refuses unproved rules, whoever calls it.
- They do not limit the server itself. Its tools must not accept paths of files.
- By default, Claude Code stops a call after 30 minutes without an answer or a progress message, according to its documentation. The server must report progress during long proofs.

Open: whether our own loop that calls an LLM's API should replace this for measurements. It gives full control of budget and logs, but is more code and paid API use. Both would use the same tools, which have one implementation without any LLM in it. A script that submits the hand-written rules can then test them at no cost.

### Prompts

The instructions for the agents are text files in `prompts/`, so that people can read and change them without reading Rust (decided on 28 December 2026):

| File | For | Step |
|---|---|---|
| `prompts/selection/agent.md` | An agent of the selection harness | 4 |
| `prompts/optimization/orchestrator.md` | The orchestrator | 6 |
| `prompts/optimization/agent.md` | A subagent of the optimization harness | 6 |

No instructions for an LLM are anywhere else, except the descriptions of the tools, which the MCP server sends. Proposal: `vb prompt` prints everything that an agent gets for a given ISA and entry, with these descriptions, and each run logs it.

### Tests with an LLM

**No full run while building the harnesses** (decided on 28 December 2026). An agent starts one only when the designer tells it to. Two kinds of tests replace them:

- **Without an LLM**, in `cargo test`: a scripted client plays the agent, with good, wrong and malformed submissions. It costs nothing and always gives the same result, so it covers most of the harness.
- **With a real LLM**, few and small, as Rust tests marked `#[ignore]`. They use a cheap model, `toymin`, one or two entries, and a small fixed budget. They check the harness and not how good the LLM is: that the agent has only our tools and can use them, that only proved rules are added, that the budget stops it, and that a stopped run continues.

### Budget, rate limits and context

These hold for both harnesses. The program that starts the agents, the runner, does this work, not an LLM. Facts about Claude Code are for version 2.1.358, from its documentation or from a test with a dummy server where noted.

**The budget is a number of tokens** (decided on 28 December 2026). Claude Code has no such limit, only one in dollars, so the runner counts.

- The final `result` message has the exact numbers in `modelUsage`, including subagents (tested). Messages during a run have usage too, but their output tokens are incomplete, and a message can appear twice (tested). So the count during a run is an estimate, and the runner corrects it at the end.
- The tokens are weighted (decided on 28 December 2026). With each call, the model reads the whole conversation again from a cache, at about a tenth of the price of new input. Output costs several times as much as input. A plain sum would mostly count cache reads. The weights are settings, and the log has all four numbers.

**A rate limit only pauses a run** (decided on 28 December 2026). The runner saves its state, waits until the limit resets, and continues every agent.

- Claude Code can wait by itself with `CLAUDE_CODE_RETRY_WATCHDOG=1`, according to its documentation. Not tested yet.
- As a second line, the runner continues a stopped agent with `--resume` and its session, and gives all options again, because Claude Code does not save them. `rate_limit_event` messages contain the time of the reset (tested).
- Sessions must therefore be saved, so `--no-session-persistence` must not be used.
- Waiting does not count as time or tokens. Proofs and benchmarks that are already running continue.

**Compaction** (decided on 28 December 2026). When a conversation gets long, Claude Code replaces it by a summary. For models with a context of 1 million tokens, it does so at about 367,000 by default, according to its documentation. That is probably too late here, although nothing was measured yet:

- Every call reads the whole conversation again. These agents make many short calls, so a long conversation uses up the budget even from the cache.
- Little is lost. The rules, results, counterexamples and notes are on the server, and an agent can ask for them again.

So the agents start with `--autocompact 150000`. The minimum is 100,000. For subagents, the definition in `--agents` has a setting of its own, `autoCompactWindow`, according to the documentation. A test then compares 100,000, 150,000, 250,000 and the default with the same token budget, and the best one stays. The instructions tell agents to write notes after each experiment, because they do not know when compaction comes.

### The search runs first

Decided on 28 December 2026. Before an LLM starts, the tool searches for selection rules itself, with a short time limit for each entry. It tries all instructions, then short sequences, and proves the ones that do the same as the operation. For larger patterns, it goes the other way: it reads the meaning of each instruction as a pattern. The LLM gets the results, and whatever the search could not solve.

Drescher and Engelke already [synthesize GlobalISel rules](attribution.md) with a solver and without an LLM. So the search is also the baseline that shows what the LLM adds.

**Done when** the scripted client completes a toy ISA, and tests show that wrong, unproved and malformed submissions never reach the rules, also after a stop and restart. A run that reaches a rate limit continues without help, and one that reaches its budget stops.

## 5. First experiments

These are full runs. The agent that develops the tool runs them, but only when the designer tells it to (decided on 28 December 2026). When everything is ready, it says so, proposes the runs with a token budget for each, and waits. It runs them itself so that it sees all output. Afterwards it analyses the results, the logs and the [reports from agents](#reports-from-agents), and summarizes them for the designer.

1. **`toymin`**, the smallest ISA. This tests the harness more than the LLM.
2. **The other toy ISAs.** They were invented for this project, so no LLM can remember a backend for them. The hand-written rules are public, though, and later models could have seen them.
3. **RV32IM, OpenRISC, Lanai and ARM.** Compare with the hand-written rules, and RV32IM also with LLVM's own backend.
4. **An ISA that nobody used while building the tool.** This is the real test of the goal. Choose it early, and do not look at its results while changing the tool.

The LLM must not see the hand-written rules of the ISA that it works on.

Measure for each run: how much of the work list is proved, unknown or missing, the number of attempts for each rule, tokens, cost and time, whether all program tests pass, and the size and speed of Embench. Repeat runs, because an LLM's answers vary. The comparison is what [the search](#the-search-runs-first) finds without an LLM. It shows what the LLM adds.

To add an ISA today, someone has to write its specification in Rust, and add it to `targets()` in `crates/cli/src/lib.rs`. Whether an LLM may also draft the specification is a separate question. No proof could check it, because every proof starts from it.

## 6. Optimization harness

This harness writes two kinds of rules (decided on 28 December 2026). They differ in their right side:

| | Left side | Right side | Example |
|---|---|---|---|
| `select`, for larger patterns | Operations | **Instructions** | `a + (b << 2)` to one ARM `ADD` with a shift |
| `combine` | Operations | **Operations** | `x * 5` to `x + (x << 2)` |

Combining runs before selection. A larger pattern cannot be a `combine` rule, because no operation means "add and shift", only an instruction does. The two help each other: on ARM, both examples together turn `x * 5` into one instruction. So an agent can submit both kinds together, and they are measured together.

[Decisions](decisions.md#combining-) has more on `combine` rules.

### Structure

An orchestrator and subagents, both LLMs (decided on 28 December 2026). There is no list to work through, so somebody has to decide where to look. The orchestrator gives each subagent an area, such as multiplications by constants or address calculations, and decides when to stop. Several agents always work on larger patterns, above all on those that need several instructions, which the search does not find.

Submitting and accepting are separate (decided on 28 December 2026):

1. A subagent submits a change: one or more rules to add, replace or remove together, and the name of the [note](#notes) that explains the idea. It gets a number.
2. The prover checks the rules, and the tool compares the [costs](#costs) of both sides.
3. The tool compiles and runs many programs with and without the change, and reports executed instructions and size for each program. No LLM can forget this, and it costs no tokens.
4. The subagent submits other versions, then accepts the best one by its number. Only this changes the rules.

It can accept only one submission, so what it accepts is always exactly what was measured. Rules that belong together go in one submission.

Subagents do not start subagents (decided on 28 December 2026). If an area is too large, a subagent tells the orchestrator, which divides it. Then one agent knows all areas, and the budget has one owner.

**Several rounds** (decided on 28 December 2026). When all agents of a round are finished, new ones start, with new areas. They know the rules that exist, but neither [notes](#notes) nor experiments of earlier rounds, so they look at the rules with fresh eyes. It ends after a number of rounds that can be set, when the [budget](#budget-rate-limits-and-context) is used up, or when a round improves the programs by less than a limit. Several agents in the same area at once are possible as a setting, but they get in each other's way, and all start from the same rules. A later round starts from better ones.

New agents will repeat old attempts. The server remembers every proof and measurement. If the rules and their basis are the same, it answers at once, which reveals nothing that the agent did not think of itself.

**The orchestrator does not pass on experiments.** Its instructions say that it must not tell one subagent about the experiments of another. Ideas then stay independent, and the message board is the only way to share them. Nothing can enforce this, so its messages are logged and checked. For the same reason, the server's answers do not mention what other agents tried. The orchestrator itself needs the notes to divide areas, to see which are worth more work, to notice two agents with the same idea, and to write the final report. That includes a summary of the [reports from agents](#reports-from-agents). Accepted rules are visible to everybody, because all measurements start from them.

### Notes

Each subagent can write notes about its experiments. The server stores them by name, not by path, so they outlast the subagent's context and a restart. There are two kinds (decided on 28 December 2026):

- **Running notes**, one or more: what the subagent tried, found and plans.
- **One note for each submitted idea.** It explains the idea: why it should work, when it helps, and what is known to go wrong. A submission names this note, and is refused without it. Several versions of the same idea can share one.

| Who | Reads |
|---|---|
| The subagent | Its own notes |
| The orchestrator | All notes |
| An agent that takes over an area in the same round | All notes about the area |
| An agent of a later round | No notes, except the note of an idea that is handed to it |

An idea is handed over if its rule waited because of its [cost](#costs), became worthwhile, and its author is gone. The agent that now has the area gets the submission with its results and its note. So the note must make sense alone, and should not describe other experiments, which the new agent is not supposed to know.

Proposal: the server keeps a copy of the note as it was when the idea was submitted, so that it always fits the rules that were measured.

### Costs

A `combine` rule must make the program cheaper (decided on 28 December 2026):

- **The cost of an expression** is that of the cheapest instructions with which the current selection rules can write all of it, not the sum of its operations.
- **Instructions have different costs.** A multiplication, load or store can cost more than an addition. The ISA specification gives the costs, and an instruction without one costs 1.

So the answer depends on the selection rules, and changes with them. A proof does not, so it is never repeated for this reason:

- **A proved rule that costs too much is kept, not thrown away.** It waits.
- **When selection rules change,** the server computes the costs of all `combine` rules again. If a waiting rule became good, the orchestrator and its author hear about it, and it can be measured and accepted. If the author is gone, the agent that now has the area gets the idea with its [note](#notes). If an accepted rule is no longer cheaper, the server switches it off and says so. That happens too when nothing is removed, because a new selection rule can make the left side cheaper.
- **Agents must not guess.** Their instructions say: submit every rule that could be cheaper with some set of selection rules, even if it is not with the current ones. Only then does the server know it. Agents use their own idea of costs only to choose what to try.

**This no longer guarantees that combining ends.** Take an ISA where a shift costs 2, an addition 1, and an instruction that shifts and adds 1. Both rules make their left side cheaper:

| Rule | Cost |
|---|---|
| A: `b << 1` to `b + b` | 2 to 1 |
| B: `a + (b + b)` to `a + (b << 1)` | 2 to 1, with the shift-and-add instruction |

In `a + (b << 1)`, A applies to the part in parentheses, then B turns it back, then A applies again, without end. A looks only at the shift, and does not see that it breaks a larger pattern.

So before the compiler applies a rule of the LLM, it compares the cost of the whole expression around it, not only of the part that changes (decided on 28 December 2026). Here A would raise the cost from 1 to 2, so it is not applied. Each step then makes the program cheaper again, so the LLM's rules must end. LLVM's own rules do not follow our costs, so a limit on the number of steps stays as a safety net, and our tests fail if it is reached.

This is in our own fixed C++ templates, which are the same for every ISA, not in LLVM's code. Our pass that applies `combine` rules is not built yet, so it can have this from the start. `llvm/fixed.patch` does not change, and LLVM's own combining rules run as before, without this comparison.

**The backend must choose by cost too** (decided on 28 December 2026). If several selection rules fit, `Rules.cpp` takes the one that covers most operations. That is only how the code was first written, before instructions had costs. Nothing in LLVM requires it. It is a good guess if all instructions cost the same, because fewer instructions are then cheaper. If the shift-and-add instruction cost 3, it would still use it, although a shift and an addition for 1 each are cheaper. The computed cost would then be 2, and the program would pay 3. So the backend has to find the cheapest way to write the whole expression, with the same code that computes the costs. That is a well-known method for one expression. It is not always the best for a whole function, because a value that is used several times belongs to several expressions.

**Why not decide this once, when a rule is added?** That works for one case: a larger pattern that costs more than smaller rules which cover the same operations is never useful. The server finds such rules and lets them wait. But a rule can be better alone and worse in some places. Take the same costs, and also an instruction that adds three registers for 1:

| Expression | With the three-register addition | Without |
|---|---|---|
| `x + (y + z)` | **1** | 2, two additions |
| `x + (y + (z << 2))` | 3, with a separate shift | **2**, a shift-and-add and an addition |

So the rule must exist, and only the program shows whether to use it.

LLVM's targets mostly solve this by hand. Selection prefers larger patterns, and authors correct the order with `AddedComplexity`. Combining rules ask functions of the target such as `isDesirableToCommuteWithShift`. Some targets also have a later pass, `MachineCombiner`, that compares the time of instruction sequences.

Another difficulty: the cost must be lower for all constants that the rule allows, but which selection rules apply also depends on the constants. The tool has to divide the constants into cases.

### Working at the same time

Two problems need different solutions.

**Two agents change the same rule.** The server always prevents this, without any messages. Each submission remembers the version of the rules that it was measured with. If a rule that it replaces or removes has changed since, accepting fails and shows the new version. If only other rules have changed, the benchmark runs again first.

**Agents repeat work or miss ideas of others.** Both of these are built, as options (decided on 28 December 2026):

- **Areas**, the default. Each agent may change only the rules of its own area. The orchestrator gives out the areas, and moves a rule to another agent if needed. This is simple and uses the fewest tokens, but an idea that crosses a border needs somebody else.
- **Message board.** Agents post what they try and find, and read what others posted. This allows the most exchange, and uses the most tokens.

A third option, that agents hear about conflicts and send each other messages, is not planned.

### Experiment: areas or a message board

Which one finds better rules is a question of its own, and worth a section if this project becomes a paper or an article. It is not clear in advance: a board spreads good ideas, but all agents may follow the first one, and separate agents may find more different ones.

- **Compare** four settings: areas, board, both, and neither. Same ISA, model, prompts and budget in tokens.
- **Rounds** are a second question: one long round, or several short ones with the same total budget.
- **Repeat** each one several times, because results vary, and on more than one ISA.
- **Measure** executed instructions and size of programs that the agents never saw, the tokens used, how many different rules were accepted, how many submissions repeated an earlier one, and how often accepting failed because a rule had changed.
- **Decide** the settings, programs and measurements before the first run, and report all runs.

### Tools

Those of the selection harness, with these differences:

- `work_list` shows accepted rules, and the subagent's own area and results.
- `submit_change` replaces `submit_rule` and `remove_rule`, so that removing a rule is measured too.
- `list_rules` shows the rules in the agent's area, with their costs and how often the benchmark uses them. It can also show the other rules, which the agent cannot change.
- `accept` applies one submission to the rules, by its number.
- `write_notes` and `read_notes` keep [notes](#notes) about experiments and ideas.
- `ask_orchestrator` asks for a smaller area.
- `post` and `read_board` exist only with the message board.

Claude Code can do this with `--tools "Agent"` and a definition of the subagent in `--agents` that lists only the tools of our server. Tested with a dummy server: the subagent had only its tool.

### What needs care

- **Rules influence each other**, also in different areas. So the comparison is always with all rules accepted so far.
- **Rules can fit the benchmark too well.** Some programs stay hidden from the LLMs, and are used only for the final result.
- **Executed instructions are not time.** The simulator counts them exactly, so there is no noise. The benchmark should use the same costs of instructions as above.
- **Endless loops between a rule of the LLM and one of LLVM's** (open). LLVM's rules do not follow our costs. Proposal: the same limit as in [Costs](#costs). Reaching it stops combining, which is safe.
- **Cost of a call to a library function** (open). Proposal: the ISA specification may give it. Otherwise it is a fixed high number, so that avoiding the call is always better.

**Done when** a run on RV32IM and one on ARM improve programs that the agents never saw, compared with the result of the selection harness, and all program tests still pass. Tests show that a proved rule waits or is switched off when costs change, that two agents cannot overwrite each other's rules, and that the two example rules in [Costs](#costs) do not loop.

## Smaller improvements

These do not block anything above, except that step 1 needs the first:

- The generator writes invalid TableGen if a rule has two results or temporary values that need `@earlyclobber`. TableGen refuses the space after the comma. No hand-written rule needs this yet.
- Every function sets up a frame pointer, although most do not need one.
- `loops_goto` at `-Os` became slower with the combiner on `toyshort` and `toyflags`, for unknown reasons.
- Loads could be part of larger patterns, for ISAs with arithmetic on memory.
- A model of the CPU's timing, inline assembly and debug information.
