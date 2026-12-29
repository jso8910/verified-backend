# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

[Q37](#before-the-search-of-phase-b) and the provisional choices below wait too.

### Q59. Which reasons may leave a program of GCC's tests out?

[Decided](decisions.md#test-programs): a list names each program that is left out, with the reason. The first run on RV32IM and OpenRISC found programs for which no agreed reason fits:

1. **The program expects something that only GCC promises:** an optimization of GCC, or its types for bit-fields. Clang on a normal computer fails too.
2. **The program needs something that our compilers do not support yet,** such as `setjmp` (20 programs), `long double` with 128 bits (35) or inline assembly (61, see Q60).
3. **The program only works with one byte order.** This is about TACLeBench: `isqrt`, `rijndael_enc` and `rijndael_dec` fail on OpenRISC, and fail the same way with LLVM's own MIPS compiler if it stores the highest byte first.

- **a. The first and third kinds are left out, with the exact cause for each program, and the third only on ISAs with the other byte order. The second kind goes on a separate list of known failures, with a link to [what is not supported](unsupported.md) (recommended).** So every gap of ours stays visible.
- **b. All kinds are left out with their reason.** Simpler, but our own gaps look like problems of the programs.

Blocks only the final list.

### Q60. Empty inline assembly

[Decided](decisions.md#version-1): inline assembly comes later. 61 programs of GCC's tests use it. 60 of them have only an empty `asm("")`, which stops the compiler from optimizing across it and creates no instruction:

| What the empty `asm` has | Programs |
|---|---|
| Nothing else | 12 |
| Only a "memory" clobber | 14 |
| Operands, in a register, in memory, or in either | 34 |

- **a. Support only empty inline assembly now, with the operands in the table (recommended).** All 60 programs could then be tested, and benchmarks often use it too. Any other text stays a clear error.
- **b. Leave it for later,** together with all inline assembly.

Blocks nothing.

### Q61. The licenses of `susan` and `epic` in TACLeBench

Both allow only some uses. We would only download and compile them, and [not copy them into this repository](decisions.md#test-programs).

- **`susan`:** "for research purposes only", must not be sold, or passed on without its header. It also names a patent.
- **`epic`:** use, copying and changes "for educational and research purposes only and without fee". Anything else, also passing on parts of it, needs permission from M.I.T.

The notes of the other 55 programs that we use have no such limit.

- **a. Use both as tests and in the benchmark.** This fits if the project stays research.
- **b. Leave both out (recommended).** Then nobody has to ask what counts as research if the tool is used commercially one day.

Until there is an answer, neither is compiled. Before the question came up, a test on OpenRISC had already compiled and run both. `susan` gave another result there than on this computer. Nobody knows the reason yet, so it could be a mistake of ours, or the byte order as in Q59. With b, we would not find out.

### Q62. One name for a symbol and a label in a rule

If a rule used the same name for a symbol and a label, the prover took both for one address. A branch that never happens was proved because of that. The author of the prover fixed it (`2bde06c` on the branch `prover`), and had to choose how:

- **a. The rule check refuses one name for both (recommended, and what the branch does now).** Simple, and a reader cannot mix them up either. No hand-written rule is affected.
- **b. Keep two separate lists of names,** so that `value @l` and the label `@l` are different things.

Blocks the merge of the prover, because one of the two is needed.

### Q63. May `vb prove` try random inputs first?

For some wrong rules, the solver finds no example within 60 seconds, but the random tester finds one at once. An example is a wrong rule for ARM's `umlal`. Then the answer is "unknown" instead of "wrong, with this example".

- **a. Yes, run the random tester before the solver (recommended).** It costs little and can only turn an answer into "wrong", never into "proved". An LLM learns more from an example than from "unknown".
- **b. No, keep the two apart,** and leave it to the caller to run both.

Blocks nothing.

### Q64. Helping the solver with remainders

OpenRISC's `remu` and `rems` stay unknown. The solver would have to find out by itself that `a = (a / b) * b + a % b`. [Splitting into cases](decisions.md#proof-timeouts-) probably does not help much here.

- **a. Give the prover this fact for each division, after proving it once by itself, for 32 bits (recommended).** Nothing new is trusted. If the solver cannot prove the fact either, we ask again.
- **b. Trust the fact without a proof.** It is true in mathematics, but a mistake in how we write it down would give false proofs.
- **c. Leave both rules unproved.** Then a real OpenRISC backend cannot use them, and calls a library function for remainders if no other proved rule exists.

Blocks only the proofs of these two rules. Nobody has tried yet whether the fact is enough.

### Q65. The step limit for TACLeBench

The simulator stops a program after 500 million instructions. `ammunition` needs more at `-O0`, on RV32IM and OpenRISC, and passes in QEMU, which has no such limit. ISAs without a multiplication may have more such programs.

- **a. A higher limit only for TACLeBench (recommended).** The limit only exists to stop endless loops. The number of instructions is being measured, and then we propose a limit.
- **b. List such runs as left out in the simulator.** They still run in QEMU, where it supports the ISA.
- **c. Smaller inputs.** That changes the programs.

Blocks only these runs.

### Q66. C features that stop the compiler

110 small C files on RV32IM and OpenRISC showed which features end in LLVM's fatal error with a stack dump. For traps, fences, rare intrinsics and 128-bit floating point, [a clear error is decided](decisions.md#applying-rules-) and is being built. Vectors, prefetching and too much alignment are part of the known crashes. The rest is not decided:

| Feature | When a program reaches it | Recommended |
|---|---|---|
| `modf` and `modff` | **In every normal program that calls them,** at every level | A call to the library function, as `pow` does today |
| Other mathematics functions, such as `sin`, `exp`, `log` and `lround` | Only with `-ffast-math` or `-fno-math-errno` | The same |
| `__builtin_powi`, `__builtin_frexp`, `fminimum`, `fmaximum`, `canonicalize` | Only with the builtin | The same where a library function exists, otherwise a clear error |
| `_BitInt` with more than 64 bits: division, and conversion from and to floating point | Rare | A clear error. compiler-rt has no functions for this on 32-bit ISAs. |
| `__fp16` | Rare | A clear error |
| `__builtin_return_address`, `__builtin_frame_address` | Debugging, `-finstrument-functions`, six of GCC's tests | A clear error for now |
| `-fstack-protector`, `__clear_cache`, `__builtin_eh_return` | An option, or system code | A clear error for now |
| Inline assembly with text, `musttail` | Already [an error](llvm-differences.md#what-is-missing), but with a stack dump | A clear error |

- **a. As in the table (recommended).**
- **b. A clear error for all of them.** Less work, but normal programs that call `modf`, or use `-ffast-math`, would not compile.
- **c. Change some rows.** Say which.

Blocks the fix of `modf`. The list only has what somebody thought of, so there may be more.

## Provisional choices to confirm

### Q38. How the prover asks about a sequence of instructions

**Provisional since 29 December 2026.** The review of unit 2 found two ways to get a false proof by a small mistake of the caller: forgetting to show the conditions that a sequence needs, and asking with a wrong width.

1. **One method asks a question about a sequence.** It passes the definitions itself, shows every condition first, and has an answer of its own for one that fails. The alternative is to leave this to each caller, with a comment.
2. **Some unusual instructions are refused in a sequence:** accesses that are not 1, 2, 4, 8 or 16 bytes, registers used with another width than their own, and two writes of one instruction to the same place, also if both values are equal. No ISA here needs them. The alternative is to describe them too, which is more work.

3. **Details of the method:**
   - A question may not assume anything about a value that an instruction calculates. The prover or the search may need that later, and it would then be added for that one case. There is one exception today: if two values are in the same register, they count as equal. It is only used after all conditions are shown.
   - The time limit is for the whole question, not for each condition.
   - An example shows only what the failing part depends on, not the whole state.

- **Why:** where there was a choice, this is the strictest option, which refuses more.
- **Commit:** `70c1b4f`, `47fdc4a` and `3d20225` on the branch `one-claim`, on main as part of `8822ba6`.
- **To undo it:** remove the method and call the parts directly. For 2, extend `crates/model/src/sequence.rs`.

### Q39. Unaligned accesses

**Provisional since 29 December 2026.** A rule may do anything where [the pattern is undefined](decisions.md#prover), and an unaligned load or store counts as undefined. That is right only if none reaches the rules. The legalizer splits them if the ISA has `strict_alignment`, as all eight ISAs do. For an ISA without it, such as some of the random test ISAs, LLVM keeps unaligned accesses. A wrong rule for them could then be proved.

- **a. An unaligned access is undefined only if the ISA has `strict_alignment` (chosen).** Otherwise a rule must be right for unaligned addresses too, or it is refused.
- **b. Always split unaligned accesses.** Slower code on such ISAs.
- **c. Refuse such ISAs for now.** This would also refuse test ISAs that work today.

- **Why:** a refuses more rules than today and is exact. c refuses even more, but would take away tests that exist.
- **Commit:** `566677a` on the branch `prover`.
- **To undo it:** the condition is in one place, where the operations say when they are undefined.

### Q41. Three operations that LLVM never makes

**Provisional since 29 December 2026.** [The catalogue](decisions.md#legalization) has all operations "that LLVM can make". The review of unit 3 found that LLVM's own code never makes `G_CLMUL`, `G_ABDS` and `G_ABDU` from a program, so a rule that selects them has no effect today.

- **a. Keep them, say so in the documentation, and never ask for them in a work list (chosen).** A `rewrite` or `combine` rule of ours could make them later.
- **b. Remove them.**

- **Why:** they cost nothing, and their meanings are tested.
- **Commit:** `5f01a9f` on the branch `operation-catalogue`, on main as part of `3a2bd80`.
- **To undo it:** remove three rows of `operation.rs` and of the table in `docs/rules.md`.

### Q42. Bit fields outside their range

**Provisional since 29 December 2026.** `bfxu` and `bfxs` take some bits out of a number. LLVM's documentation says which positions and widths are allowed, but not what happens with others. LLVM itself only makes constants inside the range, so nothing depends on this today.

- **a. Outside the range, the result is undefined (chosen).** So a rule for `bfxu` may give any result there, but must not trap, and a rewrite must not use such a value.
- **b. The behavior is undefined.** A rule for `bfxu` could then trap there.

- **Why:** a is stricter for the rules that select these operations. LLVM's own code also treats them as operations without side effects.
- **Commit:** on the branch `operation-catalogue` since `2dc414f`, on main as part of `3a2bd80`.
- **To undo it:** change the two operations in `Operation::definedness` and their rows in `docs/rules.md`.

### Q43 to Q46. What the specifications forbid

**Provisional since 29 December 2026.** Unit 8 read the manuals and found cases that the specifications allow or define, although a manual does not. A later search tries every instruction, so it could use them, and a proof would then be about something that the hardware does not promise. In all four, the strictest option was chosen, because this decides what counts as valid. All are merged: `0eb0f44` in `isa-spec`, `addfbf2` here. The text of [isa-spec #15](https://github.com/jso8910/isa-spec/pull/15) lists the commit of each choice, and how to undo it.

**Q43. Which ARM manual counts?** The ARM7TDMI data sheet is silent about some cases, or defines them, while ARM's later Architecture Reference Manual (DDI 0100I) calls them unpredictable. Examples are `swp` with equal registers, and loads that write back the address into the register that they load.

- **a. Both, and the stricter one wins (chosen).**
- **b. Only the data sheet,** because it describes exactly this processor.
- **To undo it:** remove the restrictions whose source is DDI 0100I. Each one names its source.

**Q44. `ldm` and `stm` with write-back, and the base register in the list.** The data sheet defines them, and the later manual calls most of them unpredictable. `isa-spec` cannot say "this register is not in that list".

- **a. Add such a condition to `isa-spec`.** The exact solution, but it touches everything that unit 1 touched. Recommended for later, if a rule ever needs these instructions.
- **b. Refuse all of these instructions in rules, with this reason.**
- **c. Allow them, as the data sheet does.**
- **d. The same condition as in Q45, option d (chosen).** A proof must show that the base is not in the list. This is as strict as b if the base is unknown. If it is fixed, as when registers are pushed to the stack, the instruction stays usable.
- **The same for `ldm` and `stm` that run past the top of memory.** The later manual calls that unpredictable too, so a proof must show that it does not happen. This makes it harder to prove a rule with an unknown base and more than one register.
- **To undo it:** remove the condition from these forms.

**Q45. Results that a manual calls undefined or meaningless.** The specifications give them a value today. ARM's `muls` leaves the carry flag as it was, but the manual says that it becomes meaningless. OpenRISC's `l.div` by 0 gives -1, and Lanai's shift by -32 a shift by 32, but the manuals define neither.

- **a. Refuse such instructions in rules.** Chosen for ARM's multiplications that set flags. It would be too strict for division and shifts, which rules need.
- **b. A new kind of value in `isa-spec` that can be anything.** The most exact, and the most work.
- **c. Leave it.** A false proof would be possible.
- **d. An instruction says when its result is not defined, with a reason, and a proof must show that this never happens (chosen for division and shifts).** It works like the check for aligned addresses. A rule for division still passes, because division by 0 is undefined in the pattern too.
- **Division of the smallest number by -1** on OpenRISC counts as undefined too, because the manual does not mention it.
- **A condition of ARM changes nothing.** If an instruction is not executed because its condition is false, its undefined case still counts.
- **Lanai's manual contradicts itself** about shifts by a register. One section uses only bit 31 and the lowest five bits of the amount, so only -32 is undefined. Another calls every amount outside -31 to 31 undefined. The second one is chosen, because it refuses more. To undo only this, change that one condition.
- **To undo it:** remove the condition from the forms, and the requirement from `crates/model/src/sequence.rs`.

**Q46. Restrictions of OpenRISC and Lanai.** `l.jalr r9` is not allowed. On Lanai, a store that uses the PC is undefined, and the manual does not say which value wins if a load also updates its result register as the base. The same is true for a store that updates the register that it stores.

- **a. Forbid all of them (chosen).**
- **b. Forbid only the first two,** which the manuals name.
- **To undo it:** remove the restriction from the form.

### Q47. Lanai's shifts by a register, for amounts of 32 or more

**Provisional since 29 December 2026.** It follows from [Q45](#q43-to-q46-what-the-specifications-forbid). In LLVM, a shift by 32 or more has an undefined result, but it may not do anything else, such as trap. The specification now says that nothing at all is defined about Lanai's shift instruction for such an amount. So the hand-written rules for `shl`, `shru` and `shrs` on Lanai will not be proved.

- **a. Keep it strict (chosen).** The three rules limit the amount to 0 to 31 first. That costs two more instructions, because Lanai's `and` with a constant cannot do it in one. The reviewer found a way for `shru` and `shrs` with only one more, but measured no gain in whole programs, so the simpler rules stay.
- **b. A second, weaker kind of condition:** only the result is undefined. The shift then stays one instruction. This is the likely meaning of Lanai's manual, but the manual does not say it clearly.
- **Found with it:** the simulator now stops if a program executes an undefined case. 28 of 116 runs of C programs on Lanai did, for example because LLVM makes a 64-bit shift from shifts whose result it then does not use. Real hardware may do what we assumed, but the manual does not promise it.
- **Commit:** `0a6a97e` for the rules and `bb95a8b` for the simulator, on the branch `specification-reasons`, on main as part of `addfbf2`.
- **To undo it:** revert `0a6a97e`, and add option b to `isa-spec`.

### Q48. May LLVM move an instruction that has undefined cases?

**Provisional since 29 December 2026.** After selection, LLVM can execute an instruction earlier than the program does. For example, it can move a division out of a loop that checks the divisor first. If nothing is defined about a division by 0, this is not safe.

- **a. Tell LLVM that these instructions have side effects (chosen).** LLVM should then not move, share or delete them. This makes the code slower where that would have helped. It affects OpenRISC's division and Lanai's shifts by a register. ARM's `ldm` and `stm` had this already.
- **b. Let LLVM move them,** and list it as a known gap.
- **Commit:** `7d79523` on the branch `specification-reasons`, on main as part of `addfbf2`.
- **To undo it:** remove the condition in `crates/emit/src/description.rs` and the one in `crates/emit/src/rules.rs` by hand. A revert has conflicts.

### Q49 to Q51. What the prover refuses

**Provisional since 29 December 2026.** Unit 4 found three cases that the approved text does not settle. In all three, the strictest option was chosen. The commits are on the branch `prover`: `41f968c` and `35f30d1` for Q49, `35f30d1` for Q50, and `bb2e473` for Q51. They also contain other work, so undo each one as described below.

**Q49. How often may a rule read or write memory?** [The approved text](prover.md) says that a rule may only read memory that the pattern reads. It does not say whether it may read it twice, or in two halves.

- **a. Exactly the accesses of the pattern, each once and with the same size (chosen).** Anything else would be wrong for `volatile`. The random tester checks it too.
- **b. Allow more for accesses that are not `volatile`.** Rules cannot tell the two apart today.
- **What a costs:** it also refuses correct rules that load two bytes as two single bytes, or the reverse. An ISA without the right instruction must leave this to the legalizer.
- **To undo it:** remove this part of the conclusion and of the random tester.

**Q50. An instruction that also writes a fixed register which LLVM uses for values.** After register allocation, `Rules.cpp` does not check whether such a register is in use.

- **a. Refuse such a rule as unsupported, and name the instruction and the register (chosen),** unless the rule names the register with `-> register`.
- **b. Teach `Rules.cpp` to check it.** Useful if an ISA needs it.
- **To undo it:** remove the check, after building b. It affects none of the 578 hand-written rules, but it would refuse instructions with a fixed second result, such as `mul` on x86.

**Q51. Division if an operand is itself undefined,** such as `(divs a (shl b c))` for `c` of 32 or more. LLVM's reference says that the behavior is undefined if the divisor is. It says nothing about the other operand.

- **a. The strict reading for each side (chosen).** In a pattern, only the result counts as undefined then. In a replacement, the behavior does, if any value of the operand could cause it.
- **b. Undefined behavior on both sides.** It follows LLVM's text for the divisor, and accepts more rules with a division inside a larger pattern.
- **What a costs:** it refuses a rule for `(divu (shl $a $b) $c)` whose instructions limit the shift amount.
- **To undo it:** use one reading for both sides in `crates/rules/src/tree.rs`.

### Q52. Copies of the stack pointer, if some registers cannot take part

**Provisional since 29 December 2026.** The new work list found that some programs do not compile for `toyshort`, such as a function with an array of variable length in a loop. LLVM can put a copy of the stack pointer into `lr`, but the instructions for that can only name `r0` to `r7`. The compiler then stops with a clear error. A real ISA of this kind is Thumb-1.

- **a. Choose the register for such a copy with the rules (chosen),** as for other operations. LLVM then never uses `lr` there. The required entries "a copy of `sp`" and "a copy to `sp`" stay required, but ask only for registers that LLVM can still choose.
- **b. Reserve `lr` on `toyshort`.** The smallest change, but it hides the problem.
- **c. Change nothing.** `vb generate` then refuses `toyshort`, and its tests cannot run.
- **Commit:** `cb6dee0`, with a test in `624dd4a`, on the branch `work-list`.
- **To undo it:** revert `624dd4a`, then `cb6dee0`. Each has one small conflict, and the text of [verified-backend #29](https://github.com/jso8910/verified-backend/pull/29) says how to solve it. The work list then refuses `toyshort` again. Because `scripts/e2e.sh` generates all ISAs together, no end-to-end test runs until `toyshort` is solved in another way, such as b. So choosing c also needs a decision about `toyshort`.

### Q53. Loads into a register that is always 0

**Provisional since 29 December 2026.** The review of the prover found a wrong rule that was proved: an addition with an extra `lw` into `x0`. `isa-spec` says that such a load reads no memory. RISC-V's manual says that it still accesses the address, so it can trap or read a device. Lanai and `toymixed` have the same problem, on Lanai also for `r1`, which is always -1.

- **a. Refuse such an instruction in every rule, with the reason (chosen).** No useful rule needs one.
- **b. Describe it exactly in `isa-spec`:** the load happens, and its result is thrown away. The simulator would then also stop at an invalid address. Recommended for later, because it corrects the cause. Unit 8 proposes a third kind of effect, "read memory and throw the value away", with about 300 lines in both repositories.
- **Commit:** `d50ac32` on the branch `prover`.
- **To undo it:** build b first, then revert that commit.

### Q54. Copies that the compiler inserts between the instructions of a rule

**Provisional since 29 December 2026.** The review of the prover found two rules that are both correct but give a wrong program together. After registers are chosen, the compiler sometimes copies a value between two instructions of a rule, with the first `copy` rule of the ISA. If this copy also changes the flags, it destroys the result of a comparison before it. The hand-written rules are not affected.

- **a. Only use a copy that changes nothing except its result (chosen).** If an ISA has none, `vb generate` refuses the rules that could need one, and says why.
- **b. Refuse every `copy` rule that changes flags.** Simpler, but then an ISA whose only copy changes flags cannot be used at all.
- **c. Make these copies before the first instruction of the rule.** That needs more registers, and is not always possible.
- **Commit:** `377055b` on the branch `prover`.
- **Long jumps follow the same principle:** the compiler also inserts code for them. If flags are in use there and the only rule for an address changes them, it stops with an error that names the function. Only a test made for it does this today, on toyflags.
- **To undo it:** the problem needs one of the three, so replace a by b or c. For long jumps, b and c are not enough, so that part has to stay.

### Q55. Four more gaps in the specifications

**Provisional since 29 December 2026.** After the two holes in the prover, unit 8 looked for everything that a specification assumes although no manual says it. For all four, the instruction is refused, or a proof must show that the case never happens.

| Instruction | What is unclear | Chosen |
|---|---|---|
| Lanai: a load that updates its base, if the base is the PC | The manual does not mention it | Refused |
| Lanai: `popc`, `leadz` and `trailz` that set flags | The manual does not say which flags. The forms that set no flags are clear, and stay. | Undefined case |
| ARM: `str`, `strt` and `stm` of the PC | The data sheet says that the stored value is 12 bytes ahead. The later manual allows 8 or 12. | Refused |
| OpenRISC: `l.nop` with a number other than 0 | A simulator can give the number a meaning, such as ending the program | Refused in rules, as an undescribed effect |

- **The alternative** for each is to allow it, and to list it as a gap.
- **Commits:** in [isa-spec #16](https://github.com/jso8910/isa-spec/pull/16), in the order of the table: `b9065ef`, `d581a1f`, `60e64cb`, and `b337fb4` with `a4ad39e`.
- **To undo one:** revert its commit. Only `b9065ef` has a conflict, in the list "Allowed, but not fully defined" for Lanai: keep the item about the base `%pc`, and drop the one about `F = 1`. The expected models here change too.

### Q56. The alignment of vectors

**Provisional since 29 December 2026.** LLVM turns a local copy of a structure with a `volatile` member into a vector, and aligns it to its size, such as 32 bytes. No stack of our ISAs is aligned like that, so valid C is refused.

- **a. Vectors are aligned like their elements (chosen).** In C, this is only visible with GCC's vector extension: `_Alignof` of a vector of four `int` is 4 instead of 16. None of our ABIs says anything about vectors.
- **b. Give every object on the stack at most the alignment of the stack.** This would silently break `_Alignas(32)`, which is an error today.
- **c. Leave the error.** Then some valid C stays refused.
- **Commit:** `0e5581f` on the branch `known-crashes`.
- **To undo it:** revert that commit.

### Q57. The alignment that LLVM prefers for parts of structures

**Provisional since 29 December 2026.** On ISAs whose stack is aligned to less than 8 bytes, today only OpenRISC, some valid C programs are refused with "a stack object needs more alignment than the stack has". LLVM splits a local structure into parts, and by default prefers 8 bytes for each, although the program does not ask for it. This error is older than the work on it.

- **a. Tell LLVM to prefer the alignment of the stack (chosen),** if that is below 8. The required alignment, the layout of structures and calls stay the same.
- **b. Leave the error, and list it as a gap.**
- **c. Align the stack anew in such functions.** Much more work, and it touches the decision about that error.
- **Commit:** `29f9bcf` on the branch `known-crashes`.
- **To undo it:** revert that commit. After Q56, that leaves many more programs refused on OpenRISC than before, so undo both or none.

### Q58. Moving the stack pointer in several steps

**Provisional since 29 December 2026.** The review of the prover found that a rule may move the stack pointer up too far, and then back down. The end result is right, so the rule is proved. But in between, data that is still needed is below the stack pointer, and an interrupt could overwrite it. Interrupts are not part of any decision so far.

- **a. A rule may write the stack pointer only once (chosen).** Others are refused as unsupported, with this reason.
- **b. Several steps are allowed if none is above both the first and the last value.** More exact, and useful for an ISA whose instructions can only add small constants.
- **c. Ignore interrupts,** and say so in the documentation.
- **Recommended now: b.** The author of the prover pointed out that a also refuses harmless rules on ISAs with small constants. a stays until there is an answer, because it refuses more.
- **Not checked:** whether an interrupt is safe everywhere in the generated code. The code at the start and end of a function was read, and moves the stack pointer in the right order. No test covers it.
- **Commit:** `53d7477` on the branch `prover`. It refuses no hand-written rule on seven ISAs. OpenRISC is still being checked.
- **To undo it:** remove this one check.

## Before the search of phase B

### Q37. Costs of instructions

[The proposed tables](instruction-costs.md) give each kind of instruction a cost, with the place in a manual. Until you approve them, every instruction costs 1, as decided, so nothing here is provisional.

1. **Are the processors right?** Ibex for RV32IM, ARM7TDMI for ARM, OR1200 for OpenRISC, and LLVM's own timings for Lanai, which has no public ones.
2. **ARM's multiplications depend on the size of a factor.** Recommended: count them as for a factor of 16 bits, so `mul` costs 3. The alternative is the slowest case, 5, which would replace more multiplications with shifts and additions.
3. **May an instruction have a second cost, for when its condition is false?** A branch that is not taken costs 1 on Ibex and ARM, and a taken one 3. On ARM, a skipped conditional instruction costs 1.
   - **a. Yes (recommended).** The simulator knows whether the condition was true, so the numbers of the benchmark become more exact. Comparing two sides of a rule uses the higher cost, because nobody knows the condition there.
   - **b. No, one number for each instruction.** Simpler, but a loop's last branch and every skipped instruction count too much.

Blocks the search and the costs in phase B. Phase A does not need it.
