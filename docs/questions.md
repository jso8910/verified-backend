# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q117. What does the work list say about an entry that it could not decide?

The list follows the compiler step by step, and gives up after 20 nested or 40 followed rewrites (`crates/rules/src/compiler.rs` on the branch). It then shows a warning, but still says `covered`. The page says that covered means "the compiler can always do it". The review of #29 found this with rules that take 1000 away from a large constant again and again. I checked the code, but did not repeat the example.

- **a. A required entry that could not be decided is open, with this reason (recommended).** The list then never promises too much. `vb generate` also refuses rules that are right but need this many rewrites. None of the hand-written ones do.
- **b. A state of its own, "not decided",** which `vb generate` accepts with a warning. Then a compiler can fail that the list let through.
- **c. It stays,** and the page and `--json` say that such an entry is not certain.

Blocks the merge of #29.

### Q118. When is a crash with very many arguments fixed?

Valid C stops the generated compilers with "Incomplete scavenging after 2nd pass" if a call puts very many arguments on the stack. The review of #29 found it, and #29 does not cause it. I repeated it with main's compiler: on toyshort, a call with 256 `int` arguments works and one with 257 fails. One program with 600 fails on RV32IM, and one with 8,300 on Lanai. The compiler reserves a few slots for moments when no register is free. They lie above the arguments, and then no load or store can reach them without a free register. No rule can solve this. The C standard only promises 127 arguments. The mistake stops the compiler, and gives no wrong program.

It will matter more with [large structures](decisions.md#large-structures-passed-by-value), because an ABI can put a whole structure among the arguments.

- **a. Together with large structures, beside phase B (recommended).** It would then be finished before the first full run with an LLM, as large structures must be. Until then, the documentation names the limit.
- **b. Now, with the internal errors of phase A** (12). This makes phase A longer.
- **c. Later than version 1,** as a documented limit.

Blocks nothing now.

The next one is Q119.
