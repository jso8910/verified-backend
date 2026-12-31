# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## An answer about the stack pointer that was only "not supported": Q319

**Waits:** the end of a run after a contradiction ([Q308](decisions.md#stored-proofs)), which is being built now. It is needed before the three small runs.

For each rule, the prover is also asked whether its result may be in the stack pointer. If the prover does not support a question, it answers "no", to be safe. The log of a run then says "no" as well, and not why. Claude checked this in the code (`for_stack_pointer` in `crates/prover`). If the run is continued with a newer version of the tool, which supports more, the same rule could get "yes".

**Q319: Is "not supported" and then "yes" a contradiction that ends the run for good?**
- **(a)** Yes. This is simple, and needs nothing new in the log. But a run that cost money could then end although the prover made no mistake. The agent that builds this recommends it.
- **(b, recommended)** No. Only an answer "no" with an example that the prover found counts. The log gets a new field for this. If an older log does not have it, the run ends, to be safe.

## How the 10 minutes for a pattern are counted: Q320

**Waits:** [the limit itself](decisions.md#the-search-inside-a-run) (Q311), which is being built now. Without an answer, the small runs could start without this limit: it would have changed nothing in the runs with only the search.

**Q320.1: Which time counts?**
- **(a, recommended)** The times of the solver for all proofs of the pattern, added up. The numbers in Q311 were counted like this. Waiting between proofs does not count. But a busy computer still makes each proof slower, as with the limit for one rule.
- **(b)** The time that passes from the first proof to the last. Then other work of the search counts too.
- **(c)** Processor time. It should depend least on how busy the computer is. But the limit for one rule works differently, and nobody has checked how well this can be measured for the solver.

**Q320.2: What happens to the proof that runs when the 10 minutes end?**
- **(a, recommended)** It goes on until its own limit, and no new one starts. So a pattern can take up to one limit longer, 60 seconds by default.
- **(b)** It is stopped.

## Many larger patterns on an ISA: Q321

**Waits:** the run with only the search on ARM, and any later run there. The other ISAs do not need it.

It is [decided](decisions.md#the-search-inside-a-run) that a run takes the rules for larger patterns, and that you are asked again for ARM, because it has [2,106 of them](search.md#larger-patterns-and-sequences). The other seven ISAs have 9 to 50 (from the reports of their runs with only the search). The tool must not know any ISA by its name, so it needs a rule for this. Whether ARM takes them is a later question, when the search there is measured.

**Q321: What does a run do if there are very many?**
- **(a, recommended)** Above a limit, which is a setting (200 at first), it stops after the search, says how many there are, and waits for an option that says "take them" or "leave them out". So nothing happens silently.
- **(b)** Above the limit, it takes only those that cover an entry which would be open otherwise. Then no option is needed, but useful rules are left out.
- **(c)** It always takes all of them, on ARM too.

The next one is Q322.
