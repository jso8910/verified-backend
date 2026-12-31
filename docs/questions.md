# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## The protected test of the unseen ISA: Q480

**Q480: Who may change the test `crates/cli/tests/unseen.rs`?** **Waits:** all parts of the optimization harness, also the four that otherwise only wait for Q405. The answer must come from the designer directly, because it is about the unseen ISA.

The test fails on all of these branches. Main passes it. The first commit that fails is `98b97d9d`; the one before it does not fail at this place. With it, the compiled library of a set of rules, `rules.so`, gets a folder of its own for each set, because two sets can be in use at the same time. So the test probably still looks for the file at the old place. **It may be more than one place:** the same commit (`5c8dcf62`) stops at line 314 of the test on this computer, with "No such file or directory", and at line 888 on the server, where main passes too. That the library is the cause is a guess: nobody has looked, because agents that work on the tool must not open this file. An agent that did nothing else read it on 31 December and answered that it says nothing about the ISA beyond its name ([log of exceptions](decisions.md#log-of-exceptions)).

- **(a, recommended)** A fresh agent that does nothing else in this project opens only this file. It changes only the places where the test looks for this library, and runs the test here and on the server. If the cause is something else, or if it must change what the test checks, it changes nothing and says only that. It names no details.
- **(b)** The tool also keeps the library at the old place. Then nobody opens the test, but the code gets a second copy that only a test needs, and it would be wrong as soon as two sets of rules are in use.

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

## Prompts of the optimization harness: Q405

**Q405: Are the texts for the optimization harness OK, with these new details?** **Waits:** merging them ([#122](https://github.com/jso8910/verified-backend/pull/122)) and C6 part 2 (point 14), part 3 (point 15) and part 4 (point 16), and later the round of questions with Haiku before the practice run. The work on the next parts goes on. The texts are in `prompts/optimization` there, and `vb prompt optimization or1k` on that branch prints them as an LLM gets them. Most of them only say what is decided. The details below are not decided yet, and the drafts contain the recommended ones, except where it says otherwise.

1. **Two agents have the same idea.** The orchestrator gives it to the one whose area it fits better, or else to the one that asked first. *Other way:* both may try it, and the measurement decides. That costs more, but two versions of one idea can differ.
2. **What decides whether a new rule is in scope:** it fits the description of the agent's area, and is not clearly another agent's work. The orchestrator never judges whether an idea is good.
3. **When an agent ends:** when it has no idea left that is likely to help. *Other way:* it goes on until its limit, which uses the whole budget, but probably for weaker ideas.
4. **"Do not try small variations without a reason."** This saves tokens and measurements. It could also stop a trial that would have helped.
5. **Agents hear where the search is weak:** patterns with several operations, and rules with several instructions.
6. **The orchestrator hears the normal limit of an area in tokens,** because it may give an agent less. It also hears that agents don't know their limits, and that it must not mention them.
7. **Not in the drafts yet: the orchestrator also gets `report_problem` and `find_instructions`.** Then it can say what does not work, and see what the CPU can do before it divides the areas. *Other way:* neither, which makes each of its calls a little shorter.
8. **Not in the drafts yet: `accept` gets a field for the reason** that an agent must give if a single program gets clearly slower. The reason is decided, but no tool has a place for it. *Other way:* the reason goes into the agent's note.

A review of the texts on 31 December found five more. The first four are being corrected in the drafts as described here:

9. **Shortly before its limit, an agent accepts the best submission for each of its ideas,** and first waits for those that are still being measured. The decision says "its best submission", only one. An agent with good results for two ideas would then lose one of them. *Other way:* only one, as the decision says now.
10. **What agents hear about the search fits the rules that the run starts with.** The texts say that rules for single operations are "probably good already", because a search found them. That is wrong for the practice run: its 44 rules come from Haiku without the search. With such rules, agents hear that they should also look at single operations. *Other way:* the same text for both, but then agents leave out rules that are easy to improve.
11. **An agent may improve a rule after it was accepted,** by submitting a replacement. The first draft said that it accepts only one version for each idea. *Other way:* only one, which costs fewer measurements.
12. **As long as costs are not compared, a rule outside of the agent's area is refused,** also if the agent needs it to make its own rule worthwhile. It can ask the orchestrator. *Other way:* allowed if the submission also has a rule inside of the area. But then agents could add any rule anywhere.
13. **Smaller sentences,** which are easy to change: how the orchestrator answers an agent that disagrees with a refusal, when it ends a round or the run, how large an area is, the order of the final report, and what a last note contains. The coordinator will show the complete final texts before the first run, as decided.

14. **The descriptions and answers of the tools** (added on 31 December at 4:36). They are on another branch, with the state of an optimization (C6 part 2), so merging that waits too: [descriptions](https://github.com/jso8910/verified-backend/blob/55a93cb1/prompts/optimization/tools.md) and [answers](https://github.com/jso8910/verified-backend/blob/55a93cb1/prompts/optimization/answers.md). They follow what is decided. Two examples: "Use it only if a submission was refused as outside of your area although it belongs to your idea, once for each idea, or if your area is too large for one agent." (`ask_orchestrator`), and "the rule `NAME` has changed. It has the number 7 now:" with the new text (after `submit_change` with an old number). No run can use them yet.

15. **What agents read about a measurement** (added on 31 December at 5:20), from C6 part 3: the parts from "news measured" to "all groups" in the [answers](https://github.com/jso8910/verified-backend/blob/faad6e8d/prompts/optimization/answers.md), and `submit` and `work_list` in the [descriptions](https://github.com/jso8910/verified-backend/blob/faad6e8d/prompts/optimization/tools.md). Example: "`totals` and `groups` have geometric means of new divided by old, so below 1 is better. The cycles at -O2 and the bytes at -Os count most." New at 6:07: if a measurement stops because of a problem of the tool, `work_list` still names each visible program that had a wrong result until then, in a field `failed`. The agent can then correct its rules at once. *Other way:* only the log and the report name it.

16. **What agents read about `accept`** (added on 31 December at 6:18), from C6 part 4: `accept` in the [descriptions](https://github.com/jso8910/verified-backend/blob/fb8aefbc/prompts/optimization/tools.md), and the parts from "accepted already" to "accept not better" in the [answers](https://github.com/jso8910/verified-backend/blob/fb8aefbc/prompts/optimization/answers.md). Example: "New rules need an improvement: fewer cycles at -O2, or fewer bytes at -Os with the same cycles. This is not accepted". They follow Q387 to Q401, and Q435 to Q439 as recommended.

- **(a, recommended)** All 16 as described.
- **(b)** Name the numbers that should be different, or change the texts directly.

## Continuing with a lower limit: Q406

**Q406: If an optimization run continues with a lower limit for each area, what holds for areas that were already started?** **Waits:** piece 3 of the orchestrator (C8), probably from the morning of 31 December. The reviewer of [the first piece](harnesses.md#optimization-harness) found that nothing decides this. The coordinator checked it in the code of both harnesses.

- **(a, recommended)** They keep the limit that they got, which is in the log. Only new areas get the new one. So no agent loses its limit in the middle of an experiment. The budget of the whole run still holds for everything. It is built like this now.
- **(b)** The lower limit holds for all areas at once. The harness for selection does this today. It saves tokens sooner, but can end an agent that has a result waiting.
- **(c)** The run refuses to continue with another limit. This is simplest to explain, but a wrong setting then needs a new run.

## Three details of the budget: Q407, Q408 and Q411

Nothing waits for these before the practice run. The orchestrator is built with the stricter option of each, and all are small changes. The agent that builds this part asked, and the coordinator checked the facts in decisions.md and in the code.

**Q407: May you raise the budget of an optimization run that ended because too little was left for another round?** Decided is that [a run whose budget is used up can go on with a larger one](decisions.md#the-runner), if you say so. But an optimization run also ends earlier: it starts no round for which the rest is too small. The code allows a raise only after the budget is really used up.
- **(a, recommended)** Yes, also then, because the budget is the reason for the end here too. It still needs your order each time.
- **(b)** No, only if it is really used up. It is built like this now. A larger budget then needs a new run.

**Q408: How many tokens may the agent that writes the final report use?** Decided is only that the runner keeps a part back for the report, 500,000 weighted tokens in the practice run. If a run ends early, much more is left.
- **(a, recommended)** At most the part that was kept back, also together with an agent that replaces it after a crash. It is built like this now.
- **(b)** Everything that is left of the budget. The report could then be more thorough, but a report rarely needs that much, and nobody would notice an agent that goes on for too long.

**Q411: Does an agent that replaces another one hear again that its limit is near?** Each area has one limit of tokens, which its replacements share. At 80%, the agent hears that it should accept its best submission or leave it. If it crashes afterwards, or its conversation gets too long, a new agent takes over the rest.
- **(a, recommended by the coordinator)** Yes, right at the start. Otherwise the new agent does not know that its work ends soon, begins new ideas, and good results can be lost. This costs one short message, and is a small change.
- **(b, recommended by the agent that built it)** No, once for each area, as it is built now. The new agent sees the notes and submissions of the old one anyway.

## Flags of Lanai's conditional instructions: Q409

**Q409: What happens to the flags if the condition of a Lanai instruction is false?** **Waits:** nothing. Lanai's instructions with two registers can have a condition, such as `and.f.eq`. LLVM's description, which has the text of the manual (`LanaiInstrFormats.td`, "Register Register"), says that the result is written "iff condition DDDI is true", and that `F` decides whether the instruction changes the flags. It does not say what holds for the flags if the condition is false. Our specification lets them change anyway (`rr` in `definitions.rs` of `isa-lanai`). That was the author's reading, and nobody asked you.

The coordinator noticed it on 31 December, because a new program fails if Google's own compiler for Lanai compiles it. That code is wrong with both readings, but in different cases, so it does not show which one is right. No hand-written rule and no rule from the search uses such an instruction to set flags, so no result so far depends on it.
- **(a, recommended)** The flags are unknown then, with [the effect for unknown values](decisions.md#an-unknown-value-and-a-load-that-is-thrown-away). A proof then holds for both readings. No rule can use these flags after a false condition, which probably costs nothing.
- **(b)** They change anyway, as now. If this is wrong, a rule could be proved and still give a wrong program on a real CPU.
- **(c)** They stay as they were, as on ARM. The same risk, if this is wrong.

It is a small change in `isa-spec`, and Lanai's rules are proved again. It should come before a run on Lanai whose results count.

## Four details of choosing by cost in the compiler: Q410

**Q410: Are these four details OK?** **Waits:** merging the part of the compiler that chooses by [the cost of whole expressions](decisions.md#choosing-by-the-cost-of-whole-expressions) (C1, branch `costs-3`), probably from the evening of 31 December. The agent that builds it asked, and the coordinator checked the places in the code. Nothing has been measured yet. Until the answer, the branch gets the recommended options, each in one place, and is not merged.

1. **Reading and writing the stack frame after register allocation.** If some way needs no further register, the compiler keeps no place on the stack for one (`mayNeedScavenger` in `FrameLowering.cpp`). A cheaper way could need one after all.
   - **(a, recommended)** If there is a way without a further register, the compiler takes the cheapest of those. This is always safe, and the work list can say the same.
   - **(b)** Only in functions without such a place. This saves a few cycles in rare cases, but the work list must then show both cases.
2. **A `rewrite` whose result no rule can write for some constants,** although other rules cover the operation. Today, the set of rules is refused, because the compiler tries nothing else after a rewrite. With the search, it takes another way.
   - **(a, recommended)** This way does not count, as [already decided for rewrites that go in circles](decisions.md#choosing-by-the-cost-of-whole-expressions). It is an error only if no other way is left. `vb work-list` still warns about a rewrite that is never used. More sets of rules are then accepted, and two checks are not needed any more (`check_rewrite` and `is_rewrite_wrong`).
   - **(b)** The set of rules is refused as today, although the compiler would work.

   **This also touches Q187,** decided on 30 December: [a submitted rewrite that surely leads back to itself](decisions.md#harnesses-for-the-llm) is refused at once. With the search, such a rewrite would do no harm any more.
   - **(a, recommended)** Q187 stays, because such a rewrite is always useless, and the answer tells the agent so. One detail changes with the search: the rewrite is refused only if no other rule can write the operation. Until now, the order of the rules decided this.
   - **(b)** Such a rewrite is no longer refused.
3. **The finished compiler reaches the limit of steps** before it has found any way for the outermost operation. Decided is that it takes the best way so far, and stops only if there is none.
   - **(a, recommended)** It then follows no more rewrites and compares nothing further, but still looks for a rule with instructions for each operation that has none yet. So fewer programs fail to compile, and it still ends quickly.
   - **(b)** It stops with an error at once.
4. **Few free registers after register allocation.** The cheapest way for one operand can use up the registers that the next one needs.
   - **(a, recommended)** If the search finds no way, it searches once more, and then prefers ways with few registers over cheap ones. The work list does the same. So everything that compiles today still does.
   - **(b)** No second search. A set of rules that works today could then stop working.

## Circles of rewrites without a rule, and growing constants: Q412, Q413

**Waits:** merging the search by [the cost of whole expressions](decisions.md#choosing-by-the-cost-of-whole-expressions) (#112) and its C++ version (C1, branch `costs-3`), probably from the morning of 31 December. The second review of #112 found both, with examples that it ran. The coordinator read the examples and the code, but did not run them again.

**Q412: May an operation in a circle of rewrites use the last resort of another operation in the same circle?** Decided is that each one takes its own (Q386). But then one more correct rewrite can remove the only way. In the example, `set` turns `a < b` into `a < b ? 1 : 0`, `unset` turns it back, and there are rules for `>=` and `xor`, but none for branches:

| Expression | only `unset` | `set` and `unset` |
|---|---|---|
| `a < b` | costs 3 | costs 3 |
| `a < b ? 1 : 0` | costs 3 | no way |

With rules for branches, there is a way, but it can be dearer: in a random example, 24 instead of 18. The author found no such circle in the hand-written rules. The rules of an LLM can have one.

- **(a, recommended, also by the reviewer)** Yes, the cheapest last resort that the circle reaches. So a correct rewrite can never remove the only way. The author of #112 expects about 60 lines in the tool, the same in the compiler, and at most one more pass over the rules for each operation that no rule can write. This is an estimate, and nobody has tried it.
- **(b)** No, as now, and the documentation says so.

**Q413: How does the limit of steps count constants that grow?** This is only about the tool, when it looks at all constants at once. If a rewrite names the same constant twice and follows itself, the expression of the constant doubles each time. In the review, 14 such rewrites inside each other took 23 s, and 20 did not end within 60 s. The limit of steps does not notice it, although Q367 wants a clear error. The search on main has the same growth, but is faster (2 s for 14).

- **(a, recommended)** Each operation in a new constant counts as a step too. Then the entry stays undecided with a clear message, as with other long searches. The limit itself stays the same.
- **(b)** A limit of its own for the size of a constant. That is one more number to choose.
- **(c)** Leave it. Such rules are unlikely, and the time limit of the tool that asks ends the search.

## Stage 4: one limit of the prover, and texts for agents: Q414 to Q416

All three come from [the runs on three real ISAs](harnesses.md#three-real-isas). The coordinator read the logs of the runs and the code that is named here. **Waits:** nothing that is being built. The answers should come before the next runs with an LLM whose results count.

**Q414: May an example show that the assumptions of a proof do not contradict each other?** The prover asks two things about a rule: is there an input with a wrong result, and can all assumptions be true at the same time? Without the second, a rule could count as proved only because no input is allowed. For `bitreverse` on Lanai, the first was answered with "no", but the second reached 60 seconds, twice (`whole.rs` in `crates/prover`, `claim.rs` in `isa-spec`). One input that fulfils all assumptions would answer it at once.

- **(a, recommended)** If the solver runs out of time at the second question, the tool puts concrete inputs into the prover's own assumptions. If one makes all of them true, the second question is answered. The first question still needs the solver. This decides what counts as proved, so it gets the strict review. The random tester alone is not enough, because it uses other code for the choice of registers. How well inputs can be found is not checked yet.
- **(b)** As now. Such long rules stay unproved, although nothing is wrong with them.

**Q415: Are these changes of texts for agents OK?** Each one misled an agent or cost calls. If you agree, you see the exact wording of 2 to 7 before it is merged.

1. **The limit in dollars** (`prompts/selection/agent.md`). Now: "Claude Code may tell you a limit in dollars. It is a safety net for the whole run. Do not skip steps because of it." New: "Claude Code may tell you a limit in dollars, such as $0.50. It is a safety net for the whole run, and one agent uses only a small part of it. So it is never a reason to skip a step, to give up an entry, or to accept a rule that could be better."
2. **A constant such as `#32` or `0` in a replacement** is refused with "the pattern has no constant". The answer should also say how to write a plain number.
3. **Names that the search has already used,** such as the most obvious one for an entry. Its rules should get a mark in their names, so that they never collide with an agent's.
4. **Two sentences about the tool's own code** in the description of rules: the one about `Rule::text`, and the link about numbers inside names. Agents cannot use them, so they are left out of the prompts.
5. **`find_instructions` should understand the names of operations in rules,** such as `mulhs` or `shl`. Agents asked for them on OpenRISC and Lanai, in vain.
6. **The warning "it is never used"** should name the rule that always comes first.
7. **"From -0x8000 to 0x7fff, but not all of them"** should say which numbers an operand allows.

- **(a, recommended)** All seven.
- **(b)** Only some of them. Please say which.

**Q416: What happens with the work of an agent that stops?**

1. **Rules that were proved with `check`, but not submitted.**
   - **(a, recommended)** The agent that replaces it gets their texts. It still has to submit them, and they are proved as always.
   - **(b)** As now: it gets only the note of the first agent.
2. **A second attempt for an entry that an agent gave up.** On Lanai, eight of them solved nothing, for 22% of the tokens. On RV32IM, the only one was solved.
   - **(a, recommended)** As now. The cost was 2 cents, and nobody can say for certain beforehand that an entry is impossible.
   - **(b)** None if the first agent says that no instruction can do it.

## Notes for an agent that takes over: Q417

**Q417: Which notes does an agent get that takes over an area in the middle of a round?** [The table](harnesses.md#notes) says "all notes about the area". The new part of the optimization harness gives it only the notes of the agents that it follows. This is the same as long as each area has one agent. It differs only with the setting for several agents in one area. **Waits:** nothing, until that setting is used.

- **(a, recommended)** Only the notes of the agents that it follows. Two agents in one area should have independent ideas, and other notes would mix them. The table then says this.
- **(b)** All notes about the area, as the table says.

## Two limits of the search by cost: Q418, Q419

**Waits:** merging #112 and `costs-3`, like Q412. Both come from the author of #112.

**Q418: May the search stop at a depth of nested operations?** It calls itself for each operation inside another one. In a thread with 2 MB of stack, 220 nested operations work, and 240 crash the program (measured by the author, in the tool). A rewrite that makes long expressions could reach this. The finished compiler has the same structure, and its depth is not measured yet.

- **(a, recommended, also by the author)** Yes. The search counts the depth, and stops like at the limit of steps (Q367): the entry stays undecided in the tool, and the compiler takes the best way so far. In the tool, the search runs in a thread with a fixed stack, so that the limit always fits. You get the number with a measurement before it is merged.
- **(b)** The search is written again without calling itself. That needs no limit, but it is a large change of code that was just reviewed.
- **(c)** Leave it. The program can crash with such rules.

**Q419: What happens if a cost does not fit into 32 bits?** Now the whole work list fails with an error. Q367 names only the limit of steps.

- **(a, recommended, also by the author)** Only this entry is undecided. The error says nothing about the others.
- **(b)** The whole list fails, as now.

## Addresses that a rule cannot reach: Q420

**Waits:** every later run on Lanai. For [the measurement on programs](harnesses.md#three-real-isas), this one rule was replaced by the hand-written one.

**Q420: Must a rule for the address of a symbol work for every 32-bit address?** In stage 4, the search chose one `SLI` for this on Lanai. It only reaches the lowest 2 MB, and the memory of our test programs is above that, so they do not link. The proof assumes that the address fits, because the linker reports an error otherwise (docs/prover.md). So no program can be wrong, but the required entry counts as covered by a rule that is useless here. The hand-written rules use two instructions, which reach every address. LLVM's own backend for Lanai does the same in its usual setting, and uses `SLI` only for small data and the "small" code model (read in its source code).

- **(a, recommended)** Yes. The proof of such a rule also has to show that every 32-bit address fits. Then `SLI` is refused with this reason, and the search finds the two instructions. Targets of branches and calls stay as they are. Nothing that is accepted now becomes wrong, but some rules are refused.
- **(b)** The ISA's description says where programs and data are, and the proof uses this. That allows `SLI` for small devices with less than 2 MB. It is more work, and can follow later.
- **(c)** Leave it, and put the memory of the tests on Lanai into the lowest 2 MB. Larger programs would still not link.

**And the finished run on Lanai?** I recommend not to repeat it: with (a), only this one rule is replaced, by a new search without an LLM, and the documents say so.

## The limit for a question to the orchestrator: Q421

**Waits:** nothing yet. It is needed before the first optimization run, and is easy to add.

**Q421: How long may a question of an agent to the orchestrator be?** A report and a note have at most 10,000 characters (decided). For `ask_orchestrator` nothing is decided, so only the limit of 128 KiB for a whole call applies. The orchestrator gets the whole text, so one long question could use much of its budget. The review of C6 part 2 found this, and sent a question with 100,000 characters.

- **(a, recommended, also by the reviewer)** 10,000 characters, as a report. It is a setting too.
- **(b)** Shorter, such as 2,000 characters. That saves tokens, but a rule with its reasons may not fit.

## A measurement that fails because of the tool: Q422

**Waits:** nothing now. C6 part 3 is built with (a) until there is an answer, and (b) is a small change.

**Q422: What happens to a proved submission if its measurement fails, but not because of its rules?** Examples: Clang reaches its time limit or is killed, or the build with the accepted rules fails. This never counts as a result. How often it happens is not known.

- **(a)** The agent hears that its rules are not the reason, and the log has the cause. `compile` does this today (Q266). The agent can submit the same change again, which costs a new proof and tokens.
- **(b, recommended, also by the author)** As (a), but the tool first tries once more by itself. Programs that already passed come from the stored results, so little is repeated. A short overload of the computer then costs no tokens.
- **(c)** As (a), and the submission is measured again when a stopped optimization continues.

## Two more limits of the search by cost: Q423

**Waits:** merging C1 part 3 (`costs-3`), like Q410, Q412, Q413, Q418 and Q419. Both come from its author. The numbers are theirs too, and the coordinator checked only where the limit of 40 is in the code.

**Q423: Are these two changes of limits OK?**

1. **The tool counts at most 40 rewrites for one operation** (`MAX_FOLLOWED` in `crates/rules/src/compiler.rs`). The compiler never had this limit. The search tries all ways and not only the first one, so this number no longer says how long one way is.
   - **(a, recommended, also by the author)** This limit goes, because the limit of 1,000,000 steps (Q385) covers it. The limit of 20 rewrites inside each other stays. With it, no hand-written set of rules gets a new open or undecided entry.
   - **(b)** The tool counts 40 again, but only along the way that it chooses. It would then refuse rules that compile.
2. **The warning "it is never used" can become slow.** It now searches with all constants unknown. In one example on toymin, with a rewrite that makes an addition longer and longer, the work list takes 73 s instead of 6.7 s, mostly for this warning. The hand-written sets did not become slower.
   - **(a, recommended, also by the author)** This warning gets a limit of its own, 2,000 steps for one rule. If it is reached, there is no warning. The hand-written rules of the eight ISAs need at most 681 steps for it, and the slow example needs 12,734 (measured by the author). How much time the limit saves is not measured, because it is not built. It changes no entry and no accepted rule, but agents see these warnings too.
   - **(b)** Leave it.

## Two attacks on the optimization harness that still succeed: Q424, Q425

**Waits:** nothing now. Both are needed before the first run whose results count, because it waits until all attacks fail. An agent that did not write the harness [found them](decisions.md#attacks-on-the-harness), with tests that fail until this is built (`optimization-attacks`). Neither makes a wrong rule count as proved. Eleven other attacks fail as they should.

**Q424: Does the orchestrator's yes still hold if the agent changes the text of its note?** It decides once for each idea, and this holds for all versions with the same outermost operation. But the tool knows an idea only by the name of its note. In the test, the orchestrator allowed "two times xor cancels out". Then the agent rewrote the note, and another rule with `xor` went to the proof without a question. How often agents change notes is not known.

- **(a, recommended, also by the author)** The yes holds only for the text that the orchestrator saw. After a change, the next rule that needs an answer asks again. That costs one more question for each changed note. The prompt then says that results belong in another note.
- **(b)** Leave it. Only rules with the same outermost operation can use it, and the log shows it.
- **(c)** A note cannot change after its first question. Then agents need more notes, because they cannot add to one.

**Q425: How much may one agent send to the orchestrator?** Now there is no limit for the number of questions. In the test, 40 questions and one long text gave 119,729 characters in one answer, so one agent can use up much of the orchestrator's budget. Q421 asks only about the length of one question.

- **(a, recommended, also by the author)** Two limits, both settings. First, at most 100,000 characters for the orchestrator at once, as in `work_list`, and the rest comes with its next call. Second, a highest number of open questions for each agent, and I propose 5. Nothing was measured for this number, so the practice run should show whether it fits.
- **(b)** Only the 100,000 characters at once. This is less code, but one agent can still use up the budget over time.
- **(c)** No limit. Only the agent's own limit of tokens stops it.

One submission can also ask many questions: 50 rules gave 50 questions, each with the whole note, together 508,332 characters. With (a), a submission with more questions than allowed is refused, and the agent splits it.

With (a), an agent can still ask again under a new name after each no. I would look at this in the practice run first, because a limit for each round could also stop honest work.

## One agent can get many submissions ahead of the others: Q426

**Waits:** nothing now. Needed before the first run whose results count, like Q424 and Q425. The reviewer of the attacks found it, with a test on `toymin`.

**Q426: How do submissions continue that waited for the orchestrator?** At most two submissions of each agent are being proved or measured (Q395), but those that wait for the orchestrator do not count. In the test, one agent collected 30 of them under one note. One yes released all 30, and 29 or 30 of them were proved before the only submission of another agent (tried with one, two and three workers). Measurements go in the order in which they arrive (Q395), so the same would hold them up too, once they are built. No wrong rule counts as proved, but the other agents wait.

- **(a, recommended)** Released submissions wait in a queue of their own agent. At most two of each agent are in the common queue, also for the checks before the proof, and the next one follows when one of them is done. So nobody waits for more than two submissions of each other agent. This needs no new number, and the order of the common queue stays as it is.
- **(b)** Submissions that wait for the orchestrator count for the two. This is the simplest, but an agent with two of them can submit nothing else, although it was decided that it can go on with other ideas meanwhile.
- **(c)** A limit of its own for waiting submissions, for example 5. The other agents then wait for at most 5 instead of 30.

## Continuing a run that was started for named entries: Q427

**Waits:** the merge of one small correction (branch `named-entries`), not urgent.

**Q427: Must `--continue` repeat `--entries`, if the run stopped before its first round?** A run can be started for named entries only, with `--entries`. If it stops before its first round and continues without them, nothing compares them with the log now, as a review of #95 found. After the first round, nobody has to repeat them, and a test checks that. With both options, a run never works on other entries than at its start.

- **(a, recommended, also by the author)** Without `--entries`, the command refuses and names the entries in the log. Other settings work the same way, and it is easy to loosen later.
- **(b)** It takes the names from the log, and refuses only other names. This is more convenient, and the same before and after the first round.

## Where the time goes: Q428 to Q432

**Waits:** the overview of where the time goes and the tool for patterns ([decided](decisions.md#harnesses-for-the-llm) as Q283), part C5 of phase C. The first optimization run does not need them, so this is not urgent. The planner read the code, and nothing was tried. With every option, only visible programs are measured.

**Q428: What is "the time of a pattern"?** For example, for `(add _ (shl _ #_))`, the `add` and the `shl` may come from two rules today, or from one.

- **(a, recommended)** The cycles that are spent now at places where the pattern fits: those of the instructions that calculate its operations. This is the most that a new rule could save. If the `shl` is also needed elsewhere, the answer names that part separately. It needs about two more pieces of work, because the compiler must write down each place.
- **(b)** The cycles of the rules whose own pattern fits. This is nearly free after the overview, but it finds nothing if the operations come from two rules, and that is where a new rule could help.
- **(c)** How often such a place is executed, without cycles. This is nearly as much work as (a), and does not show whether the place is cheap already.

**Q429: What does an agent see if a rule occurs in only one or two groups of programs?** The share and the number of groups are decided. But "one group" with a share often says something about one program.

- **(a, recommended)** Both, as decided. The small number of groups is a warning that the rule may fit only one program. Results of a change show single programs without their names anyway.
- **(b)** Below three groups only "fewer than 3 groups", without a share.

**Q430: How are the shares of several programs put together?**

- **(a, recommended)** As in the mean that decides about a change: first in each program, then the average of each group, then of all groups, at `-O2`.
- **(b)** All cycles together. This is easier to explain, but the longest programs decide nearly everything.

**Q431: Which rule gets the cycles?** I recommend all three:

1. The rule that wrote the instruction, so that all shares add up to 100%. A rewrite gets a second number beside it: the cycles of what came from it. Otherwise, rewrites would seem to be never used.
2. One line says which part of all cycles is for copies, spills and the stack pointer. They use the same rules as the program's own operations.
3. One line is for what belongs to no rule, such as jumps, calls and returns.

**Q432: Does an agent see the shares of other agents' rules?** Two decisions do not fit together: agents get the share "for each rule", but of other agents' accepted rules they see only the rule and its cost.

- **(a, recommended)** Yes, for all accepted rules. The shares describe the current compiler, and not what somebody tried. An agent for larger patterns must know which single operations take time.
- **(b)** Only for rules in its own area, with one number for all others together.

## Two more findings about the optimization harness: Q433, Q434

**Waits:** nothing now, like Q424 to Q426. The reviewer of the attacks found both, with tests on `toymin`.

**Q433: Do others see the comments inside an accepted rule?** All agents and the orchestrator see accepted rules through `list_rules`, with the comments that their author wrote inside them. Decided is that only the rule and its cost are visible, without the notes. So a comment is a way to tell all agents something, although there is no message board. The [experiment](harnesses.md#experiment-areas-or-a-message-board) compares exactly this.

- **(a, recommended)** Others get the rule without its comments. The author and the final rule file keep them, so people can still read why a rule exists.
- **(b)** Comments stay visible. They can help others to understand a rule, but then the experiment compares less clearly.
- **(c)** Submissions with comments are refused. Then the final file has none either.

**Q434: Does a yes to replacing a rule also allow removing it?** If an agent wants to replace or remove another author's rule that fits no list, the orchestrator decides once for each idea and old rule (Q350). It sees the old rule, but not which of the two the agent wants. In the test, it allowed a replacement, and the agent then removed the rule without a new one.

- **(a, recommended)** The question says which of the two it is, and a yes to a replacement does not allow a removal. That costs one more question in rare cases.
- **(b)** Leave it: one yes for both, but the question says so. A removal still needs a measurement that is not worse.

## Details of accepting a change: Q435 to Q439 and Q479

**Waits:** merging `accept`, part 4 of C6, which is being built with (a) in all five. Its author and a reviewer found cases that the [decided details](decisions.md#details-of-the-optimization-harness) do not cover. The coordinator checked the facts there and in the code.

**Q435: How long does `accept` wait if other rules changed since the measurement?** Then all programs are measured again first (Q391).

- **(a, recommended)** At most two minutes, as `compile` does. If the new result is there by then and still good, the change is accepted. Otherwise the answer says that the measurement goes on, and the agent calls `accept` again. So rules change only during a call, and a crash leaves nothing half-finished.
- **(b)** It answers at once, and the tool accepts later by itself if the result is still good. Agents wait less, but the tool must then remember the wish through crashes, the end of the round and a change of the agent.

**Q436: Which programs can "notice" a change?** If no visible program notices that a rule is removed or replaced, a stricter check of the costs is needed (Q392). The programs of `tests/c` run in each measurement too, but they belong to no group and count in no mean.

- **(a, recommended)** Only the visible benchmark programs. This is the careful choice: if only a program of `tests/c` changes, the stricter check still runs. In the practice run, which has no costs, such a change is refused.
- **(b)** Also `tests/c`. Then fewer changes need the stricter check, but the means say nothing about them.

**Q437: What if the list has no groups of programs, so that there is no mean?** This cannot happen with the real list, only with a wrong one.

- **(a, recommended)** No change can be accepted.
- **(b)** Only failures of programs count, so everything else could be accepted without a comparison.

**Q438: May an agent only remove rules if some programs change, but both means stay exactly the same?** This is very rare. The decisions refuse larger code (Q393), and ask for an improvement only from a new rule (Q394), so they seem to allow it.

- **(a, recommended)** Yes. Nothing gets worse on average, and there are fewer rules.
- **(b)** No, until the costs of rules can be compared.

**Q439: May a change be accepted if a library function does not compile any more, but no measured program needs it?** Library functions are LLVM's compiler-rt, for example for floating point, compiled with the current rules. Today, such a failure appears only in the notes for people. A program outside of the visible list that needs the function would then no longer link. The reviewer of the measurements showed this with a test.

- **(a, recommended)** No. If a function compiled with the accepted rules, it must also compile with the change. The answer names the function and the error of the compiler, and the agent can correct its rules.
- **(b)** Yes, but its author sees it, and so does the report. Then the final compiler can be worse for other programs than the one at the start.

**Q479: After an agent takes over an area, does a result count that only the old agent saw?** [Q391](decisions.md#details-of-the-optimization-harness) says that a second measurement is compared with the result that the agent saw. If the old agent was already told that the new result is worse, the new agent gets no news about it, and its first `accept` succeeds. The rules are proved and measured in every case. The reviewer of `accept` showed this with a test on 31 December.

- **(a)** Yes. The result counts for the area, as it is built, and the docs say so.
- **(b, recommended)** No. After a take-over, the first `accept` is refused once and shows the numbers. Then the new agent can accept.

## Proofs at once at the start of a run: Q440

**Waits:** nothing now. It matters only on a computer with 64 processors or more.

**Q440: Should a harness limit how many proofs it makes at once when it starts?** A run proves all its rules again when it starts or continues, with one proof for each processor. One proof needs about 50 to 70 MB. Measured with the hand-written rules of `toymin` and RV32IM: 0.6 GB for 8 at once, 1.1 GB for 16, and 3.4 GB for 64. Without enough memory, a right rule can be refused, or the program ends. A wrong rule was never accepted in about 7,000 tries. This computer uses 15 processors, so it is not close to a limit.

- **(a, recommended)** Yes, a setting, and 16 without it.
- **(b)** No limit. On a large computer, whoever starts a run must think of it.

## More fixed numbers in the search: Q476 and Q477

The change for Q318 is built on the branch `search-numbers`, and not merged. It waits for the run on ARM, so that all four runs of stage 4 have the same search. On seven ISAs the search takes between 6% less and 12% more time (one measurement each, on the server with other jobs beside it). ARM is not measured yet.

**Q476: May a test accept a right pair that the search leaves out, if the search names its pattern as not compared?** The test `leaves_out_only_wrong_pairs` draws random pairs of a pattern and a sequence, and expects that each one that the search leaves out is wrong. With the new numbers it draws other pairs, and fails for a right one on `toymin`: `store16` with a constant whose lower 16 bits are 0. Of the constants that the search tries, only 0 fits, and the only input for it has an odd address, for which the result is not defined. So nothing was compared. The author found with a test that the search leaves out this pair without the change too, and that it names the pattern as not compared. No wrong rule gets through: this is only about right rules that are missed.

- **(a, recommended)** Yes, but only if no input to which the pair applies has a defined result, and only if the search names the pattern. The docs then list this reason too. This loosens the test, so I ask.
- **(b)** No. The search tries such pairs with more registers. It would find a few more rules, but its time must be measured again on all ISAs.
- **(c)** The test starts from other random numbers. This only hides the gap, so I advise against it.

**Q477: Should a run also take the new rules that are only for one constant?** Q318 was about Lanai's `sext8`, which is now found. But the search also finds 114 new rules on Lanai and 102 on OpenRISC, and none on the other five ISAs. Nearly all are for one constant, such as a multiplication by one power of two as one shift. A run takes every rule that the search proves. Nobody measured what about 100 more rules do to the time of the checks or to the compiler.

- **(a, recommended)** Yes. They are proved, and one shift can be faster than a multiplication or a division. First, the size and the build time of the compiler with and without them are measured on Lanai.
- **(b)** No. The search uses the new numbers only for patterns without a constant of their own, such as `sext8`.

## Time limit of a repeated search: Q441

**Waits:** nothing. It did not happen in the complete search on ARM, whose slowest shape needed 9 of the 30 minutes.

**Q441: What happens to rules that are proved already if a repeated search of the same shape runs out of time?** A shape has 30 minutes. With [#126](https://github.com/jso8910/verified-backend/pull/126), a shape is searched again if its best 4,096 candidates did not decide a pattern. If this second search takes too long, each pattern that is still open is named as not searched, and loses all its proved sequences, also those from the first, complete search. The coordinator checked this in the code.

- **(a, recommended)** Keep the rules that complete searches proved, and still name the pattern as not searched. Whether the time runs out depends on how busy the computer is, but a proved rule stays right.
- **(b)** Leave it. The result for such a pattern is then easy to explain: nothing. But a slow computer loses good rules.

## Stored proofs: Q442 to Q444, Q474 and Q482

**Waits:** the merge of stored proofs with [steps](harnesses.md#intermediate-steps) (branch `stored-steps`). Q443 and Q444 are built with (a), each in a commit of its own, so an answer (a) changes nothing. For Q442, nothing is built: until the answer, `vb prove` only repeats steps that are in the file already. In all options, an old proof never counts for a changed rule. If a rule was renamed or removed, `vb prove` prints its steps, so that they are not lost without a word.

**Q442: How does a person give steps to `vb prove` for a rule file?** [Decided](harnesses.md#intermediate-steps) is only that agents give them in an argument of `submit_rule`, and that the format of rule files stays.

- **(a, recommended)** Not at all for now. Steps get into the file of the proofs through a run, and `vb prove` repeats them. All hand-written rules are proved without steps, except `clmul` on OpenRISC. Nobody has checked whether steps would help there.
- **(b)** `vb prove ISA FILE --steps STEPS`, once for each proof. Afterwards they are in the file of the proofs.
- **(c)** A file beside the rules, such as `or1k.steps`, for good.

**Q443: What does `vb prove` do with the stored steps of a rule that has changed?** On main, where no proof has steps yet, it proves a changed rule again, and the old line is gone.

- **(a, recommended)** It tries the old steps on the changed rule. The tool makes the claim from the rule alone, so old steps can help and can never prove too much. If they do not fit any more, the answer is an error with the reason, and the steps stay in the file.
- **(b)** It forgets the steps, and tries the rule without them.
- **(c)** It stops with an error that names the rule.

**Q444: Do the steps stay in the file if a repeated proof has no answer in time, or ends with an error?** [Today](decisions.md#stored-proofs), the proof is forgotten then, and the rule is refused until it is proved again (Q237).

- **(a, recommended)** Yes, below the line that says "unknown". Otherwise `vb prove` cannot try them again, and they are only in the history of git. The rule is refused in any case.
- **(b)** No. They are forgotten together with the proof.

**Q474: What happens to the other rules if `vb prove` stops because a rule was proved in two different ways?** Two decisions meet here. `vb prove` then [stores nothing](decisions.md#stored-proofs) (Q213). But a rule whose repeated proof runs out of time [loses its old proof](decisions.md#stored-proofs) (Q237). So if both happen in one call, the rule without an answer still says "proved" in the file, and `vb generate` accepts it. The reviewer of the stored steps showed this with a test on 31 December. `vb prove` itself fails, and contradictions are stored before it stops. It is so on main today, and it cannot happen for a rule with steps.

- **(a, recommended)** Before it stops, `vb prove` also stores for each other rule that its old proof is forgotten, if the repeated proof gave no proof. It stores no new proofs.
- **(b)** It stores the answers of all other rules, also new proofs.
- **(c)** It stays as it is.

**Q482: What does `vb prove` do if somebody replaced only the file with the proofs meanwhile?** By [Q382](decisions.md#stored-proofs), it saves nothing if somebody replaced the rule file since it began. That is built on the branch `joint-b9`. But git and rsync replace only files that differ. If only `ISA.proofs` is replaced while `vb prove` works, it saves over the new file, also over a mark of a contradiction in it. Then a rule about which the prover has contradicted itself can count as proved again. A run and `vb prove` can't do this to each other, because both take the lock. The strict reviewer of this change found it on 31 December, and a test of the branch shows it. **Waits:** nothing. The merge doesn't need the answer.

- **(a, recommended)** Before each save, `vb prove` also compares the file with the text that it read or saved last. If it differs, it saves nothing and fails, as for the rule file.
- **(b)** It stays as it is, and the docs name this gap beside the other one.

## A step in between, `then`: Q445 to Q448

**Waits:** the merge of `then` in proofs (branch `proof-then`). It is built with the recommended options, so an answer (a) for all four changes nothing. With `then B1` and `then B2`, the tool proves three equalities instead of one: from one side of the rule to B1, from B1 to B2, and from B2 to the other side. No option can prove a wrong rule.

**Q445: From which side do several steps start?** The approved form does not say it. In the code, a `rewrite` rule starts with its pattern, and a `select` rule with the result of the instructions.

- **(a, recommended)** Always from the pattern to what replaces it, as in the text of a rule.
- **(b)** As in the code, so the other way round for `select`.

**Q446: May `then` stand below a `case`?** Above the first case, steps count for all cases, and below a case only for it.

- **(a, recommended)** Yes, both. The first version has only the place above, and refuses the other with "not built yet".
- **(b)** Only above the first case, for good.

**Q447: What does the method below a `then` count for?** An agent can write `with bits` or `with whole-numbers` below a step. Two `then` make three proofs, so one proof has no line of its own. In `select` rules, whole numbers cannot prove such a step directly yet, because they do not know the registers that LLVM chooses. The agent tried this with `remu` on RISC-V: the answer is "unknown", and through a helper fact with whole numbers the same rule is proved.

- **(a, recommended)** For the proof that ends at this expression. The last proof uses the methods of today. Whoever wants to choose for it too writes the end as one more `then`.
- **(b)** For the proof that starts at this expression. Then the first proof has no choice.
- **(c)** One method for all of these proofs.

**Q448: How much of the time limit may the steps use?** If a step has no proof, the tool still asks about the original rule, because only that can show that the rule is wrong. Both share the limit of the rule. For cases, you decided the same question in Q302: at most half for the check.

- **(a, recommended)** Half, together with the check of the cases. A right rule whose steps need longer stays "unknown". How often that happens is not measured. As built, a `select` rule needs two proofs, and all the time of the first one counts against this half, so the steps of the second one can get much less (found by the strict review on 31 December). The reviewer tried `remu` as three instructions on RV32IM, once each: with its `then`, it is proved with a limit of 2 seconds and "unknown" with 1.5, and without the `then`, 0.8 seconds are enough.
- **(b)** All that is left. Then more right rules are proved, but some wrong ones are "unknown" instead of "wrong".

## An appeal for a submission with two kinds of refusals: Q449

**Waits:** nothing. The case is rare, and today's behavior does no harm. Before the practice run is early enough.

**Q449: May an agent ask the orchestrator about a submission if the orchestrator itself has refused one of its rules already?** An agent can [ask once for each idea](harnesses.md#optimization-harness) if a submission was refused as outside of its area. Here, a submission has two refused rules: one was refused by the orchestrator, and the other one only by the comparison with the areas. Today the agent may ask, and the question names both rules. But a yes would not help, because the submission keeps the rule that the orchestrator refused, and the agent's only question is used up.

- **(a, recommended)** No. The answer says why, the agent submits the other rules alone, and can ask about them.
- **(b)** Yes, but the question names only the rule that the comparison refused. The submission still cannot pass as it is.
- **(c)** As today.

## A submission that made a program give a wrong result: Q450

**Waits:** merging C6 part 4 (`accept`), together with Q435 to Q439. Until the answer, (a) is built, in one place.

**Q450: May a submission be accepted later if a program gave a wrong result with it?** All rules are proved, so a wrong result means that the tool has a mistake. The [decision about failed programs](decisions.md#harnesses-for-the-llm) (Q380) says only that the report names them first. If other rules are accepted afterwards, the submission can be measured again, and then all programs may pass. The strict review of `accept` found on 31 December that the code would accept it then, but the documentation on that branch says never. (a) is built since then. As built, a wrong result also counts if only the accepted rules gave it in this measurement, without the submission.

- **(a, recommended)** No, never. Other rules can hide the mistake in the measured programs, although it is still there for other programs. The agent can still submit the same rules again under a new number, and then the new measurement decides. So this stops no determined agent, but nobody accepts such a change by just trying again.
- **(b)** Yes, if all programs pass in the new measurement. The wrong result stays in the log and in the report.
- **(c)** No, and the same rules cannot be submitted again in this run either. This is the strictest option, but it needs a rule for what "the same rules" are if an agent changes something small.

## Starting and continuing an optimization run: Q451 to Q454, Q475, Q481, Q483 and Q484

**Waits:** merging the first piece of `vb run optimization` (C9), probably from the morning of 1 January. It is being built with (a) of each, each in one place. The agent that builds it asked on 31 December, and the coordinator checked the decisions that it names.

**Q451: What is in the public file with the visible programs?** This only matters if you choose (a) in Q402. A group of programs is [visible or hidden as a whole](decisions.md#test-programs).

- **(a, recommended)** The names of the visible groups, one per line. The tool takes their programs from the list of all groups, without those that are [not measured](decisions.md#test-programs) (Q271). It refuses the file if it doesn't have exactly one group of each pair, and the error names no group.
- **(b)** Each visible program by itself. Then a mistake in the file could make only a part of a group visible.

**Q452: Which origin do rules have if an optimization starts from another one that was stopped?** You decided that [this is possible](decisions.md#runs-of-the-optimization-harness), and that a file may have the rules of one run and one of its parts. Here, the result has rules of the run, of the stopped optimization and of the new one.

- **(a, recommended)** Each rule keeps its true origin. A file may then also have rules of the optimizations that the log of the new one names as its start.
- **(b)** All rules of the stopped optimization get the name of the new one. This needs no exception, but the origin then names an agent that did not write the rule.

**Q453: May an optimization also start from one that has ended normally?** Decided is only that it may start from a stopped one.

- **(a, recommended)** No, with a clear error. A normal end means that it had all of its rounds or its budget, so going on from there is a larger budget, and you decide about that.
- **(b)** Yes. As for a stopped one, the report says so, and it doesn't count in comparisons.

**Q454: Which changes of our own code stop an optimization from continuing?** [Decided](decisions.md#runs-of-the-optimization-harness) is that it doesn't continue if the compiler, LLVM, the simulator, the cost tables or the programs changed. But it is not said which source files count as "the compiler".

- **(a, recommended)** Everything that can change a measurement: the parts that generate the compiler, and compile and run programs, with all they use, LLVM with our patch, the simulator, the ISA with its tables, and the measured programs. After a change that is only in the prompts, the server or the runner, the optimization can continue.
- **(b)** Our whole code. This is simpler and can't miss anything, but then even a corrected typo in a prompt ends the optimization.

**Q475: Does continuing an optimization look at the log of its run again?** An optimization starts from the rules of a run. If the prover later contradicts itself about one of these rules, the log of the run says so. A new optimization, also one with `--from`, then refuses to start. But `--continue` never opens that log (read in the code by the reviewer and by the coordinator, not tried). The rules of the optimization are proved again in every case. One more case, found on 31 December: if the optimization cannot write its own log, for example because the disk is full, only the original run hears of the contradiction. A later `--continue` then notices it only with (a).

- **(a, recommended)** Yes. `--continue` refuses for the same reason as a start.
- **(b)** No. Only what the optimization itself has found counts.

**Q481: How does the report of an optimization count these four things?** The tool makes this report from the log, without an LLM. **Waits:** nothing now, but it is needed before the first run whose report we use. All four are built as recommended on the branch `run-optimization`, and can be changed later without repeating a run, because the log has every event.

- **(a, recommended)** As built:
  1. An idea counts as given up if the areas refused it, the orchestrator did not overrule this, and no submission with the same note followed.
  2. Waiting times include the time while the program was stopped.
  3. A submission that a later agent continues counts for that agent. The report also names the agent who had the idea.
  4. Edits that were allowed only because another rule needed them are counted only for accepted submissions.
- **(b)** The same, but waiting times leave out the time while the program was stopped, so that they show only what agents waited for the tool or the orchestrator.
- **(c)** Something else for one of them.

**Q483: Which logs does the start of an optimization look at for contradictions?** If an optimization finds that the prover contradicts itself about a rule of the original run, it writes this in its own log and [marks the rule in the original run](decisions.md#stored-proofs) (Q317). If the program is killed between the two, the original run does not know it. A new optimization from this run then starts with the wrong rule: the strict reviewer showed this with a test on 31 December. The next start should complete what is missing. **Waits:** the merge of the start of an optimization run (`run-optimization`), where (a) is being built.

- **(a, recommended)** Every start looks at the logs of all optimizations of this run. If one has a contradiction about a rule of the run, the start marks the rule there and refuses. `--continue` looks only at its own log, and at that of the original run if Q475 says so.
- **(b)** Only a start with `--from OTHER` looks, and only at the log of OTHER. A normal start can still use the wrong rule after such a crash.

**Q484: What does a start do if it cannot read one of these logs?** This matters only with (a) of Q483. **Waits:** the same merge.

- **(a, recommended)** It refuses, names the file, and says that nobody knows whether a rule is contradicted. So a damaged log of one optimization blocks new ones from the same run until somebody repairs or moves it.
- **(b)** It prints a warning and goes on.

## Steps of a proof in `submit_rule`: Q455 to Q457, Q465, Q466 and Q478

**Waits:** merging the last piece of the [proofs in steps](harnesses.md#intermediate-steps) (B9), not before Q442 to Q448 are answered. It is being built with (a) of each, each in one place, except for Q465: there, nothing new is built before the answer. The agent that builds it asked on 31 December, and the coordinator checked the decisions and the tool's description that it names.

**Q455: Does `check` take steps too?** The decided form names only `submit_rule`.

- **(a, recommended)** No. A refused submission changes nothing, and the description of `submit_rule` already says that there is no need to call `check` before it.
- **(b)** Yes, in the same argument. Then an agent can try steps without submitting the rule.

**Q456: What is the argument with the steps called?** No document says it. Agents see the name.

- **(a, recommended)** `proofs`, because it has `proof RULE` blocks.
- **(b)** `steps`.

**Q457: What does an agent see of another agent's submission that had steps?** `work_list` with an entry shows all earlier submissions for it, also those of other agents, with their answers. But [an agent sees only its own facts](decisions.md#facts-and-the-proof-helper), and those of earlier attempts if it takes over an entry. That also holds for error messages.

- **(a, recommended)** The rules, and that there were steps, but not the steps. The text of "unknown" and of errors is hidden too, because it can name a fact. An example that shows that a rule is wrong stays visible. Whoever takes over the entry sees everything.
- **(b)** Everything. This would change the decision about facts.

**Q478: What does an agent see that takes over only one of several entries of a submission?** One submission can have rules for several entries. It is decided that an agent that takes over an entry [gets the facts from earlier attempts at it](decisions.md#facts-and-the-proof-helper). As it is built, it gets the steps and facts of the whole submission, also those for the rules of the other entries (from the code and a test of the reviewer, 31 December). This changes nothing about what counts as proved.

- **(a, recommended)** Only the steps and facts for rules of the entries that it took over. The tool knows to which rule each block of steps belongs.
- **(b)** Those of the whole submission, as it is built. The docs then say that an attempt is a whole submission.

**Q465: Which limits do the steps of a proof get?** [Decided](harnesses.md#intermediate-steps) is that their number, size and time are settings, and that Claude proposes values after measuring. Until then, only [the limits of every submission](harnesses.md#the-state-of-a-run) hold: 64 KiB, 50 rules, and 4 calls at once for each agent. So one agent could keep a call busy for hours, with hundreds of facts that are each a little faster than the limit of the solver. This only costs time, and nothing wrong can get accepted by it.

Only three proofs were measured, on 31 December by the agent that builds this, three times each on a computer with other work:

| Proof | Steps | Text | Time at most |
|---|---|---|---|
| `remu` | 2 | 147 bytes | 0.1 s |
| `rems` | 12, and 4 cases | 529 bytes | 0.9 s |
| The upper half of a 32-bit product | 9 | 784 bytes | 14.8 s, of it 0.4 s for each fact |

- **(a, recommended)** For each rule at most 64 steps, where each case counts too, and 8 KiB of text. All facts of a rule together get at most three times the solver's limit for a rule. That is four times the most steps above, and ten times the longest text. If the time is over, the answer names the fact that was being proved.
- **(b)** Only the limit for the time of all facts.
- **(c)** No new limit until a small run with a cheap model has shown what agents write.

**Q466: Does a stored proof say how a `then` was proved, if the agent did not choose bits or whole numbers?** The prover does not report it today.

- **(a, recommended)** No. A repetition tries the same ways in the same order.
- **(b)** Yes. The prover reports it, and the stored proof keeps it, as for facts. A repetition is then faster if the first way failed. This changes the prover.

## Stage 4 on ARM: Q458

**Waits:** the run on ARM, now. [The search ends there](search.md#larger-patterns-and-sequences) since #126. Starting the run needs the designer's own message to the coordinator.

**Q458: With which two settings does ARM run?** Everything else stays as in [the other three runs](harnesses.md#three-real-isas). The times are from a server with 8 threads and a debug build. Nobody has measured them on the development computer.

1. **Rules for larger patterns** (`--larger-rules`). The search finds 2,105 on ARM, and 15, 12 and 50 on the other three, which took them all. A run stops and asks if there are more than 200.
   - **(a, recommended)** Take them all, as on the other three. All are proved again, and checking so many rules together is slow. How slow is not measured. So the search runs alone first, without an LLM, and the agents start only if this works.
   - **(b)** Leave them out. This is faster, but on five other ISAs, four required entries then stay open, and agents get them. ARM was not measured.
2. **The time for all proofs of one pattern** (`--pattern-seconds`). With 600 seconds, as on the other three, 389 candidates stay undecided, all for `mul` by a constant, and 27 rules are missing. The search takes 47 minutes.
   - **(a, recommended)** 3,000 seconds. The search then takes about 75 minutes, which is calculated and not measured. It should find the 27 rules.
   - **(b)** 600 seconds. Then all four runs have the same limit.

## Tools of the orchestrator: Q459 to Q463, Q467, Q468, Q471 to Q473 and Q485

**Waits:** merging the orchestrator's tools (C8, third part), which comes after Q405. They are being built with (a) of each, each in one place. The agent that builds them asked on 31 December. The coordinator checked the decisions and drafts named here. What the code does is from the agent's report.

**Q459: How does the orchestrator hand over its last note?** You decided that [the agent for the final report gets one](decisions.md#harnesses-for-the-llm) (Q390). The draft of the prompts asks for it in a message after the orchestrator's work, but the runner throws away the last text of an agent that has finished.

- **(a, recommended)** `end_run` has an argument for the note, with the questions of the draft. The note is in the log at once, and costs no more turns. If the orchestrator ends without calling `end_run`, there is no last note.
- **(b)** One more message, as in the draft. The runner needs a new kind of message for it.

**Q460: What do `end_round` and `end_run` do while agents still work?** The draft says that a round ends when all agents have finished.

- **(a, recommended)** They return an error that names the areas that still work. So nothing is lost by mistake.
- **(b)** They stop these agents.

**Q461: How long does `wait_for_news` wait at most?** Nobody has measured which choice is cheaper.

- **(a, recommended)** Until something is new, nobody works any more, or the run stops. A return without news only costs tokens. After a long wait, the conversation may no longer be in the cache, and reading it again costs more once.
- **(b)** Two minutes, like `compile`.
- **(c)** A bit less than five minutes, because the cache lasts that long.

**Q462: Does the used share of the budget wake the orchestrator?** Decided is that it sees the share, and that no round starts if the rest is too small.

- **(a, recommended)** No. Each answer of `wait_for_news` and `overview` has the share in percent, and `start_agent` refuses the first agent of a new round if the rest is too small.
- **(b)** Yes, at certain shares. Then you have to choose them.

**Q463: May two areas of one run have the same name, one after the other?** Notes and the final report name an area only by its name.

- **(a, recommended)** No, also not in a later round. The tool then asks for another name.
- **(b)** Yes, in different rounds.

**Q467: Which ideas of agents that have stopped does an agent of the next round get?** [Decided](decisions.md#runs-of-the-optimization-harness) is that what is left can go to the agent of the area in the next round, with its note, and that the report lists the rest. But the areas of a new round have new names and lists, so the tool must find this agent from the rules. A run with one round never needs this.

- **(a, recommended)** Every submission that has a result of the programs, or that still waited for the orchestrator, but none with a wrong result, and none if another version of the same idea (with the same note) was accepted. The new agent whose list covers all of its rules gets it at its start. If nobody's list does, it is only in the overview and the report.
- **(b)** The same, but only the newest version of each idea. This needs fewer tokens, but an older version may be the better one, and the tool does not say so.
- **(c)** Only submissions that `accept` would take now. Ideas that need one more improvement are then lost.

With (a) or (b), one sentence of the instructions for the orchestrator (`prompts/optimization/orchestrator.md` on the branch `orchestrator`, step 5) is no longer true. I propose to change it in the same step:
- **Now:** "Its agents see the accepted rules, but no notes of earlier rounds, so that they look at the rules with fresh eyes."
- **New:** "Its agents see the accepted rules, and ideas for their own area that were left over, with their notes. They see no other notes of earlier rounds, so that they look at the rules with fresh eyes."

**Q468: What becomes of agents' questions if the orchestrator works no more?** Decided is that the working agents [finish, and the final report follows](decisions.md#details-of-the-optimization-harness) (Q389). As the tool is now, their questions stay open. Each `work_list` with `wait` then waits two minutes for an answer that cannot come. The same question comes up for ideas that an agent asks about with `ask_orchestrator`, and the answer here is meant for both.

- **(a, recommended)** They stay open, and the report lists them. The agent gets one fixed sentence at once: "nobody can answer this question any more, so go on with other ideas". It says nothing about others.
- **(b)** The tool answers each one with "outside of your area". This is simple, but not true, and it counts as a decision of the orchestrator.
- **(c)** It stays as it is.

**Q471: How many threads work on submissions in the background?** They prove the rules of a submission, one after the other, and wait for measurements, of which at most one runs at a time. `check` and `accept` prove in the agent's own call, besides these threads. The facts are from the review of 31 December, which read the code, and the memory of a proof is [measured](#proofs-at-once-at-the-start-of-a-run-q440).

- **(a, recommended)** As many as agents, as it is built. With four agents, at most about eight proofs run at once, with about 0.6 GB together. The compilers of a measurement need far more.
- **(b)** A number of its own, which each run must give.
- **(c)** One limit for these threads and the agents' own calls together.

**Q472: What happens if the orchestrator ends its turn without calling `end_run`?** [Q389](decisions.md#details-of-the-optimization-harness) decides only what follows a crash or its limit. In the code, its place then ends at once: areas that still wait are dropped, and there is no last note.

- **(a, recommended)** It is told once to go on or to call `end_run`. If it stops again, the run goes on as after a second crash.
- **(b)** The same as after a crash: one new orchestrator takes over.
- **(c)** It stays as it is.

**Q473: May `--continue` change the number of rounds, the agents in a round, or the limit of the orchestrator?** A run [cannot continue with another division of its budget](harnesses.md#the-runner), except for a raise. For these three numbers, nothing is decided, and nothing compares them today.

- **(a, recommended)** No. The tool refuses and names the number, as for the others.
- **(b)** Yes. The log and the report show the change.

**Q485: Does a lost session of the orchestrator count as its one replacement?** [Decided](decisions.md#details-of-the-optimization-harness) is that one new orchestrator takes over after a crash or after a conversation that got too long (Q389). A third case is not in there: Claude Code can answer "No conversation found" when the runner continues a session. Then the runner starts a new orchestrator too. The strict reviewer read the code on 31 December: this can't repeat quickly, because a new session has to exist first, and the token limit ends it at last, but no fixed number limits it. **Waits:** nothing. The branch `orchestrator` has (a).

- **(a, recommended)** No. Neither the agent nor our tool made a mistake, and the token limit still holds.
- **(b)** Yes, like a crash. Then at most two orchestrators work in a run, whatever happens, but one lost session and one crash end the run early.

## The message board: Q486 to Q492

**Waits:** the message board of the optimization harness (C11), after its first piece. **The first optimization run does not need it,** so these questions can wait. Decided is that agents [post what they try and find](harnesses.md#working-at-the-same-time), and that an [experiment](harnesses.md#experiment-areas-or-a-message-board) compares four settings: areas, board, both and neither. A planner read the docs and the branch `orchestrator` on 31 December, and found these choices.

**Q486: Who divides the work in the settings without areas?**
- **(a, recommended)** The orchestrator still starts the agents and gives each a description, but no list of rules, and nothing is checked. So the settings differ only in the checked areas and the board. The weak point: a description is still a kind of area.
- **(b)** The orchestrator still decides how many agents there are and when a round ends, but all of them get the same text.
- **(c)** There is no orchestrator, and the runner starts a fixed number of agents. Then the settings differ in two things at once.

**Q487: What is on the board?**
- **(a, recommended)** Only what agents post themselves.
- **(b)** The tool also posts each submission with its result. More exchange, and more tokens.
- **(c)** As (b), and also all notes.

**Q488: Do the orchestrator and the agent that writes the final report use the board?**
- **(a, recommended)** Both read it, and neither posts. The orchestrator [never writes to a working agent](decisions.md#details-of-the-optimization-harness) (Q387).
- **(b)** Neither uses it. The orchestrator sees all notes anyway.

**Q489: Does a new round start with an empty board?**
- **(a, recommended)** Yes, so that new agents look at the rules with fresh eyes. An agent that takes over in the same round sees all posts of this round.
- **(b)** No, the board stays for the whole run.

**Q490: How does an agent hear of new posts?**
- **(a)** Only when it calls `read_board`.
- **(b, recommended)** Its next answer from any tool also has one line with their number. The texts come only with `read_board`.
- **(c)** The texts come with the next answer. This costs the most tokens.

**Q491: What limits a post, and does it show its author?**
- **(a, recommended)** At most 2,000 characters, as an option that each run must give. The number is a guess, not measured. The number of posts has no limit. `read_board` shows the newest posts that fit in an answer, with the name of the agent, and says how many are left out.
- **(b)** The same, with 10,000 characters, as for a note.
- **(c)** As (a), without the author.

**Q492: How are proved facts shared with the message board?** Decided is that they [are shared like everything else there](decisions.md#facts-and-the-proof-helper). This is needed only when the optimization harness has [steps](harnesses.md#intermediate-steps).
- **(a, recommended)** As soon as a fact is proved, all agents of the round can list it, but never the facts of the proof helper.
- **(b)** Only if its author posts it.

## Names of programs in results: Q464

**Waits:** nothing yet. It matters before the first optimization run (C9).

**Q464: How do agents tell two programs with the same name apart?** In the results of a measurement, agents see the group and the name of each visible program. At least one group has two programs with the same name, from different suites. The numbers are right, because programs are compared by their place in the list. The agent that builds C9 found this on 31 December with a test that printed no names. The coordinator has not repeated it.

- **(a, recommended)** Such a name gets its suite, as in `NAME (Embench)`, but only if a group has the name twice.
- **(b)** Every program of the benchmark gets its suite. This is the same everywhere, but makes each answer longer.
- **(c)** It stays as it is, and agents see the same name twice.

## The report of an optimization: Q469 and Q470

**Waits:** two lines of the report that `vb` makes from the log (C9, `run-optimization`). The rest is being built. [Decided](decisions.md#areas-of-the-optimization-harness) is that the report shows the tokens for the orchestrator's decisions, and the complaints about areas.

**Q469: Which tokens count for the orchestrator's decisions?** The log has the tokens of its whole conversation, and those of each single answer.

- **(a, recommended)** Two numbers: all tokens of the orchestrator, and those of the answers in which it calls `decide`. The second number includes the conversation that such an answer reads from the cache, so it is what these answers cost. It can be too high if one answer does more than decide. Until your answer, only the first number is built. Not checked: what this looks like in a real log, because there is none yet.
- **(b)** Only all tokens of the orchestrator, beside the number of decisions.

**Q470: How does the report find complaints about areas?** Agents report problems with `report_problem`, and choose one of four kinds: specification, rule format, harness, or general.

- **(a, recommended)** A fifth kind for areas, only in the optimization harness. This changes a text for agents, which you see before the merge.
- **(b)** No kind of its own. The report shows all complaints, and somebody has to look for those about areas.

The next one is Q493.
