# verified-backend

Goal: given an ISA specification and an ABI, produce an LLVM backend. Rust code generates everything that follows mechanically from the inputs. An LLM supplies the rest as rules and instruction sequences, and each one is proved before it is accepted.

Work in progress: the deterministic parts are built. The prover and the LLM are not. Start with [the architecture](docs/architecture.md), which links to a page about each part.

- What is decided, what is open and what to build next: [decisions](docs/decisions.md), [questions](docs/questions.md) and [next steps](docs/next-steps.md)
- ISA and ABI definitions: [isa-spec](https://github.com/jso8910/isa-spec)
- What is deterministic, and what an LLM does: [overview](docs/deterministic-or-llm.md)
- How rules are written: [rule files](docs/rules.md)
- What the generator refuses, and why: [unsupported ISAs](docs/unsupported.md)
- What is different from other LLVM backends: [differences](docs/llvm-differences.md)
- Working rules: [AGENTS.md](AGENTS.md)
- Sources: [attribution](docs/attribution.md)

## Use

```sh
cargo run -p cli -- model rv32im     # print what the generators know about a target
scripts/e2e.sh rv32im model          # compare that with the expected model
cargo run -p cli -- check-rules toymin tests/unproved-rules/toymin.rules   # test hand-written rules
cargo run -p cli -- generate DIR rv32im or1k    # write LLVM targets to DIR
scripts/e2e.sh rv32im mc             # build LLVM with the targets and test them
```

`cargo run -p cli -- list` prints the known ISAs. After an intended change of a model, read the difference and run the second command again with `--update`.

`generate` writes a complete target for LLVM, Clang and LLD: assembler, disassembler, linker support and C compiler. The parts of a target are listed in [llvm/README.md](llvm/README.md). The compiler needs rules for the target's instructions. The only rules so far are [hand-written and unproved](tests/unproved-rules), so `generate` needs `--rules DIR --allow-unproved` for a target that compiles C, and that target is only for tests.

## What is tested

Nothing in a generated target is proved yet. `scripts/e2e.sh ISA mc` builds LLVM, which takes long the first time, and then runs these tests:

- **Assembler, disassembler and linker:** random instructions and values, compared with the ISA's syntax table and the ABI's relocations, and with an independent assembler if there is one. Hand-written cases are in [tests/asm](tests/asm).
- **Calls:** random C calls, compared with the ABI.
- **Instruction selection and stack frames:** random functions in LLVM's languages, run in a simulator.
- **C programs:** [29 programs](tests/c) at four optimization levels, and [Embench](tests/embench) at two. They run in the simulator, and for RV32IM, OpenRISC and ARM also in QEMU.

The simulator uses the same ISA specification as the generator. It finds mistakes in the generator, but not in the specification. QEMU can find both.

The model comes from the ISA specification and the ABI, which are trusted. Claims about all operand values are checked with Z3, and tests compare the model with runs of single instructions. The code that derives the model is tested, not proved.
