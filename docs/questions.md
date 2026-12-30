# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q149. May `-fstack-usage` lose the line of a function?

[Line numbers are removed](decisions.md#line-numbers-and-debug-information) before instruction selection. The second review of #29 found an effect that nobody had thought of: `-fstack-usage` writes `a.c:f` now instead of `a.c:2:f`, also without `-g`. LLVM takes this line from the description of the function, which is removed too (`AsmPrinter.cpp`).

- **a. Keep only the description of the function, if the code stays the same (recommended).** The lines of all instructions still disappear, and these caused the mistake. Then `-fstack-usage` keeps its line, and errors of later passes can perhaps name the file and the line of the function. Not tried yet. The test that compares the code with and without `-g` decides whether it works. If it fails, b.
- **b. Accept and document it.** The name of the function is still there.

Can change in #29 without delay, because its author has other corrections to make at the moment.

### Q150. What does the work list say about an optional entry that it could not decide?

[Decided](decisions.md#legalization): a required entry that the list could not decide is open. For an optional one, the list says `covered` and adds a warning, also with `--json`. So an agent that looks only at the state does not see it.

- **a. A state of its own, `undecided` (recommended),** in the text and in JSON, with the chain of rules as the reason. `vb generate` still accepts the rules, because the entry is optional.
- **b. As it is:** `covered` with a warning.

Does not block #29. It can come with the second part of the work list.

The next one is Q151.
