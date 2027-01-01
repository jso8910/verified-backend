# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q598.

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
