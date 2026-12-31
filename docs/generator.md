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
| `Idioms.inc` | The instructions for calls, returns and jumps | `idioms.rs` |
| `Rules.inc` | The rules, in the order in which to try them, and the `combine` rules in the order of the file | `rules.rs` |
| `Rules.td` | The [pseudo-instructions](instruction-selection.md#applying-rules) for rules whose instructions must stay together. Rules can share one. | `rules.rs` |
| `Target.inc` | Name, machine number, data layout and relocation types | `machine_code.rs` |

The header next to each table describes its format: `Forms.h`, `Relocations.h`, `Idioms.h` and `Rules.h`.

- **`Target.td` has no encodings, assembly text or patterns.** `Forms.inc` and `Rules.inc` have them instead. [Differences](llvm-differences.md) explains why.
- **Results that must differ from an operand** are `@earlyclobber`, for instructions and for the pseudo-instructions of rules. So is the result of a rule if copying a value into its register first could overwrite another operand, or if an earlier instruction of the rule writes it. `Registers::overlaps` in `crates/rules/src/registers.rs` finds these cases, and `Rules.inc` lists them for the code that applies rules after register allocation. LLVM gives two results different registers anyway. A result in a fixed register cannot be `@earlyclobber`. So `Pseudo` in `crates/rules/src/pseudo.rs` leaves this register out of the classes of the operands that such a copy would overwrite.
- **Names** get prefixes (`names.rs`), because TableGen has one namespace for all records, with many of LLVM's own.
- **A file is written only if it changed,** and files that are no longer generated are deleted. A change of a rule therefore compiles very little again.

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
| `cargo test -p cli` | That generating twice changes no file, and how rule files are treated |
| `scripts/compare-trial.sh OUT` | A compiler for trials gives byte for byte the same assembly as the final one, for sets of rules in another order, with fewer and with more rules, also with a new pseudo-instruction. It refuses wrong libraries. |
| `scripts/e2e.sh ISA mc` | The built target. See [testing](testing.md). |
