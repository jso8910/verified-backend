# verified-backend

Goal: given an ISA specification and an ABI, produce an LLVM backend. Rust code generates everything that follows mechanically from the inputs. An LLM supplies the rest as rules and instruction sequences, and each one is proved before it is accepted.

Work in progress: the deterministic parts are being built first. Start with [the design decisions](docs/decisions.md).

- ISA and ABI definitions: [isa-spec](https://github.com/jso8910/isa-spec)
- How rules are written: [rule files](docs/rules.md)
- What the generator refuses, and why: [unsupported ISAs](docs/unsupported.md)
- Working rules: [AGENTS.md](AGENTS.md)
- Sources: [attribution](docs/attribution.md)

## Use

```sh
cargo run -p cli -- model rv32im     # print what the generators know about a target
scripts/e2e.sh rv32im model          # compare that with the expected model
cargo run -p cli -- check-rules toymin tests/unproved-rules/toymin.rules   # test hand-written rules
cargo run -p cli -- generate DIR rv32im or1k    # write LLVM targets to DIR
scripts/e2e.sh rv32im mc             # build LLVM with the targets and test their machine code
```

`cargo run -p cli -- list` prints the known ISAs. After an intended change of a model, read the difference and run the second command again with `--update`.

So far, `generate` writes the machine-code layer of a target: registers and instructions, encoder, disassembler, assembly printer and parser, object files and LLD support. It also writes Clang's half of the target: C types and how calls pass their values. The compiler itself is a stand-in that only lets LLVM build. The parts of a target are listed in [llvm/README.md](llvm/README.md).

The machine-code layer is tested, not proved. `scripts/e2e.sh ISA mc` compares LLVM's tools with the ISA's syntax table and the ABI's relocations on random instructions and values. The first run builds LLVM, which takes long. Hand-written cases for the assembler are in [tests/asm](tests/asm). It also compares the LLVM IR of 2,000 random C calls with the ABI.

The model comes from the ISA specification and the ABI, which are trusted. Claims about all operand values are checked with Z3, and tests compare the model with runs of single instructions. The code that derives the model is tested, not proved.
