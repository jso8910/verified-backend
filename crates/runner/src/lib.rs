//! Starts the agents of a run, which are processes of Claude Code. Counts their tokens,
//! keeps the budget, and stops and continues them. It contains no text for an LLM.
//!
//! `docs/harnesses.md` describes the design.
pub mod messages;
pub mod process;
pub mod tokens;
