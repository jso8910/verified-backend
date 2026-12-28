# verified-backend

Goal: given an ISA specification and an ABI, produce an LLVM backend. Rust code generates everything that follows mechanically from the inputs. An LLM supplies the rest as rules and instruction sequences, and each one is proved before it is accepted.

Work in progress: the deterministic parts are being built first. Start with [the design decisions](docs/decisions.md).

- ISA and ABI definitions: [isa-spec](https://github.com/jso8910/isa-spec)
- What the generator refuses, and why: [unsupported ISAs](docs/unsupported.md)
- Working rules: [AGENTS.md](AGENTS.md)
- Sources: [attribution](docs/attribution.md)
