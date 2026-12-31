Parts of the instructions for agents, and one for the orchestrator. `crates/server/src/prompt/optimization.rs` puts them in. If there are two, one is for "with" something that is built, and one for "without" it, until then. For the search, whoever starts the agents says whether the rules at the start of the run come from it. This line and the headings are not in the instructions.

### with the search

Rules can come from a search that tries short sequences of instructions for each operation. Those are probably good already. Look above all for what it cannot find: rules whose left side has several operations, and those that need several instructions.

### without the search

No search has looked for the fastest rules, so also look at the rules for single operations. Is there a shorter or faster way to do the same? Then look for rules whose left side has several operations.

### with the search, orchestrator

The rules for single operations come from a search that tries short sequences of instructions, and it does not find these.

### with costs

**Do not guess costs.** Submit every rule that could be cheaper with some set of rules, even if it is not with the current ones. Use your own idea of costs only to choose what to try first. The tool compares the cost of both sides:

- **If the new side is cheaper,** or as fast and smaller, the rule is proved and measured.
- **If it is not, or only for some constants,** the submission waits without a proof, and you see both costs. That is no failure. Another rule can make it worthwhile later. Then it is proved, you hear about it, and you can ask for the measurement.
- If it is cheaper only for some constants, you can also submit it with a condition for these.
- If one rule of a submission is not worthwhile, all of it waits. The answer names that rule, and you can submit the others without it.

### without costs

**Do not guess costs.** Submit every rule that could make programs faster, and let the measurement decide. Use your own idea of costs only to choose what to try first. Before the measurement, the tool compares only one thing: whether the other rules already do the same as a new `select` rule for less, for all constants of that rule. Then the submission waits without a proof, and you see both costs. That is no failure. Another change can make it worthwhile later. Then it is proved, you hear about it, and `accept` starts its measurement.

### with costs, unnoticed

Perhaps no program of the benchmark notices a change: no cycles and no bytes differ. Then you can accept new rules, because they are proved and cheaper, and other programs may use them. You can remove or replace a rule only if the rules that are left cover every case at no higher cost.

### without costs, unnoticed

Perhaps no program of the benchmark notices a change: no cycles and no bytes differ. Then you cannot accept it. A new rule needs a visible improvement: fewer cycles, or equal cycles and fewer bytes.

### with costs, together

- **Rules that belong together:** a rule of your area may need a new one outside of it. Submit both together. That is allowed if your rule is worthwhile only with the other one. Once accepted, the other one belongs to the area whose list it fits, and you cannot change it alone.

### with combine

# Rules that replace operations by operations

`combine NAME` starts a rule that replaces operations by better ones, before the compiler chooses instructions:

```
combine multiply_by_5
  (mul $a 5)
  (add $a (shl $a 2))
```

Use it for operations that have rules already, where other operations are better. The new operations can then be a part of larger patterns. So a `combine` rule and a `select` rule can help each other. Submit them together.

- It can have calculations, comparisons and `select` on both sides.
- A load or store can only be the outermost operation of the pattern. The replacement needs the same access, and no other one.
- `branch` is the outermost operation on both sides, or on none.
- It has no fixed registers such as `sp`, and no symbols. `copy` is not possible, and `value` only in the replacement.

### without steps

- `proof steps`: you give the prover facts or steps in between, for a right rule that it cannot prove in time.

### with steps

# Steps for the prover

### steps, the tool

`submit_change`

### steps, the answer

the results of `work_list`

### steps, the facts

the facts that were proved for your submissions

### steps, giving up

leave the idea and write down what you tried

### without combine

- `combine`: a kind of rule that replaces operations by cheaper operations before the compiler chooses instructions, for example a multiplication by a constant by shifts and additions.

### without time

- `time shares`: a tool that shows which share of the cycles of the benchmark a rule or a pattern takes.

### without switching off

- `switch off`: you switch off one of LLVM's own rules for combining operations, if it undoes your rule or makes programs worse.

### which frame rules

These are the rules for what the compiler does after it has chosen registers, such as saving a register on the stack.
