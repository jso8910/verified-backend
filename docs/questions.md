# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q196. How many operations with swappable operands may a pattern have?

Nothing waits for this. It belongs to the later corrections after the review of main, and it should be decided before the first full run with an LLM.

For an operation such as `add`, the compiler tries both orders of the operands. With several in one pattern, it tries all combinations, so each one more doubles the work. The rule check allows up to 32 nodes in a pattern, and does not limit these operations. An agent measured the compiler for toyshort at `-O0` (30 December 2026), for each place in a program that has the rule's shape:

| Such operations in the pattern | Combinations | Time |
|---|---|---|
| 8 | 256 | about 0.3 ms |
| 10 | 1,024 | about 1 ms |
| 12 | 4,096 | about 4 ms |
| 15 | 32,768 | about 42 ms |

The coordinator counted them in all our hand-written rules: none has more than 2.

- **a) No limit.** A rule with 15 such operations can make the compiler slow. An LLM could write one without noticing.
- **b) At most 10. Recommended.** The rule check refuses more, and says why. At 10, all combinations take about 1 ms.
- **c) Try the orders at each operation by itself,** so that the work no longer doubles. That changes the code that matches rules in the compiler, and its copy in the tool.

### Questions after the first small test

[Both small tests with Haiku passed](harnesses.md#the-first-runs-with-a-real-llm). They used their settings only for these tests. Q202 is the only question that is left, and should be decided before the next run with a real LLM. No run waits for them now, because the next one has not been proposed yet.

### Q202. Do other runs get a limit in dollars too?

`--max-budget-usd` stops a process even if our runner counts wrongly. The small tests used 10 cents. But Claude Code seems to tell the model: 4 of 24 agents thought that they had to save because of the "0.10 dollars". So a low limit can change how well an agent works.

- **a) No limit in dollars.** Only our own count protects the budget.
- **b) The budget of the whole run in dollars, for each process. Recommended.** A mistake in our count can then cost at most this for each process, and agents have less reason to save.
- **c) A low limit,** such as the expected cost of a group.

### Q212. Can whole numbers also prove `select` rules?

Nothing waits for this. It comes from [#49](https://github.com/jso8910/verified-backend/pull/49), where the prover tries whole numbers if bits run out of time.

Today whole numbers prove only `rewrite` rules. In a `select` rule, LLVM chooses the registers, and the translation to whole numbers refuses a register whose number is unknown. With fixed registers, it proves the value of a division rule in 0.02 s, but a second claim, about memory, still needs bits, and no time is left for it. The author measured this. Asked alone, whole numbers proved 3 of the 636 hand-written rules, all of them `rewrite`.

- **a) Leave it, and say so in [the prover's page](prover.md). Recommended.** No rule needs more today. If a run with an LLM leaves such a rule unproved, that is a good reason to change it.
- **b) Ask the easy claims first.** This helps only with fixed registers.
- **c) Give values in registers that LLVM chooses a name,** so that whole numbers can read them. This is the complete solution, and more code that a proof depends on.

### Q214. What does the file with stored proofs keep if a new answer contradicts the old one?

**The merge of [stored proofs](decisions.md#stored-proofs) waits for this.** Its review found the problem on 30 December 2026, and the coordinator read the code too.

If nothing changed that a proof depends on, a rule can't be `wrong` once and `proved` the next time. One of the two answers is a mistake in our tools. Today `vb prove` prints an error then, but it has already stored the new answer. The next `vb prove` says that nothing has changed, and `vb generate` accepts the rule. So one overlooked error is enough. The reviewer showed this with a file that they had changed by hand, and not with a real rule. It could happen without that: random inputs stop after a second, so a busy computer can miss an input that shows the mistake.

- **a) Store nothing at all.** The alarm comes back each time, but the proofs of all other rules are lost too.
- **b) Keep `wrong` for this rule, and store the others. Recommended.** `wrong` wins, whichever answer is newer. So the alarm comes back each time, and no compiler can use the rule. If the prover, the specification or Z3 changes, the rule is asked again as usual. The same holds if two answers about the stack pointer differ: then `not-sp` stays.
- **c) A new word `contradiction`.** It says best what happened, but changes the decided format.

**Corrected on 30 December, 8:50:** one run can also contradict itself, if random inputs and the solver disagree. That is stored as `error` today, so a later `proved` would hide it too. With b, the coordinator recommends storing `wrong` in this case, so that the same rule covers it. Every other `error`, and `unknown`, is only a missing answer. If `proved` comes later, that is no contradiction.

### Q218. How does a run record that an agent gave up because of the limit for frames?

This is needed before the first full run with an LLM.

[You decided](decisions.md#legalization) that rules for stack frames need at most three new values at once, and that the report of a run says if an entry was given up because of this. Today an agent gives up with `report_problem`, the kind `giving_up` and a free text. The instructions ask it to name this limit there. So a script can't count these cases reliably. (Read in the code by the author of `frame-values`, checked by the coordinator.)

- **a) A new kind, `too_many_values`, which is also a way to give up. Recommended.** The agent chooses it. It also counts agents that never submitted such a rule, because they already knew the limit. The description of the tool and the instructions get one more line.
- **b) The server decides:** when an agent gives up, the log says whether this limit is the entry's problem at that moment. Agents see nothing new, but the server misses agents that never submitted such a rule.
- **c) Both.** Then the evaluation can compare them.

**What the coordinator took from your decision:** a value that is in the register of the rule's own result for a while counts as a new value too. The compiler could probably handle a load with four then, so this refuses a few rules that would work. If you want to allow them, say so.

### Q220. Does the tool check where a rule comes from?

This is needed before the first full run with an LLM. Nothing waits for it now.

The file with the stored proofs names [the origin of each rule](decisions.md#stored-proofs): `hand-written`, `search:RUN` or `llm:RUN`. The tool writes it. But if somebody changes the word by hand, nothing notices, not even `vb prove --again`. A wrong word can't make a program wrong. It could only make a count wrong, such as how many rules an LLM wrote. (From the report of the author of `stored-proofs`.)

- **a) The evaluation of a run compares the origins with the log of the run,** and names each difference. **Recommended.** The log has every rule that was submitted and accepted, so this is a small script, as part of B8.
- **b) Also `vb prove --again` checks it,** if the folder of the run is there. It would then need to read logs of runs.
- **c) No check.** The files are in git, so every change can be seen there.

### Q223. In what form does an agent write the steps of a proof?

**The next piece of B9 waits for points 1, 3 and 4, probably from about 12:00 on 30 December.** Points 2, 5 and 6 block the piece after that. B9 must be finished before the first full run with an LLM.

[The five kinds of steps](harnesses.md#intermediate-steps) are decided, but not their form. This is the proposal, with `remu` as the example. Without steps, bits find no answer for it in 20 seconds if the built-in fact about division is off:

```
proof remu                       ; (remu $a $b) -> (sub $a (mul (divu $a $b) $b))
  fact division $x $y
    if (ne $y 0)
    (eq $x (add (mul (divu $x $y) $y) (remu $x $y)))
    with whole-numbers
  unknown $q (divu $a $b)
  unknown $r (remu $a $b)
  use division $a $b
```

The tool first proves the fact for all numbers. Then it replaces both hard parts by unknown values, uses the fact, and proves what is left. The other kinds look like this: `case (lts $a 0)` and `case (ges $a 0)`, `then (sub $a (mul $q $b))` for a step in between, and `up-to $n 31` in a fact for an induction. Expressions are written as in [rules](rules.md).

The coordinator read the whole proposal and the reasons why the steps together prove exactly the rule, and found no mistake. The author timed the facts with Z3, but nothing is built. You can answer "all a" if you agree with everything.

1. **Where does an agent write the steps?**
   - **a) In a second argument of `submit_rule`, as `proof RULE` blocks. Recommended.** The format of rule files stays as it is. The words `fact`, `if`, `use`, `unknown`, `case`, `then`, `up-to` and `with` are part of this answer.
   - b) Below the instructions of the rule, in the rule file itself.
   - c) As JSON.
2. **May a step name values between two instructions, such as `$t`, and the result `$dst`?**
   - **a) Yes. Recommended.** The upper half of a multiplication from four smaller ones needs it.
   - b) Only the operands of the pattern.
3. **May a step name flags, memory between two instructions, or numbers that don't have 32 bits?**
   - **a) Not at first. Recommended.** The answer then names what is missing. Neither of the two decided examples needs them.
   - b) Flags, as `(flag NAME)`.
   - c) Flags and other widths, such as `$x:64`.
4. **What do a division by 0 or a shift by 32 mean in a step?**
   - **a) The value that our evaluator calculates for them. Recommended.** Then every expression has a value, and a step can never prove too much. The instructions tell agents about it.
   - b) An agent must also show that every step is defined.
5. **When is a part of an expression replaced by an unknown value?**
   - **a) Wherever the solver shows that it is equal. Recommended.** In a `select` rule, the same operand is often read from another register.
   - b) Only where it is written the same.
6. **Must the cases cover everything by themselves?**
   - **a) Yes, and the tool proves it. `case else` stands for all others. Recommended.**
   - b) The same without `else`.
7. **Which word does [the stored proof](decisions.md#stored-proofs) of such a rule have?** The decided format has only `bits` and `whole-numbers`, and steps can use both.
   - **a) A third word, `steps`. Each step below it has its own word. Recommended.**
   - b) `whole-numbers`, if any step used them.
8. **May the translation to whole numbers also learn "exclusive or" for one bit, and NOT for any width?** They are not in [the decided list](harnesses.md#intermediate-steps). Signed divisions in `isa-spec` need both.
   - **a) Yes. Recommended.** Both are exact: `a != b`, and `2^w - 1 - a`.
   - b) No. Then signed divisions need bits and several cases.

The next one is Q224.
