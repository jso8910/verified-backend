//! The server: who may call, and where.
use std::net::SocketAddr;

use harness::Run;
use rand::{TryRng, rngs::SysRng};
use serde_json::json;

use crate::agents::{Activity, Agents};

/// The header with the name of the agent.
const AGENT: &str = "X-VB-Agent";
/// Agents call the tools `mcp__vb__...`.
const NAME: &str = "vb";
/// For one call. This is the default of Claude Code. Without it, a call that shows no
/// progress has less time.
const TIMEOUT_MILLISECONDS: u32 = 100_000_000;

/// A server that accepts calls, for as long as the closure of [`serve`] runs.
pub struct Server {
    address: SocketAddr,
    key: Key,
    agents: Agents,
}

/// What a caller must know. It has no `Debug`, so that it is in no log or error.
struct Key(String);

impl Key {
    fn new() -> Result<Self, String> {
        let mut bytes = [0; 32];
        let random = SysRng.try_fill_bytes(&mut bytes);
        random.map_err(|error| format!("cannot make a key: {error}"))?;
        Ok(Self(bytes.iter().map(|b| format!("{b:02x}")).collect()))
    }
}

/// Starts the server, and calls `action` when it accepts connections. When `action`
/// returns or panics, no new call is accepted. Returns after the running calls have
/// ended and are in the log. That can take as long as their proofs, because nobody can
/// stop the solver earlier.
pub fn serve<T>(_run: &Run, action: impl FnOnce(&Server) -> T) -> Result<T, String> {
    // WIP: nothing answers at this address yet.
    let listener = std::net::TcpListener::bind("127.0.0.1:0");
    let listener = listener.map_err(|error| format!("cannot open a port: {error}"))?;
    let address = listener.local_addr().map_err(|error| error.to_string())?;
    Ok(action(&Server {
        address,
        key: Key::new()?,
        agents: Agents::default(),
    }))
}

impl Server {
    /// Lets an agent call tools. Refuses a name that is registered now, or that has
    /// other characters than letters, digits, `-` and `_`.
    pub fn register(&self, agent: &str) -> Result<(), String> {
        self.agents.register(agent)
    }

    /// Refuses all later calls of this agent, until it is registered again. The running
    /// ones end as usual.
    pub fn remove(&self, agent: &str) {
        self.agents.remove(agent);
    }

    /// The text for `--mcp-config`. It has the key, so only this user may read it.
    pub fn configuration(&self, agent: &str) -> String {
        let configuration = json!({ "mcpServers": { NAME: {
            "type": "http",
            "url": format!("http://{}/mcp", self.address),
            "headers": { "Authorization": format!("Bearer {}", self.key.0), AGENT: agent },
            "timeout": TIMEOUT_MILLISECONDS,
            "alwaysLoad": true,
        }}});
        configuration.to_string()
    }

    pub fn activity(&self, agent: &str) -> Activity {
        self.agents.activity(agent)
    }
}
