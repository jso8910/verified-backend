# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q138. Is the stack pointer aligned in functions that call nothing?

Found while looking for the reason why `-mstackrealign` changed something. In functions that call nothing, our compiler only makes the frame as large as needed. A function with 12 bytes of variables moves the stack pointer by 12 on RV32IM, ARM and Lanai (tried). LLVM allows this, because our `FrameLowering.h` does not set `TransientStackAlignment`, and the default is 1 (checked in LLVM's code).

- **The RISC-V ABI forbids it:** "the stack pointer must remain aligned throughout procedure execution" (riscv-cc.adoc, checked). There, the alignment is 16.
- **For ARM,** 4 bytes are enough inside a function, according to the agent. For Lanai and OpenRISC, nobody has checked it.
- **It breaks an assumption of [the check of the stack pointer](decisions.md#the-stack-pointer-inside-a-rule):** you decided that the proof assumes the stack pointer to be aligned to the one number of the ABI, also for ARM. In these functions, it is not. No wrong program is known.

- **a. Always align to the number of the ABI, on all ISAs (recommended).** This is one more argument in `FrameLowering.h`, and makes the assumption true. It costs some stack in small functions. Then `-mstackrealign` has nothing more to do, but stays an error.
- **b. A second number for each ABI in `isa-spec`:** the alignment inside a function, 16 for RISC-V and 4 for ARM. This saves stack on ARM, but changes `isa-spec`, and the proof would need this number instead.
- **c. Only document it.** Then the proof relies on something that is not true, so I advise against it.

I would build it in the branch of the stack pointer check, which repeats the prover's tests anyway. The size and the instructions are measured.

Blocks the merge of the stack pointer check.

### Q139. When does a file really need unwinding?

You decided that `-fexceptions` and the options for unwind tables get a warning, but that [a file that really needs unwinding](decisions.md#c-features-that-have-no-effect) stays an error. LLVM's IR shows three cases, tried with small C files by the agent:

1. Builtins of the compiler, such as `__builtin_eh_return` and `__builtin_unwind_init`
2. `cleanup` variables, which are what your warning is about
3. Calls of the library for unwinding, such as `_Unwind_Backtrace`. For the compiler, these are normal calls.

- **a. An error for 1, and for 3 if the file calls a function whose name starts with `_Unwind_`, or takes its address (recommended).** Without tables, such a call can only give a wrong or empty result. The error also comes without `-fexceptions`, because the tables are missing then too. A call that LLVM inserts itself for 2 does not count. For 2, only the warning.
- **b. An error only for 1.** Then a program that calls `_Unwind_Backtrace` compiles, and gets no result.

Blocks a small part of the clear errors.

### Q140. What happens to `-fdenormal-fp-math`?

You decided that it may be [ignored with a reason](decisions.md#c-features-that-have-no-effect), and to be asked again if one of these options can change the result of a correct program. The reason was that it only permits something. LLVM's documents disagree about that. The coordinator read both:

- **Clang's manual:** the option selects "which denormal numbers the code is permitted to require". Then ignoring it is fine.
- **LLVM's language reference:** with `positive-zero` or `preserve-sign`, "a floating-point operation must treat any input denormal value as zero". Our library functions keep denormal numbers, which are extremely small ones. So `x * 2.f` can give such a number where LLVM asks for 0.

`-ffast-math` does not set this option for our targets (tried on RV32IM), so an error would not affect it.

- **a. An error for every value except `ieee` (recommended).** That is the default, and what our compiler does.
- **b. Ignore it, and document the difference.**
- **c. A warning once per file.**

Blocks a small part of the clear errors.

The next one is Q141.
