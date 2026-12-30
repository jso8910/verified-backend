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
| `clang_calls` | The IR that Clang writes for random C calls, compared with the ABI |
| `lowered_calls` | LLVM's code for random calls and functions, run in a small interpreter. Every word must be where `Abi::assign` puts it. |
| `stack_frames` | Random functions in LLVM's machine code text, run in the simulator. It also checks saved registers, the stack pointer and the caller's stack, as well as copies, long jumps and delay slots. LLVM prefers rules there that must [never move the stack pointer](prover.md#the-stack-pointer-between-two-instructions), and the test checks that it uses them only for other values. It decodes the code, too, and checks that no slot changes what its jump reads. If a rule adds a constant with an instruction whose registers must differ, it checks stack addresses with it. Functions with small frames of all sizes keep the stack pointer aligned, and one without a frame does not move it. Functions with [arrays of variable length](../tests/codegen/stack_pointer.c), and one with an array of 100,004 bytes, are compiled with each of LLVM's three register allocators. No value that is copied to or from the stack pointer may have a register class with it. |
| `distances` | Branches and loads of nearby words, close to the limit of their reach |
| `codegen_scaffolding`, `single_function` | That the simplest functions compile and run |
