# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q595.

**Q594: does an optimization read the logs of all others before it writes its final rules?** It is about a rare case. Optimization B starts with the rules of optimization A. Later, A continues, and the prover contradicts itself about a rule that only A and B have, not the run. B has no files yet, so [Q577](decisions.md#starting-and-continuing-an-optimization) marks nothing for B. At its end, B reads only its own log and the log of the run (Q475). Today's prover proves each rule again first. If it says "proved" this time, B writes the rule as proved, although A's log says that the prover contradicts itself about it.

- a) Before it writes, it reads the logs of all optimizations of the run. If one has a contradiction about a rule that would be written, or cannot be read, it refuses. A start already does the same for the rules of the run (Q483, Q484).
- b) It reads only its own log and that of the run, as `--continue` does today. The documents name the gap.

**Recommended:** a, by the writer and the coordinator. It only refuses more, and costs one reading of the logs. A damaged log of another optimization then blocks the final files until somebody repairs or moves it, as with Q484.

**Source:** read in the code by both (`tell_first` and `Place::tell` in `crates/harness/src/optimization.rs`), not tried.

**Waits:** the merge of the final rules ([Q573 to Q577](decisions.md#starting-and-continuing-an-optimization)), probably from the evening of 1 January. The writer builds everything else first.
