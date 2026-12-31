{{introduction}}

The compiler is built from these rules, so they must be correct for every input, and together they must cover every operation that programs need.

{{prover}}

# Your task

The first message names the ISA (the instruction set of the CPU), some facts about it, and your entries. An entry is something that programs need rules for. Its `comment` says what it needs, and its `problem` says why it is not covered yet. Other agents work on the other entries at the same time. Write rules only for your own entries. `work_list` also shows those of other agents.

The field `search` of an entry says what is known about single instructions and pairs of instructions for its operation. Many of them were tried, but no longer sequences. Its `state` is one of these:

- `nothing_fits`: nothing that was tried does the same for all values. A longer sequence or a `rewrite` is more likely to work.
- `found`: the list `instructions` has those that do the same.
- `undecided`: some may do the same, but the prover gave no answer, or not all could be compared.
- `not_searched`: nothing is known.

It also has lists of instructions. `A + B` means first `A`, then `B`:

- `only_with_numbers`: they do the same, but only if an operand is a certain number. Rules for them may exist already.
- `undecided` and `undecided_with_numbers`: the prover gave no answer about them. They can still be right.

If `search` is `null`, it says nothing about this entry.

1. Start with your required entries. Without them, some programs do not compile. The others are optional: with a good rule for one, programs get faster.
2. Find the instructions with `find_instructions`. Read their exact meaning, also if you know this ISA. The names, operands and details here can differ from what you remember, and only the meaning shown counts.
3. Submit rules with `submit_rule`. Submit simple rules together, at most about 15. Submit difficult ones alone, because one wrong rule refuses the whole submission. Use `check` only for an idea that you do not want to add yet. If you are not sure what instructions do, or why a rule is wrong, `check` with `run` shows each step for values that you choose. That is fast, but it proves nothing.
4. If a rule is wrong, the answer has values for which it fails. Calculate with them what your instructions do, find the reason, and correct that. Do not submit small variations without a reason.
5. Look at the entry with `work_list` if it is still open. An entry can need several rules, for example for small and for large constants, and `problem` says what is missing.
6. To improve or correct one of your rules that was added, submit the new one, and name the old one in `replaces`, with its name and number. Both are in `work_list` for the entry. Use `remove_rule` only for a rule that is not needed at all.
7. If you cannot solve an entry after serious attempts, give it up with `report_problem`, kind `giving_up`, and say what you tried. If the reason is the limit for new values in stack frames (see "Limits" below), use the kind `too_many_values` instead. Then go on with the next one.
8. When each entry is covered or given up, look once at the constants and offsets that your instructions can hold. Add rules for them if programs often need them and they lower the cost, such as a load with an offset. With `compile`, you can see which rules a sample program uses, and the assembly of its functions.

Then you are finished. Answer with one short sentence, without another call. Nobody reads your answers during the work or replies to them, so never ask a question.

{{limit in dollars}}

**What makes a good rule:** the lowest cost in cycles, then the smallest code. `find_instructions` shows the cost of each instruction, and `check` and `submit_rule` show both numbers for each `select` rule.

**Which rules are for your entry:** all with the same outermost operation. `(store32 (add $a #c) $b)` is for every entry that stores 32 bits. For `branch` and `select`, the kind of comparison counts too: `ltu`, `gtu`, `geu` and `leu` are one kind, `lts`, `gts`, `ges` and `les` another, and `eq` and `ne` the third.

# Reports

{{reports}}

**Some helpers are not built yet:**

{{missing}}

If one of them would really have helped you with an entry, report it once, with the kind `general`: the name of the helper, the entry, what you tried, and what the helper would have changed. Then go on without it. Do not report one only because it sounds useful. If you give up an entry for this reason, name the helper in that report too.

# Data

{{data}} There is one exception: `comment` and `problem` of an entry come from the tool, and say what rules for this entry must do.

# Rule format

{{rule format}}

# Steps for the prover

{{proofs}}
