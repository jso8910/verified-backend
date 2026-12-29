# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

Q130 to Q137 come from B2, the state of a run of [the selection harness](harnesses.md#selection-harness). Its agent goes on with everything else. The coordinator read the code behind Q130 and the decisions behind Q131 and Q133.

### Q130. For which entries is a rule?

[An agent changes only the rules for its own entries](decisions.md#harnesses-for-the-llm). But one rule often serves the entries of several agents. On toymin, a general rule for `store32` also stores a register in a frame.

- **a. A rule is for all entries with its outermost operation (recommended).** For a branch or a `select`, the kind of comparison counts too. An agent may add, replace or remove a rule if at least one of its own entries is among them. The others are protected, because no covered entry may be opened or broken.
- **b. Each rule has one owner.** Patterns with a fixed register, such as `sp`, belong to frames and copies, and all others to the entry of their operation. Then the agent for frames on toymin cannot write a general rule for `store32`.
- **c. Whoever added a rule owns it,** and later the agent that takes over its entries.

Blocks who may change what in B2.

### Q131. May a submission contain a rule for another agent's entry, if it needs it?

Two decisions meet here: an agent can add what is missing, such as a rule for a copy, in the same submission, but it changes only the rules for its own entries. Copies are a group of their own.

- **a. Yes, if the submission would be refused without this rule, and not with it (recommended).** The server checks this without an LLM. It holds only for adding, and never for replacing or removing. Afterwards, the rule belongs to its own entry. This is the same idea as ["Rules that belong together"](decisions.md#areas-of-the-optimization-harness) in the optimization harness.
- **b. Never.** The agent waits until the other one is finished.
- **c. Always, if the other entry is still open.**

Blocks the same.

### Q132. Which entries are in which group?

The names of the six groups are decided, but not what is in them. The proposal:

| Group | Entries |
|---|---|
| Constants and addresses | Constants, the address of a symbol, and of a far jump |
| Loads and stores | All of them, also those that frames need, and the return address |
| Comparisons and branches | Branches, comparisons as values, `select` |
| Frames and copies | Copies, adding to `sp`, and adding any distance to `sp` or the frame pointer |
| Arithmetic | `add`, `sub`, `and`, `or`, `xor`, shifts, `sext8`, `sext16`, multiplications, divisions, remainders |
| The rest | All other optional operations |

- **a. This table (recommended).**
- **b. All entries for frames go to "Frames and copies".** Then two agents write nearly the same loads and stores.

Blocks the table.

### Q133. Where in the file does a new rule go?

If two rules are equal in everything else, [the order of the file](decisions.md#applying-rules-) decides which one the compiler uses.

- **a. New rules go to the end, and a replacement takes the place of the first rule that it replaces (recommended).** Then a small correction does not change which rule wins.
- **b. Always to the end.**

### Q134. What happens if a rule is not proved again when a run continues?

This can happen on a busy computer because of a timeout. It only matters until [proofs are stored](decisions.md#stored-proofs).

- **a. The run does not continue (recommended).** The error names the rule. Nothing changes, and one can try again, also with a longer limit.
- **b. The rule is dropped,** and its entries are open again.

The code does a until you answer, because nothing is added or lost.

### Q135. How does a run end?

- **a. As follows (recommended).** All proofs are repeated first, as decided. If one fails, nothing is written. Otherwise, the rules go to `rules/ISA/RUN/ISA.rules`, which `vb generate --rules` can read. If required entries are missing, the folder is written anyway, and the result lists them, because a run also ends when its budget is used up. Afterwards, the run accepts no more changes.
- **b. The same, but a run with missing required entries writes no folder.**

### Q136. How does `find_instructions` show the meaning of an instruction?

Today, the model can print operands, registers and jumps, but not what an instruction calculates.

- **a. In the notation of our rule files, such as `$rd = $ra + sext(imm)` (recommended).** This needs a new printer in `crates/model`. It says so if it cannot show something exactly.
- **b. The internal text of Rust,** which is exact but very long.

At most 20 matches are shown with their full meaning, and the others only with their names. The number is a setting, and 20 is a guess.

### Q137. When are two missing parts of `check` built?

[`check`](harnesses.md#tools) should also compare instructions with instructions, and run them on given values with each step shown. The prover and the tester cannot do that yet, and other branches change both now. Until then, the answer of `check` says what is missing.

- **a. Both as a small unit of their own, after the check of the stack pointer is merged, and before the first full run (recommended).**
- **b. The second one now in B2,** as the agent recommends, and only the first one later. This changes `test.rs` in two branches at the same time.

The next one is Q138.
