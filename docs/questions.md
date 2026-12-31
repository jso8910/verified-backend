# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Which entries get an agent after the search: Q316

**Waits:** [the three small runs](next-steps.md#stages). The agent builds everything else meanwhile, and what is decided or as today where an answer is missing.

It is [decided](decisions.md#the-search-inside-a-run) that an open optional entry gets an agent if an instruction does the same only for certain numbers, if the solver did not decide in time, or if a found rule was left out. "Optional" means that LLVM uses other operations if there is no rule. Claude checked the numbers in Q316.1 in the reports of [the run with only the search](harnesses.md#the-run-with-only-the-search).

**Q316.1: Which entries do the small runs work on after the search?** By the decided rule, 26 of the 41 open optional entries on toymin get an agent, and 17 of 28 on OpenRISC. Most are of little use: an example is the minimum of `x` and the largest number, which is `x`. Entries such as `bswap`, `abs` and counting zeros get none, because nothing with one or two instructions fits. But exactly there, an LLM could find something longer. With [the larger patterns](decisions.md#the-search-inside-a-run), only 6 required entries are open on toymin, and none on the five other ISAs.

- **(a, recommended)** The open required entries, and the optional ones for which nothing fits (15 on toymin, 11 on OpenRISC). They are named with `--entries`, which exists already. The decided rule is looked at again after these runs. Nobody knows yet whether a longer rule for them is better than what LLVM does without one.
- **(b)** Only the open required entries, with `--only-required`. This is the cheapest, and the recommendation of the agent that builds this. On toymin, a run would then have only 6 entries.
- **(c)** The decided rule, with mostly trivial entries.

**Q316.2: Does "an instruction does the same only for certain numbers" also hold for a sequence of two?** This matters for 1 open entry on toyshort and 3 on toyflags (counted by the agent, not checked).
- **(a, recommended)** Yes. The answer to agents makes no difference between them either.
- **(b)** No.

**Q316.3: Does an optional entry get an agent if the search did not finish with it?** This happened to none of the open optional entries in the six runs (counted by the agent, not checked).
- **(a, recommended)** Yes if the time was over, because that never means "nothing fits". No if only some candidates could not be compared.
- **(b)** Never.
- **(c)** Yes in both cases.

**Q316.4: Which optional entries get an agent in a run without the search?**
- **(a, recommended)** As today, only those for which the compiler would fail. Nobody knows which of the others can be solved.
- **(b)** All open ones. This costs more.

## When a finished run turns out to have a contradiction: Q317

**Waits:** nothing yet. It is best built together with [Q308](decisions.md#stored-proofs), before the first full run with an LLM.

At its end, a run writes `ISA.rules` and `ISA.proofs`, so that `vb generate` can use its folder without options (pull request 91, not merged yet). If the run is then continued, or proves its rules again, the prover can contradict its earlier proof of a rule. The run ends for good, but the files stay: they still say `proved`, and `vb generate` accepts them. The reviewer of the pull request showed this with a contradiction injected in a test. No real one has happened. For `vb prove`, it is [decided](decisions.md#stored-proofs) that `wrong` is stored at once in this case, with the word `contradicted`. For the files of a run, nothing is decided.

**Q317: What happens to these files?**
- **(a, recommended)** The line of the rule is replaced at once, as for `vb prove`: `wrong` and `contradicted`, so `vb generate` refuses the rule. If only the answer about the stack pointer is contradicted, it becomes `not-sp` and `contradicted`, and the proof stays. The other rules keep their lines.
- **(b)** Both files are removed. This is simpler and stricter, because a mistake in the prover could also concern the other rules. But then it can't be seen in the folder which rule it was, only in the log.
- **(c)** The files stay, and only the evaluation of a run notices it. Then `vb generate` accepts a rule that may be wrong.

## More fixed numbers in the search: Q318

**Waits:** nothing yet. It is best answered before runs whose results count, because it changes what the search leaves open.

For a fixed number in an instruction, the search tries every value of a field with up to 5 bits. For larger fields, it tries only numbers that are [one group of ones or its inverse](search.md#candidates). Lanai shifts right with a negative distance in a field of 16 bits. -16 is tried, so `sext16` was found, but -24 is not, so [`sext8` stays open](harnesses.md#the-run-with-only-the-search), although two instructions are enough. Claude checked this in the result of the run and in the documentation of the search. No other public ISA that was searched has this gap for a required entry. A new ISA could have it.

**Q318: Which fixed numbers does the search try in larger fields?**
- **(a, recommended)** Also all numbers from -31 to 31, on every ISA, because they can be distances or sizes. The time is measured on all ISAs first. If a search takes more than a quarter longer, Claude asks again.
- **(b)** As today. An agent then has to find such a rule. For `sext8`, a rewrite with two shifts is enough.

## Additional register classes in the trial compiler: Q315

**Waits:** nothing yet. It should be answered before runs whose results count. #76 is merged without it, and names the gap.

**Q315: What does `vb trial-rules` do if the trial compiler has a register class that the present rules do not need?** This is the opposite of [Q309](decisions.md#harnesses-for-the-llm). It happens when a rule is removed after LLVM was built: Lanai has 7 classes with all hand-written rules, and 6 without the comparisons. The final compiler would then have only the 6. The programs stay correct, but LLVM could choose other registers in a trial, so its measured cycles could differ a little from those of the final compiler. Nobody has seen yet that this really changes a program. The final measurements use the final compiler, so they are not affected. Source: the author of #76, who tried it with Lanai. Claude has not repeated it.

- **(a)** It accepts this, and only the documentation says so.
- **(b)** It refuses, and LLVM must be built again. A build is then useless as soon as such a rule is removed. This needs more work, because `vb generate --for-trials` keeps old classes on purpose.
- **(c, recommended)** It accepts this, and prints a warning that the cycles may differ from the final compiler.

The next one is Q319.
