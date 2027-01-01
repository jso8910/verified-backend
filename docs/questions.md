# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q593.

**Q589, second part: may a test allow exactly one kind of undefined value?** The merge of [the better check of flags](decisions.md#what-llvm-asks-about-the-processor) (Q559 c) waits for this, and no run. The first part is decided: the check holds for every operand that has names. It learns from the ISA description that some of Lanai's loads and stores read no carry flag. LLVM's description of such a load lists the carry flag for all operators. If nothing has set the flag before, LLVM's own checks should require the mark `undef` for it (read in LLVM's source, not tried). But in the machine code of all test programs, [our test](testing.md) refuses every `undef`, because proved rules rely on the fact that no instruction reads an undefined value. So 24 of Lanai's 60 `mc` tests fail with the better check at the moment. All failures that the author saw are of this kind, but what comes after that point in these tests is not tested yet.

- a) (recommended) The test allows only this: the mark `undef` for a flag, in an instruction whose printed operator reads no flag according to the ISA description. Every other `undef` still fails, also this one in an instruction that adds with carry. So the test also checks that these marks are right, and two deliberate mistakes must show that.
- b) The compiler leaves the flag out of such an instruction. The test stays as it is, but it could not notice if a flag were left out wrongly.
- c) The better check is not merged. Then the exception of Q559 b stays.
