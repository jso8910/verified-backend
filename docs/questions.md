# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q81. Programs from Google's Lanai backend that use an undefined shift

[Decided](decisions.md#independent-checks-of-the-isa-specifications): programs from Clang's own Lanai backend run in our simulator, to check our specification. The first try ran our C programs at four levels: 87 of 120 give the right result, and none shows a mistake in our specification.

28 of the others stop, because [our simulator stops at a case that the manual does not define](decisions.md#what-the-manuals-leave-open). Google's backend makes 64-bit shifts from two shifts and then selects the right one, and the other can have an amount outside -31 to 31.

- Checked in LLVM's code: `LowerSHL_PARTS` in `LanaiISelLowering.cpp` calculates both, and a comment says that a shift by 32 is "undef" and not selected.
- Checked by the agent in a copy: if such a shift writes a recognizable meaningless value instead, 115 of 120 programs are right. So they do not use the result.
- The other 5 come from Google's backend and not from our specification: 4 with variable arguments, and 1 with a stack frame of more than 32 KB. I read the code for the last one. For the 4, I read the code: `LanaiABIInfo` in Clang's `Targets/Lanai.cpp` passes a small structure by value, but has no `EmitVAArg` of its own, so `va_arg` expects a pointer.

Options:

- **a. Only in this one check, an undefined shift writes a recognizable meaningless value (recommended).** The test prints how many programs did so. The simulator stays strict everywhere else.
- **b. Leave these programs out, and list them.** Then most programs with 64-bit numbers do not check anything.
- **c. Always strict,** with 28 known failures.

Blocks only this check.

### Q82. Undefined values can change between two uses

**A proved rule can give a wrong program, and `freeze` is wrong in our compilers today.** The reviewer of the prover found it. A proof gives `$b` the same value in every instruction of a rule, because one register holds one value. For LLVM's `undef` this is not true: the pass `ProcessImplicitDefs` marks each use as undefined, and then nothing keeps the register between two uses.

Checked by me on RV32IM at `-O2`:

- **Without any special rule, with the compiler of main:** `%x = freeze i32 undef`, then `(a * b) xor %x xor %x`. The result must be `a * b`, because all uses of a frozen value must be the same (LLVM's LangRef, "freeze"). Ours is always 0. The cause is that we turn `G_FREEZE` into a copy, and the pass removes it.
- **With a rule that is proved:** a `select` without a branch, which uses `$b` twice. For `select i1 %t, i32 %a, i32 undef`, the result must be `%a` if `%t` is true. Ours is always 0.

The reviewer got wrong code with that rule in six cases: `undef`, `poison` and `freeze` of them, a PHI with only undefined inputs, the undefined half of a split value, an undefined 64-bit value in a split `select`, an undefined `i8` that is widened, and a shift by 32 that LLVM folds to an undefined value. All six are one operation, `G_IMPLICIT_DEF`, when instructions are selected, so option a covers them at their source. One case is open and only from reading: LLVM's `InlineSpiller` does not store an undefined value to the stack.

**LLVM has the same bug.** Its [issue 60429](https://github.com/llvm/llvm-project/issues/60429) is open. In November 2026 its main branch got [an operation `FREEZE`](https://github.com/llvm/llvm-project/pull/240469) that keeps one value. LLVM 23.1.7 does not have it.

**How often C reaches it.** I counted the undefined values just before instructions are selected, for RV32IM and Lanai:

| Programs, `-O2` | Functions | Undefined values | Frozen undefined values |
|---|---|---|---|
| Ours (`tests/c`) | 293 | 1 | 0 |
| TACLeBench | 870 | 6 | 0 |
| A part of GCC's tests | 743 on RV32IM, 907 on Lanai | 53 and 58 | 0 |

At `-O0`, Lanai has 37 in our programs, and RV32IM 2. About half of the chosen files of GCC's tests did not compile with my simple command, so that row is incomplete. No C program with a wrong result is known, but nobody has searched for one.

Options:

- **a. An undefined value becomes the constant 0 (recommended).** Then one register holds one value everywhere, `freeze` is right, and no proof changes. By the counts it costs a few instructions in whole programs. The real cost in instructions and code size is not measured yet, and would be before the merge.
- **b. Only where it matters:** for `freeze`, and for inputs of rules that use a value more than once. This saves a part of these few instructions, but is a special case that can be forgotten.
- **c. Take LLVM's `FREEZE` into our copy of LLVM.** This needs a change of `llvm/fixed.patch`, and rules would still need a.
- **d. Leave it, and list it as a known gap.**

Blocks the merge of the prover (#30), until you say that it can be merged before this is fixed.

### Q83. A Lanai load that updates its base and loads into its second address register

`ld [*r5 add r6], r6` loads into `r6`, and also sets `r5` to `r5 + r6`. Lanai's manual does not say whether the new `r5` uses the old or the loaded `r6`: section "Register Register Memory (RRM)" gives no order, and the assembler section lists the load first and the update after it. Our specification uses the old value.

I checked these sections, and that our specification only forbids the load into the base itself. No hand-written rule uses this instruction.

- **a. Forbid it (recommended),** as you decided for a load into the base. The register allocator then has to choose different registers.
- **b. Keep the old value.** Then a proof relies on something that the manual does not say.

Blocks nothing.

### Q84. A Lanai shift by an undefined amount whose condition is false

You decided for ARM that an undefined case counts even if the condition of the instruction is false. For Lanai nothing is recorded, but our specification does the same. The manual says that a shift "is defined only for the range" -31 to 31 (section RI), and that the result is written "iff condition DDDI is true" (section RR). It does not say whether the amount matters if the condition is false.

- **a. It counts, as on ARM (recommended).** This is what the specification does today.
- **b. It does not count.**

With a, the check of [Q81](#q81-programs-from-googles-lanai-backend-that-use-an-undefined-shift) also stops at 4 of 36 runs of Embench. Its option a solves these too, and a false condition then writes nothing. Blocks nothing.
