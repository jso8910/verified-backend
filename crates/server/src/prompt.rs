//! What an agent is told. The instructions are files in `prompts/`, and the rest is data.
use std::fmt;

use harness::Run;

/// Everything that an agent gets before its first call. `Display` shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prompt {
    /// The same for every agent and every ISA.
    pub system: String,
    pub first_message: String,
    /// The names, descriptions and arguments of the tools, as the server sends them.
    pub tools: String,
}

impl fmt::Display for Prompt {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let Self {
            system,
            first_message,
            tools,
        } = self;
        write!(
            f,
            "===== System prompt =====\n\n{system}\n\
             ===== Tools =====\n\n{tools}\n\
             ===== First message =====\n\n{first_message}"
        )
    }
}

/// What an agent for these entries gets. `note` is the short note of the agent that
/// worked on them before, if there is one.
pub fn prompt(_run: &Run, _entries: &[String], _note: Option<&str>) -> Result<Prompt, String> {
    // WIP: one of the next commits.
    Err("the prompt is not written yet".into())
}

/// Asks an agent for a short note, before another one takes its place.
pub fn ask_for_note() -> &'static str {
    include_str!("../../../prompts/selection/note.md")
}

/// Tells an agent whose process stopped to go on.
pub fn go_on() -> &'static str {
    include_str!("../../../prompts/selection/go-on.md")
}
