# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q248: how many values does a store for stack frames need after it has read the stored value?

**Waits for it:** `frame-values` ([#55](https://github.com/jso8910/verified-backend/pull/55)), which is part of the joint version, from about noon on 30 December.

A rule for stack frames may need at most three new values at once. For a store, Q228 decided how they are counted. That count is still too low: two rules that it accepts with exactly three make the generated compiler stop with "Cannot scavenge register without an emergency spill slot!". Source: the author tried both with a compiler built for toyshort, 9 and 4 of 40 test functions. One of the two copies the stored value into a new register with the last instruction that reads it.

**Options:** (a) After the last read of the stored value, count all new values that are in use at the same time, plus one for the register of the stored value. Before that, nothing changes. Both rules then need four and are refused. The author read in LLVM's source that this is enough, and is testing rules at the limit. (b) A fourth place on the stack in every function that may need one. Not tried, and it costs memory. (c) Leave the count, and document that such a rule can stop the compiler.

**Recommendation:** a. It never gives a wrong program either way, but with (a) the agent hears about the problem at once, and not somebody who compiles a program later.

The next one is Q249.
