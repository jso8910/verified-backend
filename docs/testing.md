# Testing

**State: built.** The tests of whole targets are in `crates/cli/tests/mc`, their inputs in `tests`, and the scripts in `scripts`.

## What it does

It checks that a generated target makes correct programs. Tests are the only evidence for this until rules can be proved, and they stay the only evidence for everything that is not a rule.

## How it works

| Command | What it runs | Needs |
|---|---|---|
| `cargo test` | Tests of each crate. Those that need LLVM are skipped and shown as ignored. | |
| `scripts/e2e.sh ISA model` | Compares the [target model](target-model.md) with the expected one | |
| `scripts/e2e.sh ISA mc` | Generates all targets, builds LLVM with them, and runs all tests of one ISA | A long LLVM build the first time |
| `vb check-rules ISA FILE` | Runs each [rule](rules.md) on random inputs | |
| `scripts/check-llvm-patch.sh NAME` | Tests [the LLVM patch](../llvm/README.md) alone | An LLVM build |
| `scripts/check-c-tests.sh` | Checks the C test programs themselves, on the host with Clang's sanitizers | Clang |

### Where expected results come from

A test is only useful if the expected result does not come from the code that it tests:

| What is tested | Compared with |
|---|---|
| Encodings and assembly text | The syntax table, and an independent assembler where there is one |
| Relocations and calls | `isa-abi` |
| Random functions | The same calculations in Rust |
| Meanings of special integer operations | LLVM's own code for them, on ISAs without a rule. [Seven](work-list.md#the-catalogue) have none, and are compared with a separate calculation in Rust. |
| C programs | The same program on the host |
| Embench | Each program checks its own result |

### Programs

- **[C programs](../tests/c)**, one for each topic, at four optimization levels.
- **[Embench](../tests/embench)**, a set of programs for embedded processors by other authors, at `-O2` and `-Os`.

The hand-written rules for OpenRISC cover all special integer operations, and those for Lanai cover counting ones and zeros. The other ISAs have none, so their tests run LLVM's code for these.

They run in the [simulator](simulator.md). RV32IM, OpenRISC and ARM programs also run in QEMU, which knows these ISAs from its own source.

### Speed and size

These tests also write the number of executed instructions and the size of each program to `*.quality` files. `scripts/compare-quality.sh BEFORE AFTER` compares two runs. Executed instructions are not time.

## What is trusted

The simulator and the ISA specification, except where QEMU or another assembler checks them too. Random tests can miss mistakes, so a passed test is never a proof.

## How to test

The tests of the tests are:

- `scripts/check-c-tests.sh`, which looks for undefined behavior in the C programs.
- Rules and ISAs that are wrong on purpose, which must be refused, in `cargo test -p rules` and `cargo test -p model`.

Report which tests ran, and which did not. Tests that need LLVM do not run in `cargo test`.
