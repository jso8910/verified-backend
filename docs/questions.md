# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

These four are about [the check at the end of each compilation](decisions.md#the-check-at-the-end-of-each-compilation). They come from the trial whether marks survive in LLVM. It is on the branch `trial-marks`, which is not reviewed. **Building this check waits for the answers, beside phase B. Nothing else does.**

**What the trial found:** no mark was lost, and the compiled code stayed exactly the same. It compiled our C test programs on toyshort, OpenRISC and ARM, at five levels of optimization, on the last two also Embench. Setting the marks costs up to 0.17% more instructions of `llc` at `-O2`, and up to 0.39% at `-O0`. The check itself is not built, so its cost is not known. Source: the logs of the trial, which the coordinator compared with its report.

### Q189. Where is the mark stored?

LLVM's instructions have no free place that is meant for this. The number of the mark needs a field that LLVM copies along and otherwise ignores.

- **a) In the "CFI type", a number of 32 bits. Recommended.** LLVM uses it only for calls, in a protection against attacks (KCFI) that our compiler does not support. The coordinator checked this in LLVM's source. If we ever support KCFI, its calls must stay without marks.
- **b) In the notes about memory order (MMRA).** This also worked in all tests, but costs about five times as much, and LLVM can take over the note of another instruction.

### Q190. What does the check accept where LLVM merged equal code?

If two places end in the same instructions, LLVM can keep them once and jump there. Then a rule can begin with its own instructions and continue with those of another rule. This is correct, and rare: 2 cases in the ARM programs at `-O2`, 1 at `-Os`.

- **a) It follows each path and compares the instructions themselves. Recommended.** The table keeps the instructions of each use of a rule. The next one must be equal to the expected one, whatever its mark says. The trial's agent thinks that this is possible, but has not built it.
- **b) It accepts the same position of the same rule from another use.** This is simpler, but can miss a value that comes from the wrong use.
- **c) LLVM may not merge such code.** The code gets larger. Nobody has measured by how much.

### Q191. What if nothing is left of a rule?

This happens too when LLVM merges equal code: 37 to 162 uses at `-O2`, depending on the ISA. The check cannot tell this apart from a rule that was deleted by mistake.

- **a) It accepts this, and [the page about trust](trust.md) says so. Recommended.** An error would stop correct programs.
- **b) It is an error.** Then LLVM may not merge such code, as in Q190 c.

### Q192. May LLVM's scheduler mix instructions of different rules after register allocation?

It does nothing today, because our backends do not describe how long instructions take. If it is forced on, it mixes instructions of different rules in 414 places on OpenRISC and 1,227 on ARM. The decided check wants no store to memory between the instructions of a rule, so it could then refuse correct code.

- **a) No, and a test makes sure that it stays off. Recommended for now.** If a backend describes these times later, this becomes a question again, with the measured gain.
- **b) Yes, and the check allows mixed rules.** It then has to find out which stores do no harm.

The next one is Q193.
