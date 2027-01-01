# Generator

**State: built**, in `crates/emit`.

## What it does

It writes a complete target for LLVM, Clang and LLD. The input is a [target model](target-model.md), an ELF machine number and optionally a set of [rules](rules.md). The output is one directory for each target, such as `VBRv32im`, which [the patched LLVM](../llvm/README.md) builds.

Without rules, the target has an assembler, a disassembler and linker support, but cannot compile programs.

## How it works

A target has three kinds of files:

| Kind | Examples | Depends on the ISA |
|---|---|---|
| Fixed C++ and CMake files, from `templates/` | `Rules.cpp`, `FrameLowering.cpp` | Only in marks such as `@ID@`, which stand for names and a few values |
| Tables that the C++ reads | The files below | Completely |
| TableGen files | `Target.td`, `Rules.td` | Completely. `Combiner.td` is fixed. |

| Generated file | Contents | Written by |
|---|---|---|
| `MCTargetDesc/Forms.inc` | Encodings, operands and assembly text of all forms | `forms.rs` |
| `MCTargetDesc/Relocations.inc` | How relocations change bits | `relocations.rs` |
| `Target.td` | Registers and instructions, as LLVM's code generator sees them | `description.rs` |
| `ABI.h` | Roles of registers, alignment and other facts from the ABI | `codegen.rs` |
| `Processor.h` | [Which numbers and addresses the instructions can use](#answers-about-the-processor) | `processor.rs` |
| `Idioms.inc` | The instructions for calls, returns and jumps | `idioms.rs` |
| `Rules.inc` | The rules, in the order in which to try them, and the `combine` rules in the order of the file | `rules.rs` |
| `Rules.td` | The [pseudo-instructions](instruction-selection.md#applying-rules) for rules whose instructions must stay together. Rules can share one. | `rules.rs` |
| `Target.inc` | Name, machine number, data layout and relocation types | `machine_code.rs` |

The header next to each table describes its format: `Forms.h`, `Relocations.h`, `Idioms.h` and `Rules.h`.

- **`Target.td` has no encodings, assembly text or patterns.** `Forms.inc` and `Rules.inc` have them instead. [Differences](llvm-differences.md) explains why.
- **Results that must differ from an operand** are `@earlyclobber`, for instructions and for the pseudo-instructions of rules. So is the result of a rule if copying a value into its register first could overwrite another operand, or if an earlier instruction of the rule writes it. `Registers::overlaps` in `crates/rules/src/registers.rs` finds these cases, and `Rules.inc` lists them for the code that applies rules after register allocation. LLVM gives two results different registers anyway. A result in a fixed register cannot be `@earlyclobber`. So `Pseudo` in `crates/rules/src/pseudo.rs` leaves this register out of the classes of the operands that such a copy would overwrite.
- **Names** get prefixes (`names.rs`), because TableGen has one namespace for all records, with many of LLVM's own.
- **A file is written only if it changed,** and files that are no longer generated are deleted. A change of a rule therefore compiles very little again.

### Answers about the processor

Before any rule is applied, LLVM's general passes choose between programs that do the same, above all for loops. For that, they ask the backend about its processor. `crates/model/src/processor.rs` finds the answers in the ISA description and the ABI:

| Question of LLVM | Answer |
|---|---|
| `isLegalAddressingMode` | What loads and stores of 1, 2 and 4 bytes can add to a register: which numbers, and which other registers, shifted by how much. A larger type needs an instruction for each part, so the numbers of all parts must be possible. |
| `isLegalAddImmediate` | The numbers that one instruction can add to a register, also by subtracting the opposite |
| `isLegalICmpImmediate` | The numbers for which one instruction finds out whether a register is equal to them, so that a conditional branch can use the result. That is a flag that a branch reads, or a register that is 0 only then, if a branch can compare with a register that is always 0. |
| `getRegisterBitWidth` | The width of a register that the allocator may use |
| `getNumberOfRegisters` | How many registers the allocator may use. For vectors, it is LLVM's default and not 0, because LLVM's pass VectorCombine would then leave vectors in some C programs, which [are refused](unsupported.md). |

- **The prover's solver checks what an instruction does,** for all registers that the allocator may use. An instruction counts only if its description is complete and it has no other effect than a result, flags or one access. So one that also changes the address does not count.
- **Known gap: an instruction that reads a flag for any of its operators does not count,** also not for its other operators. On Lanai, these are all loads and stores that add two registers, because they can also add the carry flag. The check of rules does not look at the operator either. It accepts them only after another instruction of the same rule that sets the flag, so such an address would cost one more instruction. Later, that check will look at the operator, and then this exception goes away.
- **Short instructions can only name a part of the registers.** They count if their operands can name at least half of those that the allocator may use. If all were needed, an ISA such as toyshort, whose operands name 8 of 9, would have no offsets at all.
- **Loads that extend the sign count together with those that do not.** On ARM, a load of a signed byte reaches 255 bytes and one of an unsigned byte 4095. The answer is 4095.
- **The rules play no role.** LLVM can choose an address for which a rule is missing. Then the program needs one more instruction.
- **A register alone is always a legal address,** for every type and whatever the instructions can do. LLVM's passes CodeGenPrepare and LoopStrengthReduce rely on this. With another answer they stop with an error, or make a wrong program if LLVM is built without assertions.
- **All other wrong answers make slower code, and not wrong code.** So no proof depends on them.

Two choices for loops are the same for every ISA: `isLSRCostLess` prefers fewer instructions, and only then fewer registers. And LLVM's pass LoopTermFold is on. It removes the counter of a loop that also counts something else, such as an address, and compares that with its last value.

Two more passes of LLVM are on from `-O1`, in `TargetMachine.cpp`:

- **GlobalMerge puts variables together that a function uses together.** Then the function needs only one address, and its instructions add the distances. All of them must fit: `common_offset` in `processor.rs` finds the largest size so that each load, store and addition reaches everything in it. That is 2047 bytes on RV32IM, 32767 on OpenRISC, 511 on Lanai, 255 on ARM and 31 on toyshort. An ISA without such offsets merges nothing.
  - Variables of other files are merged too, and keep their names. Not merged are constants, and variables that another file or a library can replace, or that are marked as `used`. Variables with a section of their own stay in it.
  - With `-fdata-sections`, the linker can no longer remove a merged variable that nothing uses, because it is now in one section with the others. And merged variables are then in `.data..L_MergedGlobals` and `.bss..L_MergedGlobals.1`. So a linker script that places a variable by the name `.data.NAME` or `.bss.NAME` does not find it, and there is no error. Variables with `__attribute__((section))` keep their section. LLVM's RISC-V backend does the same.
  - LLVM's switch for measurements is `-enable-global-merge=false`.
- **TypePromotion calculates with whole registers instead of 8 or 16 bits,** if no overflow can change the result. That saves the instructions that cut a number off. LLVM's switch for measurements is `-disable-type-promotion`.

### A compiler for trials

A trial shall show what the final compiler does with other rules, without building LLVM each time. So `vb generate --for-trials` writes a target that has no rules, and loads them from a small library:

```sh
vb generate TARGETS --rules RULES --for-trials ISA
scripts/build-llvm.sh --targets TARGETS NAME clang llc
vb trial-rules TARGETS $VB_ROOT/build/NAME rules.so --rules OTHER-RULES ISA
llc -TRIPLE-rules=rules.so program.bc
```

- **The library is the same `Rules.inc`** as in the final compiler, compiled alone with the options of the build. In `Rules.cpp`, only the line that includes the table differs. Without `--for-trials`, the target has none of this code.
- **LLVM must know the pseudo-instructions and register classes.** `Trial/Described.txt` in the target lists those that it was built with. The library uses their numbers, so the order and the choice of rules can change. If a rule needs a new one, `vb trial-rules` fails and names the rule. The same holds for a register class that LLVM was not built with, because it could change which registers LLVM chooses: the error lists its registers. Then the first two commands add it at the end, and the old ones stay.
- **A register class that these rules do not need** is accepted, for example after a rule was removed. `vb trial-rules` then warns that the cycles may differ from the final compiler, and lists its registers.
- **A fingerprint** is in the compiler and in the library: a hash of all files of the target, of `llvm/revision`, `llvm/fixed.patch` and `scripts/build-llvm.sh`. The compiler stops if they differ, and also if it gets no library. Before it compiles anything, `vb trial-rules` compares the files too, and looks for the fingerprint in the object file of `Rules.cpp`. It does not see whether `llc` was linked again after that. Such an old `llc` stops when it loads the library.
- **The library says which rules are unproved or hand-written,** as text. `vb trial-rules` prints the same on standard error.
- **A failed `vb trial-rules` leaves no library.** It removes the old one first, so nobody can take its rules for the new ones. Only a command line that `vb` cannot read at all leaves the old one there, such as one without `--rules` or with a wrong `--question-seconds`.
- **The library is code.** [What that means](trust.md#rules-of-a-trial).

What the C++ does is on three pages: [machine code](machine-code.md), [instruction selection](instruction-selection.md), and [calls and frames](calls-and-frames.md).

## What is trusted

All of the generator and its templates. They are tested, not proved. An error while generating is always better than a wrong target, so anything unexpected is an error.

## How to test

| Test | What it checks |
|---|---|
| `cargo test -p emit` | The contents of the tables and descriptions, and errors for what cannot be generated |
| `cargo test -p model --test processor` | The answers about the processor for all ISAs, against ranges written by hand. `scripts/e2e.sh ISA mc` compares them with what the assembler accepts, just inside and just outside of each limit. |
| `scripts/e2e.sh ISA mc`, `loops_without_counter` | That a small loop in C has no counter of its own |
| `scripts/e2e.sh ISA mc`, `merged_variables` | Which variables are merged and which are not, just inside and just outside of the largest size, and programs with them in two files |
| `scripts/e2e.sh ISA mc`, `promoted_calculations` | That LLVM promotes some functions, and programs with numbers that overflow, have a sign or count |
| `scripts/e2e.sh ISA mc`, `plain_addresses` | That types which need accesses at many offsets compile, also if LLVM hears that there are no offsets |
| `cargo test -p cli` | That generating twice changes no file, and how rule files are treated |
| `scripts/compare-trial.sh OUT` | A compiler for trials gives byte for byte the same assembly as the final one, for sets of rules in another order, with fewer and with more rules, also with a new pseudo-instruction. It refuses wrong libraries. |
| `scripts/e2e.sh ISA mc` | The built target. See [testing](testing.md). |
