# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q596.

**Q594: does an optimization read the logs of all others before it writes its final rules?** It is about a rare case. Optimization B starts with the rules of optimization A. Later, A continues, and the prover contradicts itself about a rule that only A and B have, not the run. B has no files yet, so [Q577](decisions.md#starting-and-continuing-an-optimization) marks nothing for B. At its end, B reads only its own log and the log of the run (Q475). Today's prover proves each rule again first. If it says "proved" this time, B writes the rule as proved, although A's log says that the prover contradicts itself about it.

- a) Before it writes, it reads the logs of all optimizations of the run. If one has a contradiction about a rule that would be written, or cannot be read, it refuses. A start already does the same for the rules of the run (Q483, Q484).
- b) It reads only its own log and that of the run, as `--continue` does today. The documents name the gap.

**Recommended:** a, by the writer and the coordinator. It only refuses more, and costs one reading of the logs. A damaged log of another optimization then blocks the final files until somebody repairs or moves it, as with Q484.

**Source:** read in the code by both (`tell_first` and `Place::tell` in `crates/harness/src/optimization.rs`), not tried.

**Waits:** the merge of the final rules ([Q573 to Q577](decisions.md#starting-and-continuing-an-optimization)), probably from the evening of 1 January. The writer builds everything else first.

**Q595: does the work list check directly that Rust and the solver mean the same by a condition?** The conditions of a rule, such as "the constant is below 2048", are calculated in two ways: in Rust for example values, and by Z3 for all values. If the two ever disagreed, the work list could take a case for impossible that is possible. Today this is noticed only by chance, if a question contains the conditions that exclude each other. The faster work list ([Q580](decisions.md#more-details-of-the-optimization-harness)) asks fewer questions, so this chance gets a little smaller. The coordinator knows of no such disagreement.

- a) No direct check, as now.
- b) Each new condition is calculated for one example value in both ways, without Z3. This has a gap: after a later split, the example can be another one, for which the earlier conditions were never compared.
- c) For one example of each case, all conditions that were not compared for it yet are calculated in both ways. This finds every case that has no values for Z3 although Rust has one, so it is stronger than what we had.

**Recommended:** c, as a small change of its own, by the reviewer and the coordinator. Its cost is not measured. If a list takes more than about 5% longer, you hear the numbers before it is merged.

**Source:** the strict review of #166, and read in `crates/rules/src/paths.rs` by the coordinator.

**Waits:** nothing. #166 is merged without it, because the reviewer finds it not necessary for that.
