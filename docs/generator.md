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
| `Rules.inc` | The rules, in the order in which to try them | `rules.rs` |
| `Rules.td` | The [pseudo-instructions](instruction-selection.md#applying-rules) for rules whose instructions must stay together. Rules can share one. | `rules.rs` |
| `Target.inc` | Name, machine number, data layout and relocation types | `machine_code.rs` |

The header next to each table describes its format: `Forms.h`, `Relocations.h`, `Idioms.h` and `Rules.h`.

- **`Target.td` has no encodings, assembly text or patterns.** `Forms.inc` and `Rules.inc` have them instead. [Differences](llvm-differences.md) explains why.
- **Results that must differ from an operand** are `@earlyclobber`, for instructions and for the pseudo-instructions of rules. So is the result of a rule if copying a value into its register first could overwrite another operand, or if an earlier instruction of the rule writes it. `Registers::overlaps` in `crates/rules/src/registers.rs` finds these cases, and `Rules.inc` lists them for the code that applies rules after register allocation. LLVM gives two results different registers anyway. A result in a fixed register cannot be `@earlyclobber`. So `Pseudo` in `crates/rules/src/pseudo.rs` leaves this register out of the classes of the operands that such a copy would overwrite.
- **Names** get prefixes (`names.rs`), because TableGen has one namespace for all records, with many of LLVM's own.
- **A file is written only if it changed,** and files that are no longer generated are deleted. A change of a rule therefore compiles very little again.

What the C++ does is on three pages: [machine code](machine-code.md), [instruction selection](instruction-selection.md), and [calls and frames](calls-and-frames.md).

## What is trusted

All of the generator and its templates. They are tested, not proved. An error while generating is always better than a wrong target, so anything unexpected is an error.

## How to test

| Test | What it checks |
|---|---|
| `cargo test -p emit` | The contents of the tables and descriptions, and errors for what cannot be generated |
| `cargo test -p cli` | That generating twice changes no file, and how rule files are treated |
| `scripts/e2e.sh ISA mc` | The built target. See [testing](testing.md). |
