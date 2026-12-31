# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Before the hidden half is drawn

From a check of 30 December 2026: is the benchmark representative? **Partly.** The 61 programs in 36 groups are good for small loops, such as ciphers, checksums, sound and sorting. They do not look like whole embedded applications, with callbacks, protocols, text and files. **The draw waits for Q295 and Q296,** because the pairs depend on the programs and their lengths. The first full run waits for the draw.

The numbers come from RV32IM at `-O2`, measured with the ELF files of the last measurement. The check compiled the proposed programs for RV32IM and read their licenses. **It ran none of them.** The coordinator has not repeated the measurements.

### Q295. Which programs join the benchmark?

The largest gaps: only one of 61 programs calls functions through pointers. The paper about [BenchIoT](https://nebelwelt.net/files/19DSN.pdf) says that this is missing in benchmarks for microcontrollers. There is no network, no file system, hardly any text, no public-key cryptography of real size, and little 16-bit and fixed-point arithmetic.

Ten programs, each a group of its own, in five pairs. The number of repetitions gives both programs of a pair about the same length, so that one becomes visible and one hidden. That is a new detail of [the method](decisions.md#test-programs), and belongs to this question.

| Pair | Programs | Closes |
|---|---|---|
| 1 | [littlefs](https://github.com/littlefs-project/littlefs), a file system in memory, and [lwIP](https://github.com/lwip-tcpip/lwip), TCP and UDP to itself | callbacks, files, network |
| 2 | [jsmn](https://github.com/zserge/jsmn), reads JSON, and [printf](https://github.com/mpaland/printf), formats text | text |
| 3 | [heatshrink](https://github.com/atomicobject/heatshrink), compression, and [libcanard](https://github.com/OpenCyphal/libcanard), messages on a CAN bus | 16-bit values, protocols |
| 4 | [micro-ecc 1.1](https://github.com/kmackay/micro-ecc), signatures, and [Monocypher](https://github.com/LoupVaillant/Monocypher), a modern cipher | cryptography |
| 5 | [CMSIS-NN](https://github.com/ARM-software/CMSIS-NN), a neural network, and [CMSIS-DSP](https://github.com/ARM-software/CMSIS-DSP), filters | 8-bit and fixed-point arithmetic |

Licenses: BSD, MIT, ISC and Apache 2.0.

- **a) (recommended)** All ten. Then there are 46 groups, and floating point falls from 22% to 17% of them.
- b) Only the pairs 1, 2 and 4, for the largest gaps.
- c) None. Then every report says that the benchmark has only small loops, and that its numbers say nothing about whole applications.

**What waits:** the draw. With a) or b), each program first needs a test on all eight ISAs and a measured length.

### Q296. Should our `memcpy`, `memset` and `memmove` copy words?

Today they copy single bytes (`tests/c/runtime.c`). They take 10% or more of the time in about 14 programs, and 57% in `tarfind`. So a rule that only makes this byte loop faster could look very good, although a program with a real library has no such loop. [picolibc](https://github.com/picolibc/picolibc/blob/main/libc/string/memcpy.c), a library for embedded systems, copies four words at a time, unless it is compiled for size.

- **a) (recommended)** Yes, in C, when both addresses are aligned. All lengths are measured again, together with those of the new programs.
- b) No. Nothing must be measured again.

**What waits:** the draw, because the lengths change.

## Before `combine` rules are built

[Q280](decisions.md#harnesses-for-the-llm) lets the work on `combine` rules start beside phase B. A `combine` rule replaces operations by cheaper ones before selection, such as `x * 5` by `(x << 2) + x`. A planner prepared the first part, the rule format and the prover, and read the code for these four questions. **This part waits for Q298,** and its last steps for Q299 to Q301.

### Q298. How is a `combine` rule written, and what happens to it until the compiler can apply it?

[The notation](decisions.md#combining-) is still marked as Claude's proposal.

- **a) (recommended)** As proposed: a third kind in the same rule file, written like a `rewrite`, with its proof in the same file of proofs. No two rules of a file have the same name.

  ```
  combine mul5
    (mul $a 5)
    (add (shl $a 2) $a)
  ```

  Until the compiler has the pass that applies them, `vb check-rules` and `vb prove` accept such rules, and `vb generate` and the selection harness refuse them with an error that names the rule. So nobody can think that a rule already has an effect.
- b) A file of its own for `combine` rules. Then a change of an agent that contains both kinds needs two files.

**What waits:** the whole part.

### Q299. Which operations may a `combine` rule have?

| Part | Recommended | Why |
|---|---|---|
| Calculations, comparisons, `select` | Both sides | The purpose of these rules |
| Load or store | In the pattern only as the outermost operation. The replacement has the same single access. | A proof knows one state of the memory. If a load is deeper inside, a store of the program can stand between the two. |
| Branch | Outermost on both sides | For example `a - b != 0` to `a != b` |
| `sp` and other fixed registers | Refused | Addresses on the stack get their `sp` only during selection, after this pass |
| Symbols, such as `@s` | Refused | A rule cannot calculate with one, so there is little to gain |
| `copy`, and `value` in the pattern | Refused | LLVM has no operation for `copy`, and `value` would match every constant |

- **a) (recommended)** The table. Each refusal is a clear error, and can be allowed later.
- b) Only calculations, comparisons and `select`. Simpler, but no better addresses, stored values or branches.
- c) Everything that a `rewrite` may have. Then some rules are proved and never used, and loads inside patterns need a check in the compiler that nothing changes the memory in between.

**What waits:** the check of the rules.

### Q300. What does a proof assume about an undefined operand?

This decides whether a proved rule can give a wrong program. Decided is that `combine` rules get [the same guarantees as `rewrite`](decisions.md#one-value-one-calculation): a value that is used twice is calculated once, and the values of a pattern with a `select` are calculated first. For a `rewrite`, the compiler puts the value into a register. That does not work here, because rules of LLVM still run on the result. For LLVM, two uses of an undefined value may differ then.

An example is `select(c, a, b)` to `b ^ ((a ^ b) & -c)`. Both sides are equal for all numbers. But if `a` is undefined and not chosen, the left side is `b`, and the right side is undefined for LLVM. Whether a rule of LLVM really makes a wrong program of this is not checked.

- **a) (recommended)** The proof stays that of a `rewrite`: each operand is one number. The pass in the compiler makes this true with LLVM's operation `G_FREEZE`, on each value that is not constant and that the replacement uses twice, or once if the pattern has a `select`. This is trusted and tested, as for `rewrite`. The additional copies are measured with the pass.
- b) The proof treats each operand as possibly undefined. Then rules like the example are refused, which is a loss for ISAs without a conditional move. And a value that is used twice still needs the `freeze`.
- c) Both. The safest, with the loss of b).

**What waits:** what the documents may say about a proof of such a rule, and the pass in the compiler.

### Q301. Do `combine` rules get whole numbers by themselves?

If a proof with bits has no answer in time, a `rewrite` is [tried again with whole numbers](prover.md#bits-first-then-whole-numbers), and a `select` is not. In a first trial with 5 seconds, `(a << c) + (a << d)` to `a * (2^c + 2^d)`, for all `c` and `d`, had no answer.

- **a) (recommended)** Yes, as for `rewrite`. A rule can then take twice the limit.
- b) No, only if an agent asks for them.

**What waits:** a small step of this part.

## Before the first full run of the optimization harness

### Q297. How much do the floating-point groups count?

Eight of the 36 groups use floating point, and they mostly run the same few library functions. Today each group counts once, and the means of integer and floating-point groups are also shown separately.

- **a) (recommended)** It stays like this. The integer mean is named first in every report.
- b) The eight count together as two groups. The number two would be a guess without a source.

**What waits:** nothing now.

---

All of the following are about phase C, [the optimization harness](next-steps.md#6-optimization-harness). They are from 30 December 2026. No work of phase B waits for them.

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

The next one is Q302.
