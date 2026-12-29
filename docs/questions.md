# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q76. When are "nearly all" inputs of a rule skipped?

[Decided](decisions.md#random-inputs-and-the-prover): if nearly all random inputs of a rule are skipped, the tester says so instead of reporting a pass. The number was to be proposed after measuring.

An input is skipped if the rule does not apply to it, or if C does not define the result. Each of the 581 hand-written rules got inputs until 1,000 had passed:

| Skipped inputs for each one that passed | Rules |
|---|---|
| 0 | 241 |
| up to 3 | 171 |
| 3 to 19 | 156 |
| 19 to 99 | 12 |
| 252 | 1 |

The highest one is `add_inverted` on ARM, because its constant must fit after all bits are inverted. A rule of the reviewer that only applies to the constant 50 skips 3,227.

Options:

- **a. More than 1,000 skipped inputs for each one that passed (recommended).** This is 4 times above the highest hand-written rule, and 3 times below the example.
- **b. 500.** Stricter, but only 2 times above `add_inverted`.
- **c. 100.** `add_inverted` would then fail, although it passed for 1,000 inputs.

In `vb check-rules`, such a rule is an error. In `vb prove`, the solver still decides, and the counts are shown with its answer.

Blocks the merge of the prover.

### Q77. The alignment of vectors, again: the reason was wrong

[You approved](decisions.md#applying-rules-) that vectors are aligned like their elements (Q56). **The question gave you a wrong reason: "None of our ABIs says anything about vectors".** Three of the four real ones do. This only concerns programs that use GCC's vector extension:

| ISA | What the ABI says | Clang and GCC here, for 8, 16 and 32 bytes of `int` | Our decision |
|---|---|---|---|
| RV32IM | [Like the elements](https://github.com/riscv-non-isa/riscv-elf-psabi-doc/blob/96c634b/riscv-cc.adoc) | Clang: 8, 16, 32 | 4, as the ABI says |
| ARM | [8, for vectors of 8 and 16 bytes](https://github.com/ARM-software/abi-aa/blob/47ff1c9/aapcs32/aapcs32.rst) | Both: 8, 8, 8 | 4, **which differs** |
| OpenRISC | [8, for vectors of 8 bytes](https://github.com/openrisc/doc) (table 17-2) | No compiler here to compare | 4, **which differs** |
| Lanai | No ABI document is known | Clang: 8 and 16, 32 not tried | 4 |

If the alignment differs, a structure or array that contains a vector can have another layout than in code from another compiler. Then the two cannot share it.

For OpenRISC, the manual is not clear. Its stack is only aligned to 4, and the ABI also uses 4 for `long long`, because no 32-bit processor needs 8. It mentions a vector extension that may need more, which our version does not have.

Options:

- **a. Follow the ABI on ARM, and keep the rest (recommended).** ARM aligns a vector to its size, but at most to 8, which its stack allows. For vectors below 8 bytes, the ABI says nothing, and this is what GCC and Clang both do. The other ISAs keep the alignment of the elements, OpenRISC with a note in the documentation. The value comes from the ABI description in `isa-spec`. It needs a trial, to see that LLVM's copies of structures still work.
- **b. Also use 8 on OpenRISC.** This follows the table, but local vectors would then be an error, because the stack is only aligned to 4.
- **c. Like a, but ARM's vectors below 8 bytes are aligned like their elements.** The ABI allows it, but a vector of four `char` then has 1 instead of the 4 of GCC and Clang.
- **d. Keep the decision for all ISAs,** with the right reason and a documented difference on ARM.

Blocks the merge of the known crashes (#33), because the alignment is part of it.

### Q78. Small vectors as arguments and results of functions

Today this is a clear error, for example for `v f(v *a)` with a vector of two `int`. Four of GCC's tests need it. [Calculations with vectors](decisions.md#calculations-with-vectors) work without it, as long as no vector is passed to or returned from a function.

- **a. Keep the error in version 1 (recommended).** It is rare in embedded C.
- **b. Do what each ABI says.** RISC-V passes a vector like a structure, so up to 8 bytes in registers and larger ones by address. ARM uses two or four registers. OpenRISC and Lanai keep the error.

Passing each element like an argument of its own is not an option, because it contradicts the ABI of RISC-V, for example for vectors of 16 bytes.

Blocks nothing.
