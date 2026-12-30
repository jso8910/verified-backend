# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q180. What does the prover assume if an instruction reads the same value twice?

**What waits:** the merge of the prover's corrections and the stack pointer check, in the night to 30 December 2026.

**The new test found a fourth way to prove a wrong rule,** on 29 December, with a small ISA that exists only for this test. No rule of our eight ISAs can be affected: the agent went through all their instructions. Only ARM's `ldm` and `stm` compare the numbers of two registers that they read, and rules cannot use lists of registers. ARM's `swp` forbids equal registers, and the rule check refuses it already. A new ISA could have such an instruction. An example:

```text
select s
  (and $a 3)
  NAR_AB rd=$dst ra=$a rb=$a
```

`NAR_AB` does something else if both operands are the same register, and the rule is only right then. The prover assumes that both are always the same register, because the rule gives them the same name.

**LLVM does not promise that.** After the registers are chosen, `MachineCopyPropagation` removes copies: it replaces each operand by itself, and only if that operand can have the new register. So `ra` can become `r0` while `rb` stays `r2`. Both still have the same value. (Checked: LLVM's source, `forwardUses` and `isForwardableRegClassCopy`, and a run of this pass for AArch64. Not checked: the same in one of our compilers.)

This only matters for an instruction that does something else for two equal registers.

- **a. The prover gives each operand that an instruction reads a register of its own, always with the right value (recommended).** They may still be the same one. A rule must then be right in both cases. This does not depend on how exactly LLVM's pass decides. A rule that only looks at values stays right, so no useful rule should be lost. 5 of the 622 hand-written rules name a value in two operands of one instruction, and the proofs show whether they stay right.
- **b. The same, but only if the two operands can have different registers.** This is closer to what LLVM does today, but a change of LLVM could make it wrong. The same pass also skips an operand for other reasons.
- **c. The rule check refuses the same name twice in an instruction that does something else for equal registers.** This is simple, but it also refuses rules that are right in both cases.

### Q181. How exactly does the file with the stored proofs look?

**What waits:** the unit with the stored proofs. It builds with the recommended answers, and writes no file into git before there is an answer.

[Decided](decisions.md#stored-proofs): one line for each rule, with an example. Some details are open. The proposal as a whole (hashes shortened here):

```text
prover 3f9a… isa 77c1… abi 0b2e… z3 5.3.3.0
add a81c… proved bits hand-written
add_late 51d0… proved bits not-sp hand-written
add_two 77aa… proved bits sp search:2026-12-30-1
rem 1c0d… proved whole-numbers llm:2026-12-30-1
remu 9e44… unknown hand-written
```

1. **Bits or whole numbers:** always a word, `bits` or `whole-numbers`, so that nothing is implied. The alternative is to write only `whole-numbers`.
2. **Stack pointer:** `sp`, `not-sp`, or `sp-unknown` if the solver had no answer in time. The word is there only for rules where the solver is asked about it, which are those with more than one step that can write the result. `sp-unknown` counts as "may not move the stack pointer", and the file shows it. The alternative is to leave the word out in that case.
3. **Origin:** one word, `hand-written`, `search:RUN` or `llm:RUN`, where RUN is the folder of the run. The alternative is two words.
4. **Spaces:** one space between words, and hashes in full. The example in the decision lines the columns up. But then one longer name moves every line, although a changed rule should change only its own lines.
5. **Z3:** everything that the library reports, `5.3.3.0` instead of `5.3.3`.
6. **Names:** `or1k.proofs` beside `or1k.rules`. `vb prove ISA FILE --seconds N` proves only rules without a valid proof, and tries undecided ones again. `--again` repeats all. Rules that are not proved get `wrong`, `unknown`, `unsupported` or `error`.
7. **Two options of `vb generate`:** a hand-written file with a rule that is not proved needs both `--allow-hand-written` and `--allow-unproved`, so each option allows one thing. The alternative is that the second one includes the first.

- **a. All seven as proposed (recommended).**
- **b. Something else,** with the number of the point.

Two effects of the earlier decisions, which are no question:
- The hash covers only the rule. If somebody changes `proved` or the word about the stack pointer by hand, a repetition of the proof finds it. A changed origin is found by nothing. The harness could compare it with the log of the run.
- Every change of the prover, `rules`, `model` or isa-spec makes all proofs of all ISAs invalid. So nearly every branch repeats all proofs before its merge. This took about 15 minutes for all eight ISAs tonight, on a busy computer.

The next one is Q182.
