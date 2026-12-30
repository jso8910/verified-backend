# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q142. Which library accepts the connections of the server?

[`rmcp`](decisions.md#harnesses-for-the-llm) understands MCP over HTTP, but it does not listen on a port. Something small has to accept the connections. rmcp's own tests use `axum` or `hyper`. Checked on 29 December 2026 on crates.io: all three have the MIT license.

- **a. `hyper` and `hyper-util` (recommended).** About 20 lines of our own accept the connections. rmcp can use both itself, for a client.
- **b. `axum`.** Less code of our own, but more dependencies. It is built on `hyper`.

With both, two more things are named directly:
- `crates/server` names some libraries that rmcp needs anyway: `tokio`, `tokio-util`, `http` and `http-body-util`.
- `crates/harness` needs `schemars` (MIT), which rmcp uses to describe the arguments of the tools. The descriptions then come from the comments in the code, and are not written twice.

Blocks the part of B4 that accepts connections. The tools, the prompts and B5 continue.

The next one is Q143.
