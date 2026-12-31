# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Contradictions after a run continues: Q308

**Waits:** nothing yet. It should be built before the first full run with an LLM.

**Q308: What happens if the prover gives two different answers about the stack pointer in one run?** Example: a run asks whether the result of a rule may be in the stack pointer, and the solver says "no", with an example. Then the run stops and continues, all rules are proved again, and the same prover says "yes". One answer must be wrong, so the prover has a mistake. Today nobody notices, and only the log has both answers. The same case is decided for [`vb prove`](decisions.md#stored-proofs) (`contradicted` in the file, Q214 and Q246), and a run already [ends for good](harnesses.md#the-search-runs-first) if a rule is wrong that was proved before. Source: the author of `run-proofs`, from `Rules::restore` in `crates/harness/src/proved.rs`. Claude checked the decisions, but not the code.

- **(a, recommended)** The run ends for good, as after the other contradictions in a run, and you hear about it. It is a small piece of its own, because the log must also say which version of the prover gave each answer.
- **(b)** The run goes on. "No" stays, so the rule is used safely, and the file with the proofs says `contradicted`.
- **(c)** Nothing is built in the run. The evaluation afterwards finds it in the log.

## Register classes and the trial compiler: Q309

**Waits:** the last piece of [the trial compiler](decisions.md#harnesses-for-the-llm) (#76), and so its first use in a run.

**Q309: What does `vb trial-rules` do if the new rules need a register class that the trial compiler was not built with?** The trial compiler reads rules from a small library, so that LLVM is not built again. But rules can also add a register class, for example "all registers that both instructions can use". The final compiler then has this class, and the trial compiler does not. The review showed with `llvm-tblgen` that an extra class can change LLVM's table for counting how many registers are in use. That could change which registers LLVM chooses, and so the measured cycles. It did not show that the code of a program really changes. The programs would still be correct. In all sets of rules that were compared, on all eight ISAs, both compilers have the same classes. Source: the review of #76, point 3. Claude has read it, but not repeated it.

- **(a, recommended)** It stops and says that LLVM must be built again, as it already does for a new pseudo-instruction. With the rules of today this would never happen, as far as the reviewer could calculate.
- **(b)** Nothing changes, and the documentation names the possible difference.
- **(c)** It goes on, and the comparison of the two compilers also gets a set of rules with such a class. It then shows whether the code differs, but only for this set.

## Larger patterns in a run: Q310

**Waits:** the first full run with an LLM, because the search decides what is left for the agents.

**Q310: Does a run also take the proved rules for larger patterns?** Today it takes every rule for one operation, and only counts the larger ones ([decided](decisions.md#the-search-inside-a-run), Q268). An example is `load32 (add $a #c)`, one instruction that adds and loads. [The run with only the search](harnesses.md#the-run-with-only-the-search) shows the effect. I gave its rules together with the larger patterns to `vb work-list`:

| ISA | Larger patterns | Required entries covered now | With them |
|---|---|---|---|
| toyshort | 18 | 43 of 54 | 54 |
| toymin | 9 | 44 | 48 |
| toymixed | 18 | 50 | 54 |
| toyflags | 11 | 50 | 54 |
| RV32IM | 15 | 50 | 54 |
| OpenRISC | 12 | 50 | 54 |

The entries that they cover are mostly about storing and loading near the stack pointer. No optional entry is covered in addition. Without them, an LLM pays for rules that the search has already found and proved. With them, no required entry is left for the LLM on five of the six ISAs, so a run there only shows what it does with optional entries. Nobody has measured how the larger patterns change the speed of the compiled programs.

- **(a, recommended)** All of them, proved a second time like the others. **ARM is asked again:** it had [2,106 of them](search.md#larger-patterns-and-sequences), and [checking many rules together is slow](harnesses.md#the-run-with-only-the-search).
- **(b)** Only those that cover an entry which is open without them. This also works for ARM, but the compiler then lacks good rules that the search already has.
- **(c)** None, as now. They stay a number in the report, and the LLM finds these rules itself.

**Q311: How much time do all proofs of one pattern get together?** The limit is [decided, and the number is not](decisions.md#the-search-inside-a-run). In the run, with 60 seconds for each proof, the slowest pattern with an answer for everything needed 105 seconds (`mul $a #c` on RV32IM, added up from the second proofs). On OpenRISC, the same pattern has 8 rules without an answer, which use up about 8 minutes. On ARM, it [took 33 minutes](search.md) with single instructions alone.

- **(a, recommended)** 10 minutes. This would have changed nothing in the six runs, and stops the case on ARM.
- **(b)** 5 minutes. It would have stopped the search for this pattern on OpenRISC, perhaps before it found all of the rules that it has now.
- **(c)** No limit for now.

## Unused functions in the benchmark: Q312

**Waits:** the last measurement of the lengths of the programs, and so the draw of the hidden half. Porting the ten new programs goes on.

**Q312: Does the linker leave out functions that a benchmark program never calls (`--gc-sections`)?** We count the size of the whole `.text` section, and today everything stays in. This matters more with the new programs, because they are libraries: Monocypher has 111 KB on RV32IM (measured by the agent that adds it), and its test uses only a part. Usual embedded projects leave unused functions out: [Embench's own instructions](https://github.com/embench/embench-iot/blob/master/doc/README.md), [Arduino](https://github.com/arduino/ArduinoCore-avr/blob/master/platform.txt) and [the Raspberry Pi Pico SDK](https://github.com/raspberrypi/pico-sdk/blob/master/src/rp2_common/pico_standard_link/CMakeLists.txt) have this option (checked on 30 December 2026). Our compiler is already called with `-ffunction-sections`, which it needs.

- **(a, recommended)** Yes, for all programs. The numbers for size then say something about code that is used. Sizes measured before are not comparable any more.
- **(b)** No. Size also counts code that never runs.

## A faster check of a whole rule set: Q313

**Waits:** the merge of `faster-list`, which should come before the first full run with an LLM.

**Q313: May the work list skip a solver question if an example already gives the answer?** The list warns about rules that are never used, because earlier rules take all of their cases. Today the solver is asked about this for nearly every rule. With the 767 rules of the search on toymixed, that is about 99% of the solver's time: 17.4 seconds, and 1.3 seconds with the change (measured by the agent that builds it). The change: our code tries the example constants of the rule first. If one of them fits this rule and no earlier one, the rule is clearly used, and the solver is not asked.

The answers stay the same, but two things are different (read in the code, not seen in a run):

- **A question that is skipped cannot run out of time.** Today, this gives no list at all.
- **A comparison happens less often.** When the solver answers, the code also checks that its example means the same in our own code, and stops with an error if not. Skipped questions do not get this check. It concerns only the conditions of rules, not their proofs.

Options:

- **(a, recommended)** Skip them, and a test still asks all questions for the hand-written rules of all eight ISAs, so that the comparison keeps happening there.
- **(b)** Skip them only while a run checks submissions. `vb work-list` and `vb generate` ask everything as now, so they stay slow with many rules.
- **(c)** Skip nothing, and look for another way. None is known yet.

## Details of the tool `compile`: Q314

**Waits:** the tool `compile`, which is needed before the first full run with an LLM. The agent builds everything else meanwhile.

What the tool does [is decided](decisions.md#details-of-the-selection-harness) (Q266, Q267). These seven details are open. The numbers in 2, 6 and 7 come from the agent that builds it, and Claude has not checked them again.

**Q314.1: What happens while required entries have no rule yet?**
- **(a, recommended)** It compiles anyway, and shows the compiler's error with the function that needs the missing rule. If the generator refuses the whole set, the answer says why.
- **(b)** It refuses until all required entries are covered.

**Q314.2: When is LLVM built for a run for the first time?** Each run has a build of its own, because its instructions are its own.
- **(a, recommended)** At the start of the run, after the search. Then the first agent that needs it seldom waits.
- **(b)** At the first call of `compile`. A run in which nobody calls it then needs no build.

**Q314.3: What do the numbers cover?** A program is linked with our small C library and with functions for division and floating-point numbers.
- **(a, recommended)** Size and executed instructions are those of the whole program. The lists of rules and functions cover only the program's own file.
- **(b)** Everything covers the whole program. The lists get long, and are nearly the same for each program.

**Q314.4: What if the assembly of a function has more than 100,000 characters?**
- **(a, recommended)** The answer shows the beginning, and says how many lines are missing.
- **(b)** It refuses.

**Q314.5: What happens if a compiled program gives a wrong result, although all of its rules are proved?** The tool compares the output with that of the same program on this computer, as our tests do. A difference means a mistake in our tool, perhaps in the prover.
- **(a, recommended)** The run stops and names the program, as it does when [random inputs contradict a proof](decisions.md#details-of-the-selection-harness). It can continue later. If the compiler only stops with an internal error, the agent hears that this is no mistake of its rules, the log marks it, and the run goes on.
- **(b)** The run also goes on after a wrong result, and the log marks it. This was the proposal of the agent that builds the tool. More work may then be paid for that nobody can use.

**Q314.6: How long may a build of LLVM take?** Waiting for a free place does not count.
- **(a, recommended)** Two hours. This is a guess and not measured. After a failure, it is only tried again with other rules.
- **(b)** Another limit.

**Q314.7: Is the build deleted when the run has ended for good?** One has 0.7 to 1.1 GB.
- **(a, recommended)** Yes. The generated files and the rules stay, so it can be built again.
- **(b)** No.

The next one is Q315.
