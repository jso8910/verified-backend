# Working on verified-backend

- Read [docs/decisions.md](docs/decisions.md) first. Follow what is decided. Do not settle an open item without the designer. Record each new decision there, with its date, in the same change as the code.
- The rule-writing LLM submits data through the tool: rules, instruction sequences and choices from fixed lists. It never writes C++, TableGen or Rust, and never edits files. This limit does not apply to agents developing the tool itself.
- Never start a full run of an LLM harness. Only the designer does. Test with the scripted client, and with [small runs](docs/next-steps.md#tests-with-an-llm) that have a small fixed budget.
- Keep the instructions for rule-writing LLMs in `prompts/`, never in Rust code. Keep [the overview of what an LLM does](docs/deterministic-or-llm.md) current.
- Nothing the rule-writing LLM submits is used until its proof succeeds. A timeout is not a proof.
- Keep the checker, generators and templates independent of any one ISA. Take register names, widths and conventions from the ISA specification and ABI.
- Say exactly what is proved, what is only tested and what is trusted. Never describe the whole backend as verified. Keep failed proofs and unsupported cases visible.
- Test the checker with rules that are deliberately wrong, not only with correct ones.
- Keep the codebase clean. Do not copy code, or write a second function that does nearly what an existing one does. Search for an existing helper first, then extend it, or move the shared part to one place. This applies to generated C++ templates, test helpers and scripts too. Near-duplicates are almost always fixable, so treat them as a defect in review.
- Write the tool in Rust. Pin `isa-spec` and LLVM to exact revisions.
- Comment non-obvious logic, invariants and correctness assumptions. Keep documentation clear, concise and current, in the same change as the behavior.
- Keep [docs/attribution.md](docs/attribution.md) current for every new source, idea, dependency or borrowed code. Never invent missing credits.
- Run `cargo fmt --check` and `cargo test` before handing off, and report what actually ran.
