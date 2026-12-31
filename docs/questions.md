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

The next one is Q358.
