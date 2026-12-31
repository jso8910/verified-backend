# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Small changes after the three runs: Q347 to Q349

**Waits:** nothing yet. Needed before [stage 4](next-steps.md#stages), the runs on the four real ISAs. The facts are from the logs of [the three small runs](harnesses.md#the-three-small-runs), and the code was checked.

**Q347: May the prompt say that a rule writes each name only once?** Four of six refusals had this reason. The new line, below the one about `$dst` in `prompts/selection/agent.md`:

> - Each name is written only once, also `$dst`. Use a new name for each value in between, even if you do not need the old one any more.

- **(a, recommended)** Yes.
- **(b)** No. The refusal explains it, and costs one more try.

**Q348: What happens to the wrong warning "it is never used"?** The check looks only at the pattern itself (`why_hidden` in `crates/rules/src/compiler.rs`). So it calls `(load8u $a)` unused, although it is needed when an offset does not fit.
- **(a, recommended)** The tool warns only if the work list stays as good without the rule. This is the check that `remove_rule` already does. It takes some time for each rule with a warning, which must be measured first.
- **(b)** Only the text changes: "it may never be used", and the prompt says that a refused removal is fine.
- **(c)** Nothing changes. The refusal protects the rules.

**Q349: What about Claude Code's limit in dollars?** Six of nine Haiku agents wrote that 0.50 dollars is tight. Each of the nine cost at most 1.7 cents, and nobody gave up an entry because of it.
- **(a, recommended)** Nothing changes now. It did no visible harm, and the prompt already explains it. Look at it again after stage 4.
- **(b)** The limit that Claude Code gets is higher, such as 5 dollars, and only the count of tokens in our tool ends the run. Then the safety net is weaker.

## Areas: Q350 to Q352

**Waits:** the merge of the areas (#104), since 30 December, 22:55. No run uses them yet. The first two cases were seen in tests of the reviewer, the third follows from a list of decisions that such a test printed. The rules so far are in [decisions](decisions.md#areas-of-the-optimization-harness) (Q288, Q330, Q341, Q342).

**Q350: The orchestrator allows an idea of agent B for `sub`. May B then also replace or remove a `sub` rule of agent A without another question?** Q341 says that the orchestrator decides about this. But the orchestrator also decides only once for each idea and outermost operation, so one answer now covers both.
- **(a, recommended)** No. An answer covers only the rules that the idea adds, and rules of its own author. Changing somebody else's rule that fits no list is a question of its own, once for each idea and old rule.
- **(b)** Yes, as it is built. Fewer questions, but the orchestrator may not know that it also gives away A's rule.

**Q351: The orchestrator refused an idea for `sub`. May the author still change or remove their own `sub` rule under this idea?** This can happen since Q344: a refused rule is accepted because another rule needs it, and then belongs to its author.
- **(a, recommended)** Yes, the author comes first: for removing the rule, and for a new version with the same outermost operation.
- **(b)** No, as it is built. Then the author can't clean up under this idea.

**Q352: May an author's rule that the orchestrator never saw bring a needed rule of another area with it?** Q330.2 allows it for rules that the orchestrator allowed. Here, the author's rule was accepted only because another one needed it (Q330.1). Later its author replaces it, and the new version needs one more rule.
- **(a, recommended)** Yes, as it is built. The server checks each time that the rule is really needed.
- **(b)** No. Only rules that fit the list or that the orchestrator allowed may bring others.

## The stochastic search: Q353

**Waits:** nothing. The trial that you approved is finished.

**Q353: Do we build any of it?** The program finds correct sequences: all 50 best ones were proved. In 30 to 60 seconds for each entry, mostly with one seed, it solved 14 of 43 open entries of toymin, 8 of 24 of Lanai, 9 of 34 of RV32IM and 3 of 28 of OpenRISC. But it misses short ones, such as `load16s` on toymin with three instructions, and some results are poor, such as 44 cycles for `maxs` on RV32IM. It made 17 of 40 known rules cheaper, but 13 of these come from test rules that are wasteful on purpose. These runs are too short to say what more time would find.
- **(a, recommended)** Not now, and never in the normal search. The branch stays. In phase C, one longer run with several seeds shows whether it is useful for making known rules cheaper. Then you decide again.
- **(b)** Build it for making known rules cheaper, without the longer run.
- **(c)** Drop it.

## Names of options for the search: Q354

**Waits:** the merge of the limits of the search (Q311, Q321), from about 31 December, 1:00.

**Q354: Are these names right?** You have decided what the options do, but not their names. Both belong to `vb run search` and `vb run selection`:
- `--pattern-seconds N` is the solver's time for all proofs of one pattern together (Q311). The default is 600.
- `--larger-rules take`, `leave-out` or a number says what happens with very many rules for larger patterns (Q321). With a number, the run stops and waits if there are more. The default is 200.

The commands `vb find-operations` and `vb work-list` get no option for this, and always use 600 seconds.
- **(a, recommended)** Yes, keep all of this.
- **(b)** Other names, or also an option for the other two commands.

## Contradictions of the prover in a run: Q355 to Q357

**Waits:** the last part of [#107](https://github.com/jso8910/verified-backend/pull/107), from about 31 December, 1:00. Needed before the first full run with an LLM. None of these cases has ever happened in a real run. The reviewer found them. The decisions so far are Q246, Q308 and Q317 in [stored proofs](decisions.md#stored-proofs).

**Q355: In a run, the prover calls a rule wrong. Later, somebody submits the same rule again, and it is proved. Does the run end for good?** This can happen after a run continues with another version of the prover. Q308 decides it only for answers about the stack pointer. Today, nothing compares the two answers (read in the code, not tested).
- **(a, recommended)** Yes. The run compares every new answer with all earlier ones in its log about the same rule. One of the two answers must be a mistake of the prover.
- **(b)** No. Only rules that the run still has are compared, when it continues.

**Q356: A run ended because a newer version of the prover contradicted an older one. Somebody then runs `vb prove` with the newer version on the files of this run. Does the file keep the word `contradicted`?** With Q246, it goes away when the prover changes. So `vb generate` then accepts the rules of a run that ended for good (tested).
- **(a, recommended)** The word stays in files of a run, also with another version. The evaluation of a run also refuses a log with a contradiction.
- **(b)** The word goes away as now, and only the evaluation refuses such a log.

**Q357: The contradiction is about a rule that is in the run's file under another name, or not at all. What happens?** Today the file stays as it is, and nobody is told (tested).
- **(a, recommended)** The message says that the file does not have this rule. If the same rule is there under another name, it is marked too.
- **(b)** Only the message says it.
- **(c)** Like (a), and the files of all other runs are searched for the same rule too.

## The compiler pass for `combine` rules: Q358 to Q365

A planner prepared this part of step 6. It read the code, but built nothing. The decisions so far are in [combining](decisions.md#combining-). Every recommendation is Claude's.

**Needed soon** (about 31 December, 3:00, for the piece that applies the rules): Q358 to Q360.

**Q358: May a `combine` rule change how the address or the value of a `volatile` access is calculated?** The access itself always stays the same one, with the same size, because [the proof demands it](prover.md). Selection rules and `rewrite` rules already do this.
- **(a, recommended)** Yes. Otherwise code for registers of devices gets no better addresses.
- **(b)** No. The pass leaves such accesses alone, as some of LLVM's own rules for loads do.

**Q359: What does the pass do with an access that has less alignment than the ISA requires?** This should never happen in a program from C, because an earlier pass splits such accesses (`needsSplit` in `LegalizerInfo.cpp`). A proof for such an ISA assumes the right alignment.
- **(a, recommended)** It checks, and leaves the access as it is.
- **(b)** The compiler stops with an internal error.
- **(c)** Nothing checks it, and only tests look for the case.

**Q360: May a rule change a part of a stack address, such as the `+ 8` in "local variable + 8"?** Today, instruction selection puts such an offset directly into the load or store. After a change by a rule, it might not find it any more.
- **(a, recommended)** No. The whole address counts as one operand.
- **(b)** Yes, like every other addition.

**Needed later:** Q361 to Q364 when the pass compares costs, and Q365 in the last piece.

**Q361: A value is used in several places. What does the pass compare before it changes something?** Example with invented costs: a shift costs 2, an addition 1, and "shift and add" 1. `a + (b << 1)` and `c + (b << 1)` cost 2 together. If the pass looks only at the shift, it can turn it into something that costs 1, and then the program costs 3.
- **(a, recommended)** The sum of the value itself, if it stays, and of everything that uses it.
- **(b)** A shared value alone, without its uses. This is faster, but makes the mistake above.
- **(c)** It never changes a value that is used several times.

**Q362: An ISA has no multiplication instruction. Does a rule that makes `x * 5` from a shift and an addition work there?** An earlier pass has already made a call of a library function from the multiplication, so the new pass never sees it.
- **(a, recommended)** Not in this part of the work. The tool says that the rule has no effect, and the documents name it.
- **(b)** Such rules also run before that earlier pass. This is a part of its own, because values there can have other sizes than 32 bits.

**Q363: A rule makes an operation for which no selection rule exists. Who notices?** Without a check, the compiler can fail later.
- **(a, recommended)** Both: `vb generate` refuses the rule, and the pass makes no step to an expression whose cost it does not know.
- **(b)** Only the pass. Then nobody notices a rule that is never used.
- **(c)** Only `vb generate`.

**Q364: Several `combine` rules fit. Which one is taken, and do the random tests look at the costs?** For random tests, it is decided that they choose among all rules that fit, but not whether costs count.
- **(a, recommended)** First LLVM's own rules, then ours: the one with the cheapest result, then the order in the file. The random tests ignore costs, up to a small number of steps for each function, so that they try all rules.
- **(b)** The first one in the file that makes the code cheaper. The random tests also take only those. This is faster, but tests many rules never.

**Q365: Where does a run write that it switches off one of LLVM's rules, and where does this hold?** It is decided that it needs a written reason, and holds only for this ISA and run.
- **(a, recommended)** A line in the rule file, with the name and the reason. It holds only in the pass where our rules work too.
- **(b)** The same line, but LLVM's rule is switched off in the earlier pass too.
- **(c)** A file of its own.

One more question comes after a measurement: how many steps the pass may make in one function.

## The ten new programs in the short tests: Q366

**Waits:** the merge of the ten new benchmark programs, from about 31 December, 0:30, and after it the draw of the hidden half.

**Q366: Which of the ten new programs run in the short version of `mc`?** [The decision](decisions.md#order-of-the-work-and-long-tests) names only GCC's tests and TACLeBench. The times are those of the simulator on the server, without compiling and QEMU, calculated from the log of a complete run.
- **(a, recommended, built like this)** All ten at `-O2` on every ISA. Each other level runs on only one ISA, by the same rule as for the other programs. This takes about 2 minutes on the slowest ISAs, and 7.5 minutes for all eight together.
- **(b)** The four longest (CMSIS-DSP, CMSIS-NN, micro-ecc and Monocypher) also take turns at `-O2`. This takes 3 to 4 minutes for all eight, but finds a mistake in them later on most ISAs.
- **(c)** All programs at every level: 21 minutes for all eight.

The next one is Q367.
