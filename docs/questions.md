# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q599.

**Q596: how does `vb breakdown` show the `combine` rules of an optimization?** `combine` rules change operations before instructions are chosen. Today `vb breakdown RUN/NAME` ends with an error if an optimization has accepted one. So the origins of its rules are never compared with the log, and by [Q574](decisions.md#starting-and-continuing-an-optimization) its result can never be final. The comparison itself works with them. The open part is only the tables with lengths and entries, which are made for rules that choose instructions.

- a) The tables leave them out, and one line says how many there are. Their origins are compared as for all other rules.
- b) They get a row of their own in the tables.
- c) For such an optimization, only the origins are compared, and the breakdown says that the rest is not built.

**Recommended:** a, by the reviewer and the coordinator. It is small, and hides nothing. A row can be added later if the numbers are interesting.

**Source:** tried by the reviewer of #169 with a copy of the first optimization of OpenRISC: "`combine` rules are not allowed here: add_add_imm". The log of the first one of RV32IM has such a rule too.

**Waits:** the merge of the final rules (#169), from the afternoon of 1 January.

**Q597: does the prover itself forget flags that the next instruction does not read?** It is about a second safeguard against a mistake in our own tool. Some instructions of a rule pass a flag to the next one, such as the carry of an addition. Then the compiler must keep them together. It decides this with a list of which instructions read flags. If the list were wrong, other instructions could come in between and change the flag, and the program would be wrong. The prover does not notice this today: it assumes that the flag keeps its value. Only the random tester notices it, because it also runs the instructions in other orders. The lists are right for all eight public ISAs, as far as the tests show.

- a) Yes. Between two instructions, the prover forgets each flag that the next one does not read according to the list. If the instruction reads it after all, the value is unknown, and the rule is not proved.
- b) No. The random tester stays the only safeguard, and the documents say so.

**Recommended:** a, by the reviewer and the coordinator. Then a mistake in the list cannot lead to a proof of a wrong rule in this way. It changes the prover, so it gets a strict review, and all stored proofs are made again, which takes some minutes. Whether proofs get slower is not measured. If something gets clearly slower, you hear the numbers before the merge.

**Source:** the strict review of #163, which tried it: with a deliberately wrong list, the prover accepted three wrong rules, and the random tester refused all three.

**Waits:** nothing. #163 is merged with the documents corrected.

**Q598: does `work_list` show the same warning once for many rules?** The new warning of [Q592](decisions.md#details-of-the-pass-for-combine-rules) says that LLVM replaces an operation before rules see it, so the rule is never used. Many rules of the search get it: 126 on ARM, 94 on Lanai and 28 on OpenRISC with the rules of stage 4. `work_list` shows all warnings each time an agent calls it. That adds about 20,000 to 30,000 characters to each answer on ARM and Lanai. In the run on ARM, these answers had 24,000 to 31,000 characters, and long answers were probably [a reason for its high cost](harnesses.md).

- a) As now: one text for each rule.
- b) One text for all rules with the same reason, with the list of their names.
- c) Warnings only for rules that an agent wrote, and the number of the others.

**Recommended:** b, by the writer and the coordinator. It hides nothing and is much shorter. It is a small change of its own, and you see the new text before the next run.

**Source:** the writer counted the warnings with the rules in `rules/ISA/stage4-ISA`. The size is calculated from about 220 characters for each. The lengths on ARM are in [the analysis of its run](harnesses.md).

**Waits:** nothing now. It should be decided before the next run with an LLM that writes selection rules. Answers about a submission and the optimization harness are not affected.
