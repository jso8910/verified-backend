# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q235: may proofs about an unseen ISA be stored in a file?

**Waits for it:** nothing until somebody writes rules for such an ISA. **Only the designer's own message in the coordinator's chat counts for this one.**

Now `vb prove` only prints its answers for an unseen ISA, and stores nothing.

**Options:** (a) keep it so until a run needs more. (b) A file in the protected folder that begins with the warning. This changes the format of the file.

**Recommendation:** a.

### Q237: what happens to "this rule writes the stack pointer" if the repeated proof runs out of time?

**Waits for it:** the merge of the stored proofs, which is part of the joint version of phase A, from about noon on 30 December. **This asks Q234 again,** because what I wrote there was incomplete. I wrote that nothing wrong can happen with (a).

A stored proof also says whether the rule never writes the stack pointer. If two proofs of the same rule disagree about this, the file keeps the "no", so that the contradiction is not lost. The review found a way to lose it (tried on a rule of ARM, with a "no" that the reviewer had written into the file by hand):

1. The file says "no".
2. The proof is repeated and runs out of time. As decided in Q234, the "no" is forgotten.
3. The next proof says "yes". The file now says "yes", and nobody hears that there was a contradiction.

A plain `vb prove` right after the contradiction also passes without a message.

**Options:** (a) As decided in Q234, and the documentation says what can get lost. (b) Keep the whole old answer. Then an answer that somebody wrote by hand stays too. (c) Forget the proof, but keep the "no", as a new form in the file: "unknown, and it writes the stack pointer". `vb prove` fails as long as the "no" is there.

**Recommendation:** c. The "no" then stays until the rule, the prover, the specification or Z3 changes, as decided in Q214. It changes the form of the file, which is not in use yet.

### Q238: is a contradiction stored at once if `vb prove` stops before its end?

**Waits for it:** the same as Q237.

If a repeated proof finds that a "proved" rule is wrong, `vb prove` says so, and stores "wrong" at its end (Q214). If the solver gives an answer that must not happen, `vb prove` stops and stores nothing (Q213). If both happen in one run, or somebody stops the run, the file still says "proved", and the next run accepts it. Source: the reviewer tried it by stopping the program, with a "proved" written by hand.

**Options:** (a) As now, and the documentation says so. (b) Store "wrong" at once, then go on with the other rules. (c) Store after each rule.

**Recommendation:** b. It is a small change, and it only does something in this rare case.

The next one is Q239.
