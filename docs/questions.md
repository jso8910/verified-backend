# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

All four are about B1, which begins the longest chain of phase B. Several rules will share [one pseudo-instruction](harnesses.md#time-of-a-trial), LLVM's name for an instruction that is replaced by the real ones later. LLVM only knows its description, and the number of the rule is an operand. Source of all facts: the plan for B1, from reading the code and counting in the generated files. No compiler was built with it yet.

### Q230: how far may a branch reach if several rules share its pseudo-instruction?

**Waits for it:** the first part of B1, as soon as the joint version of phase A is merged, probably this evening.

LLVM asks how far a branch can jump, and names only the pseudo-instruction, not the rule.

**Options:** (a) the shortest reach of all rules that share it. This is always right, but a branch can get longer code than it needs. (b) The reach is part of the description, so rules with another reach share nothing. That gives more descriptions, and LLVM is built again more often.

**Recommendation:** a. With today's rules, both give the same code on all eight ISAs.

### Q231: what belongs to the description?

**Waits for it:** the same.

[The design](harnesses.md#time-of-a-trial) names results, inputs with their registers, constants, changed flags, and which registers must be equal or different. Today's pseudo-instructions also tell LLVM which registers the rule reads, whether it loads or stores, other effects, and whether it is a branch.

**Options:** (a) all of these belong to it too. (b) Only the list of the design.

**Recommendation:** a. Otherwise LLVM could move or remove an instruction wrongly.

### Q232: what kind of file does the trial build read?

**Waits for it:** only the second part of B1.

**Options:** (a) a small library, compiled from the same generated C++ table that the final compiler uses. It needs no new format and about 60 lines (estimate). Compiling it took 1.6 seconds for RV32IM and 2.5 for ARM for each set of rules (measured). Loading it was not tried. (b) A text file in JSON. Reading it takes nearly no time, but it needs about 250 lines (estimate), and a second way to read rules that must agree with the first one.

**Recommendation:** a, because the trial build then uses exactly the same table as the final compiler.

### Q233: which tests does the first part of B1 need before its merge?

**Waits for it:** the merge, probably tomorrow.

The final compiler should give exactly the same code as before, because only the way it notes a rule changes. That can be checked directly: build it before and after, and compare the assembly of Embench and our C programs byte by byte, on all eight ISAs, at two levels. No simulator is needed. Estimated: a few minutes, besides building LLVM.

**Options:** (a) this comparison, the complete `cargo test`, and `mc` on ARM, which has the most pseudo-instructions. `mc` on the other seven runs after the merge. If the comparison finds a difference that is not explained, the normal rule holds for that ISA. (b) The normal rule: `mc` on three ISAs before the merge, and on the other five after it.

**Recommendation:** a. The comparison sees more than `mc` on three ISAs, and takes less time.

### Q234: does a proved "never writes the stack pointer" survive a repetition that times out?

**Waits for it:** nothing. The code does (a) now.

A [stored proof](decisions.md#stored-proofs) also says whether the rule never writes the stack pointer. If `vb prove --again` repeats the proof and runs out of time, the answer becomes "unknown", and this part is forgotten too. The rule is then refused until it is proved again. Source: the author's report, from the code and its tests.

**Options:** (a) as now. (b) Keep the whole old proof. Then a proof that somebody wrote into the file by hand would also stay, if the solver never decides this rule.

**Recommendation:** a. Nothing wrong can happen, and it only costs another try.

### Q235: may proofs about an unseen ISA be stored in a file?

**Waits for it:** nothing until somebody writes rules for such an ISA. **Only the designer's own message in the coordinator's chat counts for this one.**

Now `vb prove` only prints its answers for an unseen ISA, and stores nothing.

**Options:** (a) keep it so until a run needs more. (b) A file in the protected folder that begins with the warning. This changes the format of the file.

**Recommendation:** a.

### Q236: may the prover tell the solver directly which registers a value cannot have?

**Waits for it:** nothing yet. It would be a small change with its own review, after the joint version of phase A.

The prover says which registers an operand can have: "register 0, or 1, or ... or 14". It follows that it is not register 15, ARM's program counter, but the solver does not use that early enough. The change says it once more in its own words: "not register 15". This follows from what is there already, so no additional rule can be proved wrongly by it.

Source: measured by the agent that builds the search, in a trial copy on a busy computer, one run each. 30 ARM multiplications by a constant, which had no answer after 60 seconds, are proved in 0.3 to 0.4 seconds. All 636 hand-written rules keep their answers, except one of Lanai that was unknown and is now proved. The total time stays about the same. Not tried: the other tests of the prover, and other wrong rules.

**Options:** (a) yes. (b) No, these 30 stay undecided.

**Recommendation:** a.

The next one is Q237.
