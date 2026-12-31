//! Connects the agents of a run to its tools, and tells them what to do. This crate
//! starts no agent, and nothing here has to be trusted: only [`harness::Run`] changes
//! rules.
//!
//! - [`serve`] is the MCP server. It knows which agent calls from the connection, and
//!   never from something that an LLM writes.
//! - [`prompt`] is everything that an agent gets. The texts are in `prompts/`.
//!
//! `docs/harnesses.md` describes the design.
mod agents;
mod calls;
mod facts;
mod http;
mod prompt;
mod server;

pub use agents::{Activity, Role};
pub use prompt::{Prompt, ask_for_note, go_on, optimization, prompt, prompt_for};
pub use server::{Server, serve, serve_optimization, serve_roles, serve_tools};
