# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q594.

**Q593: which copies count for the new order of rules?** Since Q591, a rule that overwrites more of its operands is worse. The normal case is clear: `rd=$a -> $dst` overwrites `$a`, and LLVM copies it first if the program still needs it. In three rare cases, the copy is always necessary:

1. The rule is one pseudo-instruction, LLVM does not know that the operand and the result share a register, and our own code makes the copy.
2. The result is in a fixed register: `$a -> r5`.
3. The instruction overwrites a fixed register that the rule also reads, such as `rd=sp -> $dst`. This is no operand `$x` of the rule.

- a) All three count, one for each old value.
- b) 1 and 2 count, and 3 does not, because the decision speaks of operands.
- c) Only operands count that LLVM itself may have to copy, so none of the three.

**Recommended:** a. The reason for Q591 is that a copy costs a cycle, and the cycles of a rule do not include these copies (the writer read this in `Rule::cost_with`, and the coordinator read only its beginning). With b or c, a rule that always copies can look better than one that only sometimes does. The writer counted: none of the 4,917 rules of stage 4 has one of the three cases. Of the hand-written rules, only `select_product` on ARM has one (the first). So the answer mostly matters for later rules.

**Waits:** the merge of the new order, and with it the new search on Lanai and ARM, from about the afternoon of 1 January. The writer builds a until then, and another answer is a small change.
