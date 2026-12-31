# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## The first run before the draw: Q307

**Waits:** the start of the first full run with an LLM, if the ten new programs are not merged by then.

**Q307: What does "the list of benchmark programs is fixed" mean while [the ten new programs](decisions.md#more-programs-for-the-benchmark) are still being added?** The first full run [may start before the draw](decisions.md#test-programs) if the list is fixed. The draw waits until these programs are merged and measured. A program joins only if it runs on all eight ISAs, so one of them could still turn out not to work.

- **(a, recommended)** The names and groups of the ten programs are fixed before the run, and adding and measuring them may go on during it. If one does not work on all ISAs, you decide what happens, without knowing any result of the run on benchmark programs. vb-advisor reads your decision this way too.
- **(b)** All ten programs are merged and measured before the run starts. Then only the draw itself can be missing, and the run probably starts later.

## Contradictions after a run continues: Q308

**Waits:** nothing yet. It should be built before the first full run with an LLM.

**Q308: What happens if the prover gives two different answers about the stack pointer in one run?** Example: a run asks whether the result of a rule may be in the stack pointer, and the solver says "no", with an example. Then the run stops and continues, all rules are proved again, and the same prover says "yes". One answer must be wrong, so the prover has a mistake. Today nobody notices, and only the log has both answers. The same case is decided for [`vb prove`](decisions.md#stored-proofs) (`contradicted` in the file, Q214 and Q246), and a run already [ends for good](harnesses.md#the-search-runs-first) if a rule is wrong that was proved before. Source: the author of `run-proofs`, from `Rules::restore` in `crates/harness/src/proved.rs`. Claude checked the decisions, but not the code.

- **(a, recommended)** The run ends for good, as after the other contradictions in a run, and you hear about it. It is a small piece of its own, because the log must also say which version of the prover gave each answer.
- **(b)** The run goes on. "No" stays, so the rule is used safely, and the file with the proofs says `contradicted`.
- **(c)** Nothing is built in the run. The evaluation afterwards finds it in the log.

The next one is Q309.
