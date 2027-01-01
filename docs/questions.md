# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q627.

**Q626: may a rule change a flag that a function must restore?** [docs/rules.md](rules.md) says no, for registers and flags. But the rule check allows it for flags (`check_steps` in `crates/rules/src/check.rs`). **No rule and no run so far is affected:** RV32IM has no flags, and on ARM, OpenRISC, Lanai and all toy ISAs, every flag may change in a call. It would only matter for a new ISA with such a flag.

- a) No: the check refuses it, as the document says. This is one line and a test.
- b) Yes: the document changes. But first somebody has to show that the generated compiler saves such a flag at the start of a function and restores it at the end.

**Recommended:** a, the stricter one. It costs nothing on today's ISAs.

**Source:** an agent that writes tests found it. I have read the check, the document, the ABIs of the four real ISAs in `isa-spec`, and where the toy ISAs set this. Whether LLVM could save a flag is not checked.

**Waits:** nothing.
