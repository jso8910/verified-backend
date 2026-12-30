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

### Q151. How does an agent learn facts about the whole ISA?

No tool and no text of the selection harness gives them today: the byte order, whether loads and stores must be aligned, which register is always 0, and which one is the stack pointer. A model that read the prompt as a test would have guessed them. `find_instructions` shows the names of the registers for each operand. All of these facts are in the ISA specification and the ABI, so no LLM has to write them.

- **a. One line in the first message (recommended),** made by the tool from the specification. For example: "Registers: r0 to r31. r0 is always 0. The stack pointer is r1. Big-endian. Loads and stores must be aligned." That is about 40 tokens for each agent (estimated).
- **b. A tool shows them when the agent asks.** This costs a call, and an agent can forget to ask.
- **c. Nothing.** The agent finds out by failed attempts.

### Q152. May the prompt leave out LLVM's names of the operations?

The table of operations in the prompt has a column "In gMIR", such as `G_ADD` for `add`. An agent writes only the names of the rule format. No work list of the four real ISAs has a name with `G_`, and neither had the tool answers that Claude's agent printed. Not all error messages were searched.

- **a. Leave out the column (recommended).** It saves about 400 to 500 tokens for each agent (estimated from 1,592 characters). Two facts in it move to another column: a condition must be a comparison, and `(value @s)` is for addresses. The documentation keeps the column.
- **b. Also leave out the three operations that LLVM never makes** (`abds`, `abdu`, `clmul`). Saves about 120 to 150 more. But a replacement could use them, if the ISA has such an instruction.
- **c. Keep everything.**

### Q153. How large may a submission be?

[Decided](decisions.md#attacks-on-the-harness): Claude proposes limits for the size of a submission. Measured in our hand-written rules for all eight ISAs: the longest rule has 982 characters, and the largest group of entries for one agent 5,827 characters. The most rules in one group are 41.

- **a. 64 KiB and 50 rules for one submission, 10,000 characters for a report, and 4 calls at once for each agent (recommended).** All are settings. The first two are above everything that we have written. The last two are not based on a measurement.
- **b. Fewer rules, such as 10.** Each rule can use the full time of the solver, so a smaller number makes one call shorter. But rules that need each other must be in one submission.

### Q154. Whose rules are the examples in the prompt?

[Decided](decisions.md#a-run-uses-only-its-own-rules): hand-written rules may show the format in a prompt for another ISA. Claude's agent took a few rules of `toyflags`, an invented ISA, and a test proves them.

- **a. `toyflags` (recommended).** The tool then refuses runs of the selection harness on `toyflags`, because its agents would see rules for their own ISA. The other seven ISAs can all be used.
- **b. An ISA that is only invented for the examples.** Then all eight can be used, but it is one more ISA to maintain.

### Q155. How long may one proof take in the search for operations?

[Decided](decisions.md#operations-that-one-instruction-can-do): the time is measured on all eight ISAs before the limit is chosen. The agent that builds the search measured it on 29 December 2026, with one run for each number. The computer was very busy (load 33 to 51 with 16 threads), so the times vary.

| ISA | 10 s for each proof | 60 s for each proof | Not decided (10 s / 60 s) |
|---|---|---|---|
| toymin | 10 s | 9 s | 0 / 0 |
| toyflags | 5 s | 6 s | 0 / 0 |
| toyshort | 6 s | 6 s | 0 / 0 |
| toymixed | 34 s | 29 s | 0 / 0 |
| RV32IM | 38 s | 27 s | 0 / 0 |
| OpenRISC | 20 s | 16 s | 0 / 0 |
| Lanai | 42 s | 38 s | 0 / 0 |
| ARM | 125 s | 43 s | 14 / 0 |

The times are for the whole search over all single instructions, and a run searches once. With 10 s, ARM lost 9 of 44 matches in this run and none in an earlier one, so the result depends on how busy the computer is.

- **a. 60 s (recommended).** It decided everything on all eight ISAs, also under this load. A higher limit costs nothing where a proof is quick, because only the proofs that need the time use it.
- **b. 10 s.** Not faster, and the result can differ from run to run.
- **c. Between 10 and 60 s,** which was not tried.

It is a setting in all three cases, and this is its default.

### Q156. May a submission that replaces a rule also bring a rule that another agent needs?

[Decided](decisions.md#details-of-the-selection-harness): a submission may contain a rule for another agent's entry, if it would be refused without this rule. "It holds only for adding, never for replacing or removing." This can be read in two ways, and Claude's agent built the first one.

- **a. An agent may do this also while it replaces its own rule (recommended).** The rule for the other entry is only added. No rule of another agent is ever replaced or removed. Example: an agent improves its rule for `sub`, and the new one needs a copy that keeps the flags, which nobody has written yet.
- **b. Only in a submission that replaces nothing.** Then the agent must first add the needed rule with another submission. But that one is refused, because the rule is for none of its entries and nothing needs it yet.

### Q157. What can an agent search for with `find_instructions`?

The decisions say what the tool shows, but not how an agent searches. Built, and all of it can be combined: a part of the name, an operation that the instruction calculates (such as `+`, `>>` or `load8`), the kinds of all its operands, and registers or flags that it changes.

- **a. Keep these four (recommended).** The first test with a real model shows whether agents use them well.
- **b. Something else.**

The next one is Q158.
