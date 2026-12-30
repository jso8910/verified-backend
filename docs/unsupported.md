# Unsupported

## C features

A compiler that this tool generates refuses these. [Decided](decisions.md#c-features-that-are-refused) on 29 December 2026: it must never ignore or replace one silently if that could change what the program does or what the user asked for.

Each error names the feature and the function, and the line if LLVM knows it. No output file is written, and none of an earlier run stays. The list was made by hand, from about 780 small programs, so it may be incomplete. An operation that is missing here is an error too, with LLVM's name for it.

| Feature | Effect |
|---|---|
| Stopping the program with `__builtin_trap` | An error that names it, as for all rows up to 128-bit floating point |
| Traps of sanitizers, with `-fsanitize-trap` | An error |
| Fences, such as `__atomic_thread_fence`, `__atomic_signal_fence` and `__sync_synchronize` | An error |
| `__builtin_readcyclecounter` | An error |
| `__builtin_readsteadycounter` | An error |
| `__builtin_flt_rounds`, the current rounding mode | An error |
| Most [fixed-point operations](work-list.md#the-catalogue) | An error |
| Calculations, comparisons and conversions with 128-bit floating point, which some ABIs use for `long double` | An error |
| Inline assembly, also with an empty text and `asm goto` | An error. Assembly outside functions, such as `__asm__("nop");`, works: the assembler gets it, and an unknown instruction is an error with its line. |
| [Calculations with vectors](#vectors-in-c), passing and returning them in registers, and vectors of `_Bool` | An error |
| `__builtin_setjmp` and `__builtin_longjmp` | Clang refuses them with an error. [`setjmp` of a C library works](#setjmp-of-a-c-library). |
| `__builtin_call_with_static_chain` | An error, because no ABI here has a register for it |
| `__builtin_stack_address` | An error |
| `__builtin_elementwise_clmul`, `__builtin_elementwise_pext` and `__builtin_elementwise_pdep` | An error |
| `__builtin_return_address` and `__builtin_frame_address` | An error |
| `__builtin_eh_return`, `__builtin_unwind_init` and `__builtin_dwarf_cfa` | An error, because [the tables are missing](#unwinding-the-stack) |
| Calling a function whose name starts with `_Unwind_`, or taking its address | The same |
| `-fdenormal-fp-math` with another value than `ieee` | An error. Our compilers always keep denormal numbers, which are the smallest ones. LLVM's language reference (`denormal_fpenv`) wants them to be treated as zero. |
| `__builtin___clear_cache` | An error |
| Division, remainder and conversion of `_BitInt` with more than 64 bits | An error. The compiler cannot split them into smaller operations yet. |
| `__fp16` | An error |
| `-fstack-protector` and its variants | An error |
| Calls with so many arguments on the stack that the compiler cannot save registers beyond them | An error. It depends on the ISA, the function and the registers that the compiler chooses: 257 `int` can be too many on toyshort, and about 520 on RV32IM, calculated from how far its loads and stores reach. |
| Functions with too many long jumps to the same target | An error, if the registers that these jumps borrow need more code to restore than a jump reaches. Of the public ISAs, only toyshort is affected in practice: 300 `goto` to one label worked, and 400 did not. On RV32IM it would take about 130,000, calculated from how far its jump reaches. |
| `zero_call_used_regs` | An error. This and the next eight had no effect before, and no message. |
| `-mspeculative-load-hardening` and the attribute `speculative_load_hardening` | An error |
| `-fsplit-stack` | An error |
| `-fsanitize=safe-stack` | An error |
| `-mregparm` | An error |
| `-fmemory-profile` | An error. LLVM's pass for it needs addresses with 64 bits. |
| `-fprofile-instr-generate` | An error, but it only says "no relocation for this expression". |
| `-mstack-alignment` | An error |
| `-mstackrealign` | An error |
| The attribute `target("...")` | An error |
| `-fms-hotpatch` | An error |
| `musttail` calls | An error. Other tail calls become normal calls. |
| Stack objects with more alignment than the stack has | An error |
| Position-independent code | An error |
| Thread-local variables | An error |
| Link-time optimization, `-flto` | Clang compiles the file, but LLD refuses it: "could not infer e_machine from bitcode target triple" |

[Known failures](../tests/gcc-torture/known-failures.txt) of GCC's tests need some of these.

Three more errors are only for LLVM IR from other front ends, because our Clang never writes it: arguments and results with an attribute that can change their place, such as `byval` or `inreg`, at the function, at the call or only where the function is declared, calling conventions other than `ccc` and `fastcc`, and thread-local variables. An attribute that a new version of LLVM adds is an error too.

### `setjmp` of a C library

It works if `setjmp` is declared with the attribute `returns_twice`, which Clang adds by itself to a function with this name. LLVM 23.1.7 needs two corrections for it, which are in [our compiler](decisions.md#calls-of-setjmp):

- Without the first, a value that is still needed after `longjmp` can lose its place on the stack to another one.
- Without the second, two variables whose lifetimes do not overlap can get the same place, although the first is still in use after `longjmp`.

As the C standard says, a local variable that changes between `setjmp` and `longjmp` has no known value afterwards, unless it is `volatile`.

### Unwinding the stack

`-funwind-tables`, `-fasynchronous-unwind-tables` and `-fexceptions` are only a warning, once for each file: no tables are made, and functions of the attribute `cleanup` do not run if something unwinds the stack. This is [an exception](decisions.md#c-features-that-have-no-effect), because some build systems always pass these options, also for C. In C, nothing unwinds the stack unless a program or a library does so itself. The warning stays one with `-Werror`, and `-w` does not hide it. A file that does so with the compiler's builtins or the functions `_Unwind_...` is an error, also without these options.

### Ignored with a warning of Clang

| Feature | What happens |
|---|---|
| **`interrupt`**, for functions that handle interrupts | **Such a function would destroy registers of the program that it interrupts,** because it is compiled like any other. Clang only warns that it does not know the attribute. Use `-Werror=unknown-attributes` for such code, which makes it an error. |
| Other attributes that Clang does not know for our targets, and other calling conventions | They have no effect |
| `-fstack-clash-protection` | It has no effect. Clang calls it an unused argument. |
| `-frounding-math`, `-ffp-exception-behavior=strict`, `-ffp-model=strict`, `#pragma STDC FENV_ACCESS ON`, `#pragma STDC FENV_ROUND` and `#pragma float_control` | **They can change results.** Clang warns that the target does not support them, and compiles as without them: rounding is to nearest, and nothing keeps exceptions of floating point. For a program that needs them, use `-Werror=unsupported-floating-point-opt` and `-Werror=ignored-pragmas`. |

### Ignored without harm

Clang drops some options before our code sees them, such as `-pg` and `-fstack-check`. It does so for every target, and an error would need a change of Clang. This is [an approved exception](decisions.md#c-features-that-have-no-effect).

**Options after `-Xclang` are not checked.** They go around the checks of Clang's driver, so an unsupported one can be ignored without a message, or look like a crash. [This is a decision](decisions.md#c-features-that-have-no-effect).

These have no effect either, but a program cannot notice it. Clang has no message for most of them. The documents are those of LLVM 23.1.7:

| Feature | Why it may be ignored |
|---|---|
| `-mno-red-zone`, which Clang calls an unused argument | It forbids to use memory below the stack pointer. Our compilers never do, also where the ABI allows it, as for OpenRISC. (LangRef, `noredzone`) |
| `-mstack-probe-size`, `-mstack-arg-probe`, `-mno-stack-arg-probe` | They change, allow or remove probes of the stack, and our compilers make none. (LangRef, `"stack-probe-size"` and `"no-stack-arg-probe"`: they are about the probes that `"probe-stack"` or the ABI asks for.) |
| `-mrecip` | It allows approximate instructions for `1/x`. Our compilers use none, so the results are more exact. (Clang's User's Manual, `-mrecip`) |
| `-mrelax-all` | It makes the assembler choose the long form of instructions. Our assembler never chooses between two forms. (Clang's User's Manual, `-mrelax-all`) |
| `-fforce-dwarf-frame` without `-g` | It moves tables for debuggers to another section, and there are none. (LLVM's `TargetOptions.h`, `ForceDwarfFrameSection`) |
| Hints for loops that ask for vectors or for interleaving, such as `#pragma clang loop vectorize_width(4)`, `interleave_count(2)` and `#pragma omp simd` | [Clang makes no vectors out of loops](#vectors-in-c), so the loop is compiled as if the hint were not there. Only for OpenMP, Clang counts the rounds in another way, which does not change the results. Hints for unrolling work. If the compiler optimizes, Clang warns "loop not vectorized", but it has no message for `interleave_count` alone, or if `distribute(enable)` stands at the same loop. (Clang's Language Extensions, "Extensions for loop hint optimizations") |
| `__builtin_prefetch` | It is a hint, and does not change what a program does. (LangRef, `llvm.prefetch`) |

### Functions of the C library

LLVM has operations of its own for some functions, for example `-ffast-math` makes one of `sin`. They become a call of the library function again, so a program needs a library that has it. Each has exactly the same meaning, also for NaN, infinities, the sign of 0 and rounding:

| Operation | Function | Why it is the same |
|---|---|---|
| `sin`, `cos`, `tan`, their inverse and hyperbolic functions, `exp`, `exp2`, `exp10`, `log`, `log2`, `log10`, `pow`, `atan2` | The same name | LangRef: the same values as the function of libm, without setting `errno` |
| `lround`, `llround`, `lrint`, `llrint`, `modf` | The same name | The same |
| `ldexp`, `frexp` | The same name | LangRef: they "perform the ldexp function" and "the frexp function". Neither LLVM nor C says which exponent `frexp` gives for infinity and NaN. |
| `__builtin_powi` | `__powidf2` and `__powisf2` of compiler-rt | LangRef leaves the order of the multiplications open. These functions exist for this operation. |
| `__builtin_elementwise_minimum` and `maximum` | `fminimum` and `fmaximum` of C23, never `fmin` and `fmax` | LangRef: `minimum` and `maximum` of IEEE 754-2019, which C23 names for these functions. NaN if an operand is NaN, and -0 is less than 0. Only for a signaling NaN, LangRef allows more results. |
| `__builtin_canonicalize` | `canonicalize` of C23 | Both are the same number, and turn a signaling NaN into a quiet one |

Not every C library has the functions of C23. Then the linker reports a missing symbol.

### Vectors in C

Clang accepts GCC's vector extension, `__attribute__((vector_size(16)))`, for every target:

- Vectors can be copied, and their elements read and written.
- Calculations with vectors are errors, which name the operation and the function.
- Clang makes no vectors out of loops, also if a hint asks for it. A small pass of ours, `KeepLoopsScalarPass` in `TargetMachine.cpp`, marks every loop for this before LLVM's optimizer starts, and again before LLVM would make vectors. Otherwise, a hint could lead to an error, or let LLVM add the elements of a `float` array in another order, which rounds differently.
- **For code outside of loops, only LLVM's estimate of the costs prevents vectors.** It never made one in our tests, but no rule forbids it. If it did, calculations with them would be the errors above. Options for LLVM itself, such as `-mllvm -slp-threshold=-50`, can cause this.
- Functions cannot get or return vectors in registers yet. The error names the function. Large vectors, which go through memory, work.
- Vectors of `_Bool`, which only Clang has, are an error, also if a program only names the type. Eight elements share a byte in memory, and Clang and LLVM disagree about the size if their number is no multiple of 8.
- [A vector is aligned like its elements](decisions.md#applying-rules-), also where the ABI says something else:

| ISA | Alignment of vectors in the ABI | Ours |
|---|---|---|
| RV32IM | [That of the elements](https://github.com/riscv-non-isa/riscv-elf-psabi-doc/blob/96c634b/riscv-cc.adoc) | The same |
| ARM | [8, for vectors of 8 and 16 bytes that map to its containerized vectors](https://github.com/ARM-software/abi-aa/blob/47ff1c9/aapcs32/aapcs32.rst) | **Differs** |
| OpenRISC | 8, for vectors of 8 bytes (table 17-2 of the [manual](https://github.com/openrisc/doc)) | **Differs** |
| Lanai | We know no document | |

LLVM's own compiler for RISC-V also differs from that ABI: it aligns vectors to their size. If the alignment differs, a structure or array with a vector can have another layout, so code from two compilers must not share it.

This does not affect C without the extension.

### Debug information

`-g` and its variants give the warning "debug information is not supported, and left out". If Clang compiles C, it [never becomes an error](decisions.md#line-numbers-and-debug-information), also not with `-Werror`, because many build systems pass `-g`. For a file with LLVM IR that has debug information, `-Werror` makes it an error. The object file is the same as without them: it has no information about lines, variables or types. So a debugger shows only the machine code and the names of functions. [This is a decision](decisions.md#version-1) for version 1.

The compiler removes it [before instruction selection](decisions.md#line-numbers-and-debug-information), also the lines of the instructions. Only the description of each function stays, for `-fstack-usage`. Otherwise, LLVM can make other code with `-g`: `generateCopiesIfRequired` in `llvm/lib/CodeGen/GlobalISel/CSEMIRBuilder.cpp` puts an equal instruction that has a line into its table again. Support for debug information needs another solution, probably a correction there.

## ISAs

The generator refuses an ISA it cannot handle, with an error that names the reason. A wrong backend is worse than none. Each case below has a test ISA that must be refused.

These are limits of this tool, not of LLVM. Most could be added later.

### Two register banks

Some CPUs split their general registers into groups with different abilities. M68k has data registers for arithmetic and address registers for addressing memory. A value may need a copy from one group to the other before it can be used.

The compiler must then choose a group for every value, and the best choice depends on how the value is used. The generator puts every value in one bank, so it would produce instructions that the CPU does not have.

The generator refuses an ISA if two register operands, of the same or different instructions, have no allocatable register in common. Allocatable means 32 bits wide and not reserved by the ABI. An instruction that reaches only some of the registers, such as RISC-V's compressed ones, is not a second bank.

Condition flags are not a second bank. They are handled as side effects of instructions.

### A stack that grows upwards

On nearly every CPU, pushing data lowers the stack pointer. An upward stack reverses the sign of every frame offset, and changes where arguments and saved registers go. The ABI crate and the frame templates assume a downward stack.

### Overlapping encodings

Two instructions overlap when the same bits could mean either one. The CPU, the disassembler and the simulator might then disagree about what a program does. This is an error in the specification, so there is nothing to support. The error names both instructions and shows a pattern that matches both.

A specification may still define a general instruction and give a special case of it another name, such as `mv` for `addi` with zero. That is an alias, not an overlap.

### Accumulator machines

An accumulator machine has one special register that takes part in almost every calculation. `add x` means "accumulator = accumulator + x". The 6502 and many small microcontrollers work this way.

LLVM's register allocator expects many interchangeable registers. With one, every intermediate result competes for the same place. Two values that are needed at once cannot both have it, so allocation can fail outright instead of only producing slow code.

The usual solution treats some memory locations as registers, then turns each operation into load, operate and store after allocation. That is a separate code generation method, and it is not implemented. The generator refuses an ISA in either of these cases:

- An instruction reads and writes a 32-bit register that no operand names, other than the stack pointer or the program counter, and no instruction combines two registers into one that an operand names without using memory. A multiply-accumulate instruction beside normal ones is fine.
- The operands can name too few allocatable registers. They need one for each register operand of the largest instruction, and one more for the address of a spill.

### Register windows

On most CPUs a function saves the registers it needs to memory. With register windows, as on SPARC, the CPU has a large hidden set of registers and shows a function only part of it, the window. A call slides the window along. The caller's "out" registers become the callee's "in" registers, and the callee gets fresh local registers without saving anything.

So the same physical register has different names before and after a call. An argument is written to one name and read from another. The ABI crate gives each argument a single register name, and the frame templates assume that a register keeps its name. The CPU also needs trap handlers that save windows to memory when the hidden registers run out.

The generator refuses an ISA in either of these cases:

- An instruction chooses a register by a number that depends on the state, such as a window pointer.
- An instruction copies several fixed registers to other fixed registers at once. A swap is fine, and so are registers that the ABI does not list, such as those that a trap saves.

### Other limits

| Limit | Reason |
|---|---|
| Registers and pointers must be 32 bits, except for one-bit flags | Version 1 is 32-bit integer code |
| Instructions must be a whole number of bytes, at most 64 bits | LLVM's fixed-width encoding tables work in bytes, and larger encodings use a different interface |
| At most two delay slots | A delay slot is an instruction after a branch that runs even if the branch is taken. Lanai has two after a load into the program counter, and no tested ISA has more. |
| Memory must be one address space | The specification has a single memory |
| A PC-relative load or store must not round the address of the instruction | No relocation in `isa-abi` rounds. The 16-bit ARM instruction set, Thumb, rounds down to a multiple of four when it loads a constant near the code. |
| A register operand must stand for one register, given by that operand alone | The model has one register for each operand, so register pairs do not fit |
| A rule cannot use an instruction with two operands that it only reads and that must be different registers | LLVM cannot guarantee this, because both can be the same value. No known ISA has such an instruction. [Decision](decisions.md#rule-files-) |
| Nothing may write a register that the ABI calls hard-wired | Such a write would be lost, and the specification must say so |
| One instruction each must do nothing, jump to a label, jump to a register and return, without other effects | The generators use them, and no rule supplies them |
| A call must be one instruction, or up to three: save the return address in a register, push it if the ABI wants it on the stack, and jump | The generators do not search for other sequences. A call through a register is optional. |
| A return address on the stack must be pushed by the call, not stored below the stack pointer | The generator only knows how many bytes a call pushes, so local variables could overwrite it. [Decision](decisions.md#mistakes-found-by-a-review-of-main) |
| In an operand that is a list of registers, bit N must stand for register N | The assembler and the disassembler take this for granted, so a list with other registers would be written wrongly. [Decision](decisions.md#mistakes-found-by-a-review-of-main) |

### In sequences of instructions

An ISA can have these instructions, but [a sequence](target-model.md#sequences-of-instructions), and so a rule, cannot use them:

| Instruction | Reason |
|---|---|
| Has effects that the ISA does not describe | Nobody could say what the sequence does |
| Accesses another number of bytes than 1, 2, 4, 8 or 16 at once | Values have at most 128 bits, and alignment is only defined for powers of two |
| Uses a register with another width than its own, or an operand that can name registers of several widths | The solver would take it for two registers |
| Writes a register or a byte twice, for the operands and the state that it runs with | The ISA does not say which value stays |

### Cases with limits

Two more cases are accepted, with limits. If an instruction with delay slots writes the address after them when it does not jump, and instructions differ in size, the generators cannot tell that this is a conditional branch. An address other than a base register plus an offset is accepted, but the generators cannot use it for stack slots.

## OpenRISC chips without optional instructions

The manual divides instructions into two classes. Every chip has class I, and class II is optional (OpenRISC 1000 Architecture Manual 1.4, table 5-1). **Our OpenRISC compiler needs a chip with all class II instructions that its rules use.** For [the hand-written rules](../tests/unproved-rules/or1k.rules), these are:

- `l.mul`, `l.muli`, `l.div`, `l.divu`
- `l.ror`, `l.rori`
- `l.cmov`, `l.ff1`, `l.fl1`
- `l.extbs`, `l.extbz`, `l.exths`, `l.exthz`

The rules of a later run can need others. On a chip without one of them, a program stops with an illegal instruction.

**An OR1200 with its default settings does not run our programs.** It lacks these, and needs `OR1200_IMPL_ALU_ROTATE` for them:

- `l.ror` and `l.rori`
- `l.slli`, `l.srli` and `l.srai`, although these are class I. They share an opcode with `l.rori`, and the whole opcode is switched off without rotations. This is so since a change of 20 October 2013 (`26febe3`), which was about `l.ror`, so it is probably a mistake there.

It has all the others. This comes from reading `rtl/verilog/or1200_ctrl.v`, `or1200_alu.v` and `or1200_defines.v` of [the OR1200](https://github.com/openrisc/or1200) at revision `83ac6b4` on 29 December 2026. Nobody simulated the core.
