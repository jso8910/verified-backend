# Toy ISAs

**State: built**, in `crates/toy-isas`.

## What it does

It provides small invented ISAs that test the generator. Each one has features that make backends difficult. No LLM can know a backend for them from elsewhere, so they are also the first test of the [harnesses](harnesses.md).

| ISA | Encoding | What it tests |
|---|---|---|
| `toymin` | 32 bits, little-endian, 16 registers | The minimum for C: no multiplication or division, no zero register, no sign-extending loads. Branches compare two registers. |
| `toyflags` | 32 bits, big-endian, 16 registers | Condition flags that every arithmetic instruction overwrites, and one delay slot |
| `toyshort` | 16 bits, little-endian, 8 registers | Two-address instructions, immediates of at most 8 bits, short branches, and constants near the code. A jump through a register can only name `r4` to `r7`, and the ABI reserves the flags |
| `toymixed` | 16, 32 and 48 bits, little-endian, 32 registers | A zero register, operands in scattered fields, 32-bit immediates and conditional moves |
| `toytiny` | 16 bits, 4 registers that operands can name, values of 2 bits | Only [every choice of registers](register-choices.md#every-choice-of-registers) in proofs. No compiler is generated for it. `toytiny0` is the same with a register that is always 0. |

## How it works

- Each ISA is a `Machine` with an `Abi`, like the real ones in `isa-spec`. The comment at the start of each file has its encodings.
- **`random.rs`** makes valid ISAs with random encodings: byte order, instruction sizes, field layouts and delay slots all vary. They test encoding and decoding.
- **`rejected.rs`** has ISAs that the generator must refuse, one for each case in [unsupported ISAs](unsupported.md). Each is `toymin` with one change.
- **`asm.rs`** is a small assembler with labels, for tests that run toy programs without LLVM.

The [hand-written rules](../tests/unproved-rules) of the four toy ISAs are for tests only.

## What is trusted

Nobody builds these CPUs, so the definitions cannot be wrong about hardware. But a toy that does not have the features above would test less than it claims, so its tests compare it with its description.

## How to test

`cargo test -p toy-isas` checks:

- encodings, against the tables in the files' comments
- what each instruction does, against separate calculations in Rust, including that everything else stays unchanged
- small programs with calls, delay slots, loops and constants near the code
- that random ISAs encode and decode correctly, and that they really vary
