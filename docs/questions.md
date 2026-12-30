# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q246: how does a file with stored proofs say that a rule has a contradiction?

**Waits for it:** the merge of the stored proofs, which is part of the joint version of phase A, from about noon on 30 December.

`vb prove` must fail each time while there is a contradiction (Q214). But the file cannot show one. If two proofs disagree about the stack pointer, the file afterwards says "proved, and it writes the stack pointer", exactly like a normal rule that writes it. So a plain `vb prove` passes. Source: the author read and checked this in the code of the branch (`crates/proofs/src/file.rs`).

**Options:** (a) A word of its own in the line of the rule, `contradicted`. It stays until the rule, the prover, the specification or Z3 changes, and `vb prove` fails and names the rule. `vb generate` still accepts the rule if its proof stays (Q245), and treats it as one that writes the stack pointer. (b) No new word, and `vb prove` asks the solver again about each rule that writes the stack pointer, which takes 14 seconds for all eight ISAs. The alarm is lost if the solver then says "it writes it" again. (c) As now, and the documentation says so. This does not do what Q214 says.

**Recommendation:** a.

### Q247: does "it writes the stack pointer" also stay if the repeated proof ends with another problem than the time?

**Waits for it:** the same as Q246.

Q237 decided this only for a proof that runs out of time. The same contradiction could get lost if the repetition ends with an error, or with "not supported". Source: the author read this in the code, and has not seen it with a real rule.

**Options:** (a) It stays in these cases too. (b) Only after a timeout, and the documentation says so.

**Recommendation:** a. The reason is the same, and so is the code.

### Q248: how many values does a store for stack frames need after it has read the stored value?

**Waits for it:** `frame-values` ([#55](https://github.com/jso8910/verified-backend/pull/55)), which is part of the joint version, from about noon on 30 December.

A rule for stack frames may need at most three new values at once. For a store, Q228 decided how they are counted. That count is still too low: two rules that it accepts with exactly three make the generated compiler stop with "Cannot scavenge register without an emergency spill slot!". Source: the author tried both with a compiler built for toyshort, 9 and 4 of 40 test functions. One of the two copies the stored value into a new register with the last instruction that reads it.

**Options:** (a) After the last read of the stored value, count all new values that are in use at the same time, plus one for the register of the stored value. Before that, nothing changes. Both rules then need four and are refused. The author read in LLVM's source that this is enough, and is testing rules at the limit. (b) A fourth place on the stack in every function that may need one. Not tried, and it costs memory. (c) Leave the count, and document that such a rule can stop the compiler.

**Recommendation:** a. It never gives a wrong program either way, but with (a) the agent hears about the problem at once, and not somebody who compiles a program later.

The next one is Q249.
