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

The next one is Q310.
