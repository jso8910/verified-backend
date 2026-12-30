# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

None is urgent.

### Q259: may `run` refuse an instruction whose effects are not all described?

**Waits for it:** the merge of `run` ([#67](https://github.com/jso8910/verified-backend/pull/67)), in an hour or two.

[Decided](decisions.md#details-of-the-selection-harness) (Q252): "`run` refuses only what can't be run". Some instructions have an effect that the ISA specification leaves out with a reason, such as an exception (`undescribed_effect` in `crates/model/src/lib.rs`). No rule can use them. The same holds for an instruction that loses an access to memory with these registers (`find_lost_access` in `crates/model/src/accesses.rs`), such as RISC-V's `lw` into `x0`: the specification leaves the access out there.

- **a) `run` refuses both,** and says what is not described. It is built like this.
- b) It runs them, and the answer says what it does not show.

**Recommendation:** a. The evaluator cannot run such an effect, and no rule could use the instruction anyway.

### Q260: how does a proof in steps name the facts that the prover already has?

**Waits for it:** a later piece of B9, from about 31 December.

An agent can write `use NAME VALUE ...` for a fact of its own. The prover has one built-in fact, about [division](prover.md#the-fact-about-division): `x = (x / y) * y + x % y`, unsigned and signed. It uses it by itself for the divisions in the pattern and the replacement. An agent may need it for other values, for example in a step in between.

- **a) `use` cannot name it.** The agent has to write and prove the fact itself, as in [the example](harnesses.md#intermediate-steps). That takes about 0.1 s with whole numbers.
- **b) Fixed names:** `divide-unsigned` and `divide-signed`. An agent's own fact cannot have such a name. The prompt lists them with their text.

**Recommendation:** b. It is little work, and the signed one took 12 s when it was asked in one question, so an agent might not manage to prove it.

### Q261: may a step say something about memory from before the rule?

**Waits for it:** a later piece of B9, from about 31 December.

[Decided](harnesses.md#intermediate-steps): a step can name the operands of the pattern, values between two instructions, and the result. Memory *between* two instructions is not possible at first. Memory from *before* the rule, `(load32 $a)`, is not mentioned.

- **a) Not at first.** The answer says that steps cannot name memory yet. It is built like this.
- b) Allowed. A rule that loads a value and calculates with it could then have steps about this value. Such a value can also be named as `$t` after the instruction that loads it.

**Recommendation:** a, because `$t` already gives a name to the loaded value. The report of a run shows how often an agent wanted it.

### Q264: may a step name `sp` and registers that never change?

**Waits for it:** the merge of helper facts in proofs ([#65](https://github.com/jso8910/verified-backend/pull/65)), perhaps today.

[Decided](harnesses.md#intermediate-steps): a step can name the operands of the pattern, values between two instructions, and the result. The code also accepts the stack pointer before the rule, and registers that never change, such as RISC-V's `x0`. The review of the code found this. Nobody had asked.

- **a) Yes, both.** Rules for stack frames calculate with `sp`, and other rules can name these registers too.
- b) No. The code refuses them, as it does with memory.

**Recommendation:** a. It cannot make a wrong rule count as proved: the tool proves each fact for all values, and what is put in is only a value.

### Q265: does `vb prove` save "wrong" at once?

**Waits for it:** nothing. It should be answered before the first full run.

If two answers about a rule contradict each other, [one of them is a mistake of the tool](decisions.md#stored-proofs), and `vb prove` saves this at once. Every other answer is saved at the end. So if the program is killed, a first "wrong" is lost. If the rule is then proved in the next run, nobody notices that the two answers contradict each other. The review of the stored proofs tried this by killing the program.

- **a) "Wrong" and `not-sp`** (the result must not go into the stack pointer) **are saved at once too.** These answers are rare, so this costs nearly no time.
- b) It stays as it is.

**Recommendation:** a.

### Q262: does the list of an entry's rules get a limit too?

**Waits for it:** the first full run.

Since [Q255](decisions.md#attacks-on-the-harness), long answers about outdated rules are limited to 100,000 characters. `work_list` with one entry also shows all rules that cover this entry, without a limit. With the largest rules that are possible, this can be very long.

- **a) The same limit,** and the answer says how many rules are left out, and how to see them.
- b) No limit. Rules get [at most 50 instructions](decisions.md#attacks-on-the-harness) soon, so this needs very many rules for one entry.

**Recommendation:** a, so that every answer has a limit.

### Q263: three details of the build for trials

**Waits for it:** the merge of the second half of B1 (`trial-build`), perhaps today. It is built in the recommended way, and easy to change.

[Decided](decisions.md#harnesses-for-the-llm): a separate build of LLVM reads the rules of a trial from a small library, and refuses one that does not fit.

1. **What does this build do without a file of rules?** The target asks for the rules as soon as it is created (`Subtarget.cpp`, `LegalizerInfo.cpp`), so its Clang needs the file too. Compilers of other builds do not.
   - **a) It stops with an error** that says what to do.
   - b) It uses the rules that it was built with.
   - **Recommendation:** a. With b, a forgotten option would measure the wrong rules, and nobody would notice.
2. **A rule with a new description needs a new build of LLVM. Do the descriptions from before stay in it?**
   - **a) Yes,** and new ones are added at the end.
   - b) No, only those of the current rules.
   - **Recommendation:** a. With b, the libraries of other workers would need yet another build. The risk is that unused descriptions change what LLVM's register allocator does. This is not checked yet. The test that compares this build with the final compiler tries exactly that case, and I report every difference.
3. **What decides whether a library fits?** The plan has a hash of all generated files except the rules, of `llvm/revision` and of `llvm/fixed.patch`.
   - **a) Also `scripts/build-llvm.sh`,** which has the options of the build, such as assertions. Each change of this script then needs a new build for trials.
   - b) Only what the plan has.
   - **Recommendation:** a.

The next one is Q266.
