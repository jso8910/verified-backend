# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q197. How are the hints for vectors switched off, so that a program's own vectors still work?

The final tests and the merge of [#38](https://github.com/jso8910/verified-backend/pull/38) with the clear errors wait for this, from now on. The first small test with a real LLM does not.

[Decided in Q193](decisions.md#c-features-that-are-refused): Clang makes no vectors out of loops for our targets, but vectors that a program writes itself still work. An agent built this by telling LLVM that our targets have no vector registers. That has a side effect: LLVM also switches off another optimization, `VectorCombine`. The coordinator checked this in LLVM's source (`VectorCombine::run`).

Because of it, two of GCC's test programs that calculate with vectors are refused now, with a clear error: `scal-to-vec1` at `-O1`, `-O2` and `-O3`, and `scal-to-vec2` at `-O2` and `-O3`. They worked there before. At `-O0` and `-Os`, both were refused before too. The agent compared all 1,514 programs at `-O1`, `-O2` and `-Os` on RV32IM, OpenRISC and ARM, and no other one is newly refused. The coordinator did not repeat this comparison.

- **a) Keep it, and list the two programs as refused.** The least work. But it changes Q193: some programs with their own vectors are refused until [calculations with vectors](decisions.md#calculations-with-vectors) are built.
- **b) Delete the hints from the loops instead, before LLVM's optimizer starts. Recommended.** This needs a small pass of our own in the generated compiler. LLVM's other optimizations stay as they were, so both programs should work as before. This is not tried yet, and the tests run again.
- **c) Undo it, and only correct the documentation.** Q193 allows this if the change becomes a lot of work. A hint can then still change how a sum of `float` values is rounded.

### Q199. Does `-Werror` make our warning for `-g` an error?

The merge of [#38](https://github.com/jso8910/verified-backend/pull/38) with the clear errors can wait for this, because it is a small change. It should be decided together with Q197, so that the final tests run only once.

[Decided](decisions.md#version-1) is that `-g` gives a warning, because the program is still correct without debug information. [Also decided](decisions.md#c-features-that-have-no-effect) is a warning for `-funwind-tables` and similar options, because some build systems always pass them. As it is built now, `-Werror` makes the first one an error, but not the second one. This is in the documentation of the branch, and an agent tested it. So a project that compiles with `-g -Werror` cannot be built.

- **a) Leave it, and document it.** Whoever uses `-g -Werror` has to remove one of the two.
- **b) The warning for `-g` never becomes an error. Recommended.** Many build systems pass `-g`, and the program is the same with and without it.
- **c) Both follow `-Werror`.** Then projects that always pass `-funwind-tables` with `-Werror` cannot be built either.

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

### Q198. Can a run continue if nobody knows whether one of its rules may move the stack pointer?

Nothing waits for this. The first small test uses what is decided now. It should be decided before the first full run with an LLM.

[A run asks this question again](decisions.md#details-of-the-selection-harness) for each accepted rule when it continues (Q184). Without an answer in time, the run does not continue. But a rule can also be accepted without ever having an answer (Q181). It then counts as a rule that may not move the stack pointer. If the solver never finds an answer for it, the run can never continue, even if no entry of the work list depends on the answer. This follows from the two decisions. It has not happened yet.

- **a) Keep it.** Such a run stays stopped until the solver has an answer.
- **b) Stop only if an entry of the work list depends on the answer. Recommended.** The reason for Q184 was that no covered entry gets lost unnoticed, and this still holds.
- **c) Write the answer into the log of the run,** and use it when the run continues. Then a corrected prover does not check it again.

A related point: at the end of a run, all proofs are repeated, but this question is not asked again. `vb generate` asks it itself, and stops without an answer. I recommend to leave it like that until [proofs are stored](decisions.md#stored-proofs).

### Questions after the first small test

[Both small tests with Haiku passed](harnesses.md#the-first-runs-with-a-real-llm). They used the settings in Q200 to Q202 only for these tests. Q200 to Q203 should be decided before the next run with a real LLM, and Q204 to Q206 before the first full run. No run waits for them now, because the next one has not been proposed yet.

### Q200. When does an agent count as stuck, and what happens then?

The small tests used 5 minutes without a message or a running tool, one failure, and 60 seconds to stop. The longest silence was 2 seconds, and stopping took at most 1.4 seconds. But larger models can think much longer before they say something, and nobody has measured that here.

- **a) 5 minutes, two attempts, 60 seconds. Recommended.** If an agent crashes or gets stuck, a new one tries its entries once more. Then they count as unsolved.
- **b) The same with one attempt,** as in the small tests. A failure is seen at once, but a short problem of the network costs an entry.
- **c) Other numbers.**

How many entries an agent gets, and how many tokens for each, needs a run with more entries first. An easy entry cost about 15,000 weighted tokens.

### Q201. How exactly must a run keep its budget?

The runner knows the exact tokens of an answer only at its end, and checks the budget then. So each agent can go over it by one answer. For Haiku 5.5, that is at most 128,000 tokens, or about 6 cents by Anthropic's price list. For a more expensive model with several agents, it can be much more.

- **a) Leave it.**
- **b) Also count the estimate for the answer that is being written, and stop the agent when it reaches the budget. Recommended.** This needs no new number. What the agent was writing is lost.
- **c) A limit for the length of each answer.** Claude Code has a variable with the name `CLAUDE_CODE_MAX_OUTPUT_TOKENS`. The coordinator found the name in version 2.1.358, but nobody has tried it. It also cuts off long answers when there is enough budget left.

**Related: may a run whose budget is used up go on with a larger one?** Now it cannot. I recommend to allow it before the first full run, because a new run cannot start with the rules of an old one. The report then names both budgets. A larger budget always needs the designer's own message.

### Q202. Do other runs get a limit in dollars too?

`--max-budget-usd` stops a process even if our runner counts wrongly. The small tests used 10 cents. But Claude Code seems to tell the model: 4 of 24 agents thought that they had to save because of the "0.10 dollars". So a low limit can change how well an agent works.

- **a) No limit in dollars.** Only our own count protects the budget.
- **b) The budget of the whole run in dollars, for each process. Recommended.** A mistake in our count can then cost at most this for each process, and agents have less reason to save.
- **c) A low limit,** such as the expected cost of a group.

### Q203. What must every run fix and write down?

[Next steps](next-steps.md) says that all models use the same effort level, and that the log has it. Now the runner sets no effort, so Claude Code's default holds, and the log does not say which one. The budget and most other settings are not in the log either.

- **a) The effort becomes a required setting, and the log gets all settings at each start. Recommended.** Without this, two runs cannot be compared. The name `vb run selection` and its required options stay.
- **b) Only the log, with the default effort.**

### Q204. Does the runner check for paid credits before it starts?

A run stops when a message shows paid usage. That can be late, because nobody knows when Claude Code sends such a message. Before the small tests, the coordinator looked at `/usage` by hand.

- **a) By hand before each run,** as now.
- **b) The runner asks `/usage` itself, and does not start if credits are on or if it cannot read the answer. Recommended.** The text can change with a new version of Claude Code, but the version is fixed for a run.

### Q205. What does Ctrl-C do in a run?

Now it kills the agents at once, so the tokens of an answer that was being written are only an estimate.

- **a) Leave it.**
- **b) The runner first asks the agents to stop, like at the end of the budget, and a second Ctrl-C kills them. Recommended.**

### Q206. What else stops a whole run?

A run already stops if random inputs show that a rule is wrong which the solver calls proved. There is a similar case: the solver says that a rule is wrong, but our evaluator finds nothing wrong for the solver's own example (`crates/prover/src/question.rs`). That is a mistake in our tool too. Now the agent only gets an error, and the run goes on.

- **a) Leave it.** No wrong rule is accepted this way.
- **b) It stops the run too. Recommended.** The mistake is then seen at once, and does not cost tokens for hours.

### Q207. What does the random tester say about a rule that passed only near its own numbers?

**The merge of the branch `narrow-conditions` waits for this since 30 December 2026, 5:15.** No proof depends on it: the solver refuses such wrong rules before and after.

[As decided](decisions.md#random-inputs-for-narrow-conditions), the tester now also tries the numbers of a rule, such as 49, 50 and 51 for `c == 50`. A rule with numbers is tested twice: first near its numbers, then with the same inputs as before. The review of the branch found two problems. The coordinator checked both in the code, but did not repeat the reviewer's runs.

**1. A wrong rule can pass `vb check-rules` now.** An example for toymin that is right only for `c == 0x1234`:

    (add $a #c)  if c & 0xffff == 0x1234
    ADDI rd=$dst ra=$a imm=0x1234

Before, the answer was the error that the rule applied to none of the inputs. Now it passes, because all 1000 inputs that passed had this one constant. In the tests of the prover, such a rule also counts as tested well, so the solver is not asked for more inputs.

- **a) Say it separately: "passed only near its own numbers". Recommended.** This is a notice in `vb check-rules` and `vb prove`, and no error. In the tests of the prover, the solver then finds more inputs, as it does for rules with fewer than 100. Rules with `c == 50` get the notice too, although they are tested completely.
- **b) The same, but as an error in `vb check-rules`.** Then a correct rule with `c == 50` is refused there, as it is now on main.
- **c) Leave it, and only describe it.**

**2. Both tests share the one second of `vb prove`, and the new inputs come first.** The reviewer measured this on a busy computer: 37 of 593 questions got none of the old inputs. For 27, the answer was "passed", and nothing said that the second test was not finished.

- **a) Each test gets half of the time, and `vb prove` says if one of them was not finished. Recommended.** The total time stays the same.
- **b) The old inputs first.** Then the new ones are often missing where they are needed most.
- **c) One second for each.** Proving many rules then takes a little longer.

### Q208. How do the two new parts of `check` work?

**B12 waits for this since 30 December 2026, 5:25.** It must be finished before the first full run. [Decided](decisions.md#details-of-the-selection-harness) is only that `check` can also compare instructions with instructions, and run instructions on given values. An example for toymin of each, as I recommend it:

    {"compare": {"first": "ADD rd=$dst ra=$a rb=$a", "second": "SLLI rd=$dst ra=$a shamt=1"}}
      equal: $dst, memory. This is no proof of a rule. Submit the rule to use it.

    {"run": {"instructions": "SLLI rd=$t ra=$a shamt=1\nADD rd=$dst ra=$t rb=$b", "values": {"$a": 5, "$b": 1}}}
      1 SLLI: reads $a=0x5, $t: unknown -> 0xa
      2 ADD: reads $t=0xa, $b=0x1, $dst: unknown -> 0xb

These answers accept nothing: only `submit_rule` can add a rule, after its own proof. "Equal" is only said after a proof, and no answer in time is "undecided". You can answer "all a" if you agree with everything.

1. **How does an agent send it?**
   - **a) `check` gets three arguments: `rules` as now, `compare` and `run`. Each call has exactly one. Recommended.** The description of the tool then explains the format.
   - b) New words in the text of the rules, beside `select`.
2. **What does the answer compare?**
   - **a) It names each place separately, as equal, different with an example, or undecided. Recommended.** The places are `$dst`, each fixed register or flag that one side writes, and memory. So an agent sees that two sequences differ only in a flag. Other registers with names, such as `$t`, are temporary and not compared.
   - b) Only `$dst` and memory. Then the answer hides a changed flag.
3. **What if the manual does not define a case, such as a division by 0?**
   - **a) Nothing is called equal unless both sides are always defined. Recommended.** The answer names the side and an example.
   - b) Only cases count in which the first side is defined. This needs a change in code that all proofs trust: now it refuses assumptions about values that instructions calculate (`Semantics::prove` in `crates/model/src/sequence.rs`).
4. **For which registers must it hold?**
   - **a) For all that the compiler may choose, as in the proof of a rule. Recommended.** So also if two values are in one register.
   - b) Only for registers that the agent names.
5. **What if a value is missing in `run`?**
   - **a) It is never made up. Recommended.** The answer lists the missing values. If a byte of memory is missing, or the manual does not define a step, the run stops there and says why.
   - b) Random values.
6. **What is refused?**
   - **a) More than 50 instructions on one side, and jumps in `compare`. Recommended.** For a jump, the answer says to check a `branch` rule instead. `run` shows where a jump at the end goes. A comparison has the time limit of one proof. The 50 is a guess, and not measured.
   - b) Another number, or jumps too.

### Q209. Does a rule's number of additional registers follow the ISA or LLVM?

Nothing waits for this now. The branch `rule-order` can be merged with a), and b) is a small change afterwards.

If two rules cover the same and cost the same, [the one with fewer additional registers wins](decisions.md#rules-that-change-less). For some rules, LLVM needs one more than the ISA does. Example: ARM's `MUL` cannot have its result in the same register as `rm`, but `rs` is fine. LLVM can only say that the result must be apart from all operands (`@earlyclobber`). So for this rule, the ISA needs no additional register, but the generated compiler needs one:

    ADD_R rd=$t rn=$a rm=$b
    MUL rd=$dst rm=$b rs=$t

An agent measured this with LLVM's own allocators, and tried b) with all hand-written rules of the 8 ISAs. One number changes (ARM's `add_inverted`, from 1 to 2), and the order of the rules stays the same everywhere. The coordinator did not repeat this.

- **a) Count what the ISA needs,** as the branch does now. The number is one too low for such rules.
- **b) Count what LLVM needs. Recommended.** The number then says what programs really pay. For rules that become a pseudo-instruction, this is decided already (Q174).

### Q210. A value can be in a register that never changes, and the prover does not try that

**A gap in the prover on main,** found on 30 December 2026 by the reviewer of the test of register choices. The coordinator read the same code and agrees. Nobody has shown a wrong program. **No instruction of our 8 ISAs is affected:** the reviewer compared all 671 pairs of an operand and such a register on Lanai, RV32IM and toymixed, each with 3,000 random runs. The ABIs of the other five have no such register. This is tested and not proved, and a new ISA could have such an instruction.

- **The prover** tries for each operand of a pattern the registers that LLVM allocates, the stack pointer, the frame pointer and the return address (`can_be_given` in `crates/rules/src/registers.rs`). Its comment says that no other register is given to a rule.
- **The compiler** can give a rule another one: a register that never changes, such as RISC-V's `x0`. If a rewrite names it, as in `(copy $a)` to `(add zero $a)`, the rule for `add` gets it as its operand (`replacement` in `Rules.cpp`). LLVM also has code that can put such a register into an instruction instead of a copy of it (`isConstantPhysReg` in `RegisterCoalescer.cpp` and `MachineCopyPropagation.cpp`). Whether that happens here is not checked.
- **It matters only** if an instruction does something else for the number of this register than for its value. The reviewer changed a toy ISA so that `ADD` adds 1 more if its field names the zero register. The prover still called the rule for `add` proved.

Options:

- **a) The prover also tries these registers for each operand that is only read. Recommended.** So do the random tester and the test of all register choices. A proof then covers what the compiler can do. A rule that is wrong only for such a register is refused.
- **b) The compiler never gives such a register to a rule.** The generated code copies the value first, which costs an instruction. For LLVM's own passes, that would need another way.
- **c) Leave it, and only name the gap.**

I recommend to build a) before the end of phase A. Until then, [trust](trust.md#5-known-gaps-today) names the gap.

### Q211. Does the short list of register choices stay in `cargo test`?

The merge of `register-choices` needs this. Its corrections after the review take a while, so nothing waits yet.

[Decided](decisions.md#the-random-tester-and-the-choice-of-registers) is that it runs with `cargo test` if it needs less than about a minute, and otherwise only with the long tests. The reviewer measured 67 s with 3 threads and 47 s with 8, on a computer that was half busy. With much other work beside it, it took 162 s and 198 s. On the server it took 63 s with 8 threads (30 December, 6:20). After the review, about 7 s are added, because the list missed one kind of mistake. Almost all of the time is the solver, and the reviewer sees no way to make it faster without checking less.

- **a) It stays in `cargo test`. Recommended.** It is the test that finds wrong proofs, and it runs beside other tests. The complete `cargo test` needs about 16 minutes on the server anyway.
- **b) It runs only if the prover, the rule check or the model changed,** and before each merge of such a change.
- **c) Only with the long tests.**

### Q212. Can whole numbers also prove `select` rules?

Nothing waits for this. It comes from [#49](https://github.com/jso8910/verified-backend/pull/49), where the prover tries whole numbers if bits run out of time.

Today whole numbers prove only `rewrite` rules. In a `select` rule, LLVM chooses the registers, and the translation to whole numbers refuses a register whose number is unknown. With fixed registers, it proves the value of a division rule in 0.02 s, but a second claim, about memory, still needs bits, and no time is left for it. The author measured this. Asked alone, whole numbers proved 3 of the 636 hand-written rules, all of them `rewrite`.

- **a) Leave it, and say so in [the prover's page](prover.md). Recommended.** No rule needs more today. If a run with an LLM leaves such a rule unproved, that is a good reason to change it.
- **b) Ask the easy claims first.** This helps only with fixed registers.
- **c) Give values in registers that LLVM chooses a name,** so that whole numbers can read them. This is the complete solution, and more code that a proof depends on.

### Q213. What does the word `bits` or `whole-numbers` mean if a rule needed both?

Nothing waits for this, because it can't happen today. It comes from the work on [stored proofs](decisions.md#stored-proofs).

The decided format has one word for the method of a proof. But the prover can answer two questions about a rule: is it right, and may its result be in the stack pointer? Each one has a method of its own. Of the 636 hand-written rules, 37 have both questions, and all their proofs use bits (measured on 30 December, 60 seconds for each rule). Both could differ only if whole numbers can prove `select` rules, which is Q212.

- **a) `vb prove` stops with an error that names the rule, and stores nothing. Recommended.** The file can never say something false. If Q212 allows whole numbers there, this gets decided again. The code does this until there is an answer.
- **b) The word is only about the first question.** Then the file does not show that whole numbers proved the second one.
- **c) `whole-numbers`, if either question needed them.** Then the file does not show which one.
- **d) A second word after `sp` or `not-sp`.** This is exact, but changes the decided format.

### Q214. What does the file with stored proofs keep if a new answer contradicts the old one?

**The merge of [stored proofs](decisions.md#stored-proofs) waits for this.** Its review found the problem on 30 December 2026, and the coordinator read the code too.

If nothing changed that a proof depends on, a rule can't be `wrong` once and `proved` the next time. One of the two answers is a mistake in our tools. Today `vb prove` prints an error then, but it has already stored the new answer. The next `vb prove` says that nothing has changed, and `vb generate` accepts the rule. So one overlooked error is enough. The reviewer showed this with a file that they had changed by hand, and not with a real rule. It could happen without that: random inputs stop after a second, so a busy computer can miss an input that shows the mistake.

- **a) Store nothing at all.** The alarm comes back each time, but the proofs of all other rules are lost too.
- **b) Keep `wrong` for this rule, and store the others. Recommended.** `wrong` wins, whichever answer is newer. So the alarm comes back each time, and no compiler can use the rule. If the prover, the specification or Z3 changes, the rule is asked again as usual. The same holds if two answers about the stack pointer differ: then `not-sp` stays.
- **c) A new word `contradiction`.** It says best what happened, but changes the decided format.

**Corrected on 30 December, 8:50:** one run can also contradict itself, if random inputs and the solver disagree. That is stored as `error` today, so a later `proved` would hide it too. With b, the coordinator recommends storing `wrong` in this case, so that the same rule covers it. Every other `error`, and `unknown`, is only a missing answer. If `proved` comes later, that is no contradiction.

### Q215. Who sees which way proved a rule, and how long it took?

**1. In the harness.** This is needed before the next run with a real LLM. [#49](https://github.com/jso8910/verified-backend/pull/49) lets the prover try whole numbers after bits. You decided that [the answer says which way worked, and how long each took](decisions.md#proof-timeouts-). `vb prove` does. The harness doesn't yet: its log has only one time for each proof, and no method. But a comment in the log's code says that an agent must not see the time, because it would show whether an answer was already stored. So both can't hold for agents. The review found this, and the coordinator read the code.

- **a) The method and both times go only into the log. Recommended.** The analysis of a run needs them. An agent can do nothing with them, because it can't choose the method until [intermediate steps](harnesses.md#intermediate-steps) are built.
- **b) Also the method without times in the agent's answer.**
- **c) Neither for now.** It stays in the documents as not built.

**2. A higher limit in one test.** `prints_an_answer_for_every_rule` gives 1 second to a rule that bits can't prove, and then 1 second to whole numbers. It failed once on a busy computer, and passed alone. Both proofs that must succeed need less than 0.1 s.

- **a) 5 seconds. Recommended.** The test takes 4 seconds longer. The first way must run out of time in this test, so the time is always used up.
- **b) Keep 1 second,** and repeat the test when it fails.

### Q216. May a rule use the register with the return address for a value in between?

Nothing waits for this. No hand-written rule does it, but an LLM could submit one.

An example is a rule for toyshort that puts `$a` into `lr`, reads it from there, and goes on. The rule check and `vb generate` accept it, because a call may change this register anyway. But a compiler with such a rule stops at every function where another instruction reads this register: "an instruction reads R_LR, which other instructions can change before". So no program becomes wrong, but some don't compile. The reviewer of [#48](https://github.com/jso8910/verified-backend/pull/48) saw it for `__adddf3`, the addition of two `double`. The coordinator read the code that checks this, but did not repeat the test.

- **a) The rule check refuses such a rule, with the reason. Recommended.** The LLM hears it at once, and one bad rule can't stop programs that don't even use it.
- **b) The compiler saves the return address in functions that use such a rule,** and checks only these. Then the rule works, but these functions need more stack and time. This is only useful for an ISA with very few registers.
- **c) Leave it.** It is safe, but the error comes only when somebody compiles a program.

### Q217. Does the random tester also refuse a rule that is right only as one pseudo-instruction?

The merge of `random-tester` needs this, probably in a few hours. The work goes on until then.

The compiler inserts a rule in one of two ways. Usually, its instructions are separate, and LLVM can give each one new registers. If they pass a value in flags or in a fixed register, they stay together as one pseudo-instruction, and each value keeps its register. Some rules are right only in the second way. The prover asks about both ways for every rule, and refuses such a rule. But the generator could change, so the page about register choices says that a rule should be right for both.

[You decided](decisions.md#the-random-tester-and-the-choice-of-registers) that the tester refuses all known kinds of wrong rules. Of the 11 rules in the prover's test for this, two are such rules. No program is wrong because of them today.

- **a) Yes, the tester tries both ways for every `select` rule, like the prover. Recommended.** Then it is a second opinion on everything that the prover claims. Measured by the author: it refuses all 11 then, and none of the 636 hand-written rules, with 1,000 inputs each. The time stays the same.
- **b) No, it tries only the way that the compiler uses today.** Then a mistake of the prover in the other way is not noticed, and two of the 11 stay a known gap of the tester.

### Q218. How does a run record that an agent gave up because of the limit for frames?

This is needed before the first full run with an LLM.

[You decided](decisions.md#legalization) that rules for stack frames need at most three new values at once, and that the report of a run says if an entry was given up because of this. Today an agent gives up with `report_problem`, the kind `giving_up` and a free text. The instructions ask it to name this limit there. So a script can't count these cases reliably. (Read in the code by the author of `frame-values`, checked by the coordinator.)

- **a) A new kind, `too_many_values`, which is also a way to give up. Recommended.** The agent chooses it. It also counts agents that never submitted such a rule, because they already knew the limit. The description of the tool and the instructions get one more line.
- **b) The server decides:** when an agent gives up, the log says whether this limit is the entry's problem at that moment. Agents see nothing new, but the server misses agents that never submitted such a rule.
- **c) Both.** Then the evaluation can compare them.

**What the coordinator took from your decision:** a value that is in the register of the rule's own result for a while counts as a new value too. The compiler could probably handle a load with four then, so this refuses a few rules that would work. If you want to allow them, say so.

### Q219. May a rule change a flag that the ABI reserves?

This is needed before a new ISA. No work waits for it now, and no program is wrong today.

An ABI description says for each register who keeps its value. `Reserved` means that it has a fixed purpose and is never given to a value, such as the stack pointer. A rule can't change such a register, unless it is the rule's result. For registers of 1 bit there is no such check: every rule can change them, also if the ABI reserves them. That is right for ordinary flags. For a flag with a meaning outside the function, such as one that turns interrupts off, the program would be wrong. (Read in `check_steps`, `crates/rules/src/check.rs`, by a reviewer and the coordinator.)

A rule that changes a flag which the ABI does not list at all is refused already. None of our real ISAs reserves a flag. Only toyshort will, from #52 on, as a test, and its rules change flags.

- **a) Refuse such a rule, like for every other reserved register. Recommended.** An ordinary flag is then marked `Caller`, as in our real ISAs, and toyshort's flags become that again. So whoever writes an ABI can protect a flag with the word that they would expect.
- **b) Leave it, and write down** that `Reserved` protects no flag, and that such a flag must be left out of the ABI description instead.

### Q220. Does the tool check where a rule comes from?

This is needed before the first full run with an LLM. Nothing waits for it now.

The file with the stored proofs names [the origin of each rule](decisions.md#stored-proofs): `hand-written`, `search:RUN` or `llm:RUN`. The tool writes it. But if somebody changes the word by hand, nothing notices, not even `vb prove --again`. A wrong word can't make a program wrong. It could only make a count wrong, such as how many rules an LLM wrote. (From the report of the author of `stored-proofs`.)

- **a) The evaluation of a run compares the origins with the log of the run,** and names each difference. **Recommended.** The log has every rule that was submitted and accepted, so this is a small script, as part of B8.
- **b) Also `vb prove --again` checks it,** if the folder of the run is there. It would then need to read logs of runs.
- **c) No check.** The files are in git, so every change can be seen there.

### Q221. May one file of rules come from two runs?

This is needed before a run writes such a file, so before the first full run with an LLM.

[A run uses only its own rules](decisions.md#a-run-uses-only-its-own-rules), and `vb generate` refuses rules that come from no run. But it accepts a file in which one rule has the origin `search:run-1` and another `llm:run-2`. The reviewer of `stored-proofs` tried this. The decided format has an example with both a search and an LLM run in one file. Those two have the same name there, `2026-12-30-1`, so they are one run.

- **a) Refuse it, wherever rules of a run are written or used: more than one name of a run is an error. Recommended.** `search` and `llm` of the same run stay allowed. `--allow-hand-written` changes nothing about this.
- **b) `vb generate` accepts it, and the generated code names all runs.**
- **c) Only the harness takes care of it,** when it writes the file.

### Q222. How does a caller copy a large structure to the stack?

The rest of `large-structures` waits for this, probably from about 11:00 on 30 December.

[You decided](decisions.md#large-structures-passed-by-value) that Clang passes a structure of more than 64 bytes with LLVM's `byval`. Then our compiler must copy the part that goes on the stack. Of our ISAs, only ARM can pass such a structure directly, so only ARM is affected today. (Read in `isa-spec` by the author of the unit. The coordinator checked the facts about LLVM below.)

- **a) Call `memcpy`. Recommended.** Our compilers already do that for LLVM's other large copies. The code stays short, however large the structure is. Short copies, up to LLVM's own limit of 8 stores, or 4 with `-Os`, use single loads and stores. So a structure of 65 to about 128 bytes costs a call that it doesn't cost today. If an ABI has fewer than 3 registers for arguments, `memcpy` can't be called at that moment, and the copy uses single loads and stores.
- **b) Always single loads and stores.** There is never a call, but 128 KB need about 65,000 instructions for each call. Compiling such a function took 98 seconds and 679 MB, and 8 seconds for 32 KB (measured by the author on 30 December). So the time grows faster than the size, which this unit should avoid.
- **c) A loop in the program,** as LLVM's own ARM compiler does for larger structures. It needs no call, and the code is short. But this is the most new C++ code, and it would need new blocks and instructions after instruction selection, on every ISA.

The next one is Q223.
