# verified-backend

Goal: given an ISA specification and an ABI, produce an LLVM backend. Rust code generates everything that follows mechanically from the inputs. An LLM supplies the rest as rules and instruction sequences, and each one is proved before it is accepted.

Work in progress: the deterministic parts are being built first. Start with [the design decisions](docs/decisions.md).

- ISA and ABI definitions: [isa-spec](https://github.com/jso8910/isa-spec)
- What the generator refuses, and why: [unsupported ISAs](docs/unsupported.md)
- Working rules: [AGENTS.md](AGENTS.md)
- Sources: [attribution](docs/attribution.md)

## Use

```sh
cargo run -p cli -- model rv32im     # print what the generators know about a target
scripts/e2e.sh rv32im model          # compare that with the expected model
```

The known ISAs are listed in `crates/cli/src/main.rs`. After an intended change of a model, read the difference and run the second command again with `--update`.

The model comes from the ISA specification and the ABI, which are trusted. Claims about all operand values are checked with Z3, and tests compare the model with runs of single instructions. The code that derives the model is tested, not proved.
