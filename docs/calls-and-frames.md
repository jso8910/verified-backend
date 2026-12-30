# Calls and frames

**State: built.** The C++ is in `crates/emit/templates`.

## What it does

It handles everything about a function that is not a calculation: arguments and results, the stack frame, branches, words near the code and delay slots. The ABI and the [target model](target-model.md) say what is needed. The instructions come from the [rules](rules.md) or from the model's idioms.

## How it works

| Part | File | How it works |
|---|---|---|
| Arguments in C | `Clang/ABIInfo.cpp`, `Clang/TargetInfo.cpp` | Decide the sizes of C types, and which arguments go by pointer |
| Arguments in the backend | `CallLowering.cpp` | Gives each word of an argument its place, by the same method as `Abi::assign` in `isa-abi` |
| Calls, returns, jumps | `Idioms.cpp`, `AsmPrinter.cpp` | Each is one pseudo-instruction until the program is printed. Then the instructions from `Idioms.inc` replace it. |
| Stack frames, spills, copies | `FrameLowering.cpp`, `InstrInfo.cpp`, `RegisterInfo.cpp` | Ask the rules for each addition, load, store or copy. Without a fitting rule, that is an error. |
| Conditional branches | `Branches.cpp` | Tells LLVM how to read, change and measure them. They stay one pseudo-instruction until late. |
| Words near the code | `WordPlacement.cpp` | Places large constants and addresses where the loads that need them can reach them |
| Delay slots | `DelaySlotFiller.cpp` | Moves instructions from before a branch into its slots. Slots that stay free get a no-operation while printing. |

### Structures in memory

Clang passes a structure of up to 64 bytes as an array of its words, and a larger one with LLVM's `byval`: the backend gets its address, and copies the words. Both ways put the words in the same places. This only happens if the ABI passes such a structure directly. Of the public ISAs, that is only ARM.

- **The caller** first reserves the space on the stack. It copies the words that go there, and only then fills the argument registers, because the copy can change them.
- **The copy** is a call of `memcpy`. Its three arguments are in registers, so it needs no space on the stack and cannot overwrite what is already there. Short copies, up to LLVM's limit (8 words, and 4 with `-Os`), use single loads and stores. So does an ABI with fewer than 3 argument registers.
- **The callee** gets the address of its own copy, which it may change. If all words are on the stack, that is where they are. If the first ones are in registers, it stores them right below the others. If that is not possible, because the address would not be aligned or the call pushes something in between, it copies the whole structure into its frame.

### After register allocation

The order of these passes matters:

1. **Frames.** Offsets in the stack frame become known. An access to the frame is a pseudo-instruction until then, because the offset decides which rule applies. If a large offset needs a register, LLVM's register scavenger finds one.
2. **Words near the code** are placed. The pass assumes that every branch grows as much as it can, so later passes cannot move a word out of reach.
3. **Branch relaxation**, LLVM's own pass, makes branches longer that do not reach their target. A long jump needs registers for the address. If none is free, it saves two and restores them before the target.
4. **Branches expand** into their instructions.
5. **Delay slots** are filled, if the ISA has them. Only instructions from right before the jump go there. One that changes a register or flag that the jump reads, or that uses a register that the jump writes, stays where it is. OpenRISC's manual requires the first (section 6.3.1).
6. **Printing** writes the instructions of calls, returns and jumps, and no-operations in free slots.

Inserted code must not change registers or flags that are in use. [The prover's document](prover.md#what-the-compiler-relies-on-besides-the-proofs) lists each place that inserts code, and what guarantees this.

An instruction's size includes its free delay slots from the start, so distances stay correct.

Decisions about [C calls](decisions.md#c-calls-), [frames and delay slots](decisions.md#code-generation-), and [branches and words near the code](decisions.md#branches-and-words-near-the-code-) have the details.

### The size of a frame

Every function with a frame keeps the stack pointer aligned as the ABI requires, also one that calls nothing. A function that has nothing on the stack and calls nothing leaves the stack pointer where it is. This makes a difference only if calls push the return address, as on Lanai: there, it is not aligned at the start of a function. LLVM makes such frames smaller unless `FrameLowering.h` gives it the same number for them. A large frame can take two steps, one before the registers are saved and one after. The first is rounded, so that the stack pointer is aligned in between, too.

## What is trusted

The ABI, the idioms that the model found, and all of this C++. It is tested, not proved, also after every rule has a proof.

## How to test

`scripts/e2e.sh ISA mc` runs these tests, in `crates/cli/tests/mc`:

| Test | What it checks |
|---|---|
| `clang_calls` | The IR that Clang writes for random C calls, compared with the ABI. Structures around the limit of 64 bytes must be an array or in memory, whichever is right. |
| `lowered_calls` | LLVM's code for random calls and functions, run in a small interpreter. Every word must be where `Abi::assign` puts it. On every ISA, some arguments are structures in memory. |
| `stack_frames` | Random functions in LLVM's machine code text, run in the simulator. It also checks saved registers, the stack pointer and the caller's stack, as well as copies, long jumps and delay slots. LLVM prefers rules there that must [never move the stack pointer](prover.md#the-stack-pointer-between-two-instructions), and the test checks that it uses them only for other values. It decodes the code, too, and checks that no slot changes what its jump reads. If a rule adds a constant with an instruction whose registers must differ, it checks stack addresses with it. Functions with small frames of all sizes keep the stack pointer aligned, and one without a frame does not move it. Functions with [arrays of variable length](../tests/codegen/stack_pointer.c), and one with an array of 100,004 bytes, are compiled with each of LLVM's three register allocators. No value that is copied to or from the stack pointer may have a register class with it. |
| `distances` | Branches and loads of nearby words, close to the limit of their reach |
| `codegen_scaffolding`, `single_function` | That the simplest functions compile and run |

### Compilers that are wrong on purpose

Tried by hand on 29 December 2026, for the check of the stack pointer. The first seven ran on fa8aae8, and the last two on 464dda0.

| Mistake | ISA | Noticed by |
|---|---|---|
| Rules that must never move the stack pointer are used for it | ARM | `stack_frames`, because LLVM's own checks refuse the register |
| The same, and these rules also get the stack pointer in their register classes. Only the simulated interrupts can notice it | ARM | `stack_frames`: the stack pointer is outside the stack |
| A function that calls others gets no frame | Lanai | `stack_frames` |
| No function gets a frame, or every function gets one | Lanai | `stack_frames` |
| The first part of a large frame ignores the bytes that a call pushed | Lanai | `stack_frames` |
| A long jump borrows the frame pointer | OpenRISC | `stack_frames` |
| The epilogue moves the stack pointer above the saved registers before it restores them | toyshort | `c_programs`, only because of the interrupts |
| The second part of a large frame is 4 bytes too large, also when it is removed | Lanai | `stack_frames`: the stack pointer is not aligned. `c_programs` does not notice it |
| Rules that must never move the stack pointer still get it in their register classes | ARM | `cargo test -p rules` (`results_that_are_never_the_stack_pointer`). `stack_frames` does not notice it, because no program there makes LLVM join such a result with the stack pointer |

Two of them are harmless on another ISA:

- **The epilogue on OpenRISC.** No test notices it there, because the ABI protects 128 bytes below the stack pointer, and the simulated interrupts leave them alone. Only the saved registers are still needed at that moment. They are at the top of the frame, at most 11 registers or 44 bytes, however large the frame is. This was read in the code (`outerSize` in `FrameLowering.cpp`, and the ABI in `isa-spec`), and not measured.
- **The long jump on toymixed.** A jump borrows the first two registers, which are never the frame pointer there. The printed code of all 36 test files is the same.
