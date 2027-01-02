//! Starts and ends the server, and says how to reach it.
use std::{
    collections::BTreeMap,
    fs::OpenOptions,
    io::Write,
    net::{Ipv4Addr, SocketAddr},
    os::unix::fs::OpenOptionsExt,
    path::Path,
    sync::{Arc, mpsc},
    thread,
};

use harness::{
    Optimization, Run,
    tools::{Answer, Description, descriptions},
};
use rand::{TryRng, rngs::SysRng};
use serde_json::{Value, json};
use tokio::{net::TcpListener, runtime};

use crate::{
    agents::{Activity, Agents, Role},
    calls::{ToolCall, Tools},
    http,
    prompt::optimization::tools_of,
};

/// The header with the name of the agent.
pub const AGENT: &str = "X-VB-Agent";
/// Agents call the tools `mcp__vb__...`.
const NAME: &str = "vb";
/// For one call. This is the default of Claude Code. Without it, a call that shows no
/// progress has less time.
const TIMEOUT_MILLISECONDS: u32 = 100_000_000;

/// A server that accepts calls, for as long as the closure of [`serve`] runs.
pub struct Server {
    address: SocketAddr,
    key: Arc<Key>,
    agents: Agents,
    roles: Vec<Role>,
}

/// What a caller must know. It has no `Debug`, so that it is in no log or error.
pub struct Key(String);

impl Key {
    fn new() -> Result<Self, String> {
        let mut bytes = [0; 32];
        let random = SysRng.try_fill_bytes(&mut bytes);
        random.map_err(|error| format!("cannot make a key: {error}"))?;
        Ok(Self(bytes.iter().map(|b| format!("{b:02x}")).collect()))
    }

    /// Takes the same time for each wrong key of this length.
    pub fn is(&self, other: &[u8]) -> bool {
        let pairs = self.0.bytes().zip(other);
        self.0.len() == other.len() && pairs.fold(0, |all, (a, b)| all | (a ^ b)) == 0
    }
}

/// Starts the server, and calls `action` when it accepts connections. When `action`
/// returns or panics, no new call is accepted. Returns after the running calls have
/// ended and are in the log. That can take as long as their proofs, because nobody can
/// stop the solver earlier.
pub fn serve<T>(run: &Run, action: impl FnOnce(&Server) -> T) -> Result<T, String> {
    let call = |agent: &str, tool: &str, arguments: &Value| {
        written(run.call_json(agent, tool, arguments)?)
    };
    serve_tools(descriptions(), call, action)
}

/// The same for an optimization, with the tools of each role. A call of `wait_for_news` ends
/// only when somebody has called [`Optimization::stop_waiting`], so `action` must do that.
pub fn serve_optimization<T>(
    run: &Optimization,
    action: impl FnOnce(&Server) -> T,
) -> Result<T, String> {
    let shows_shares = run.shows_shares();
    let roles = [Role::Agent, Role::Orchestrator, Role::Reporter];
    let call = |agent: &str, tool: &str, arguments: &Value| {
        written(run.call_json(agent, tool, arguments)?)
    };
    serve_roles(
        roles
            .map(|role| (role, tools_of(role, shows_shares)))
            .into(),
        call,
        action,
    )
}

fn written(answer: Answer) -> Result<String, String> {
    serde_json::to_string(&answer).map_err(|error| error.to_string())
}

/// The same for any tools. `call` gets the agent, the tool and its arguments, and
/// answers in a thread of its own. Tests use it for tools that a run does not have.
pub fn serve_tools<T>(
    tools: Vec<Description>,
    call: impl Fn(&str, &str, &Value) -> Result<String, String> + Sync,
    action: impl FnOnce(&Server) -> T,
) -> Result<T, String> {
    serve_roles(BTreeMap::from([(Role::Agent, tools)]), call, action)
}

/// The same with a list of tools for each role. An agent sees and calls only the tools of the
/// role with which it is registered. `call` never gets a call of another tool.
pub fn serve_roles<T>(
    tools: BTreeMap<Role, Vec<Description>>,
    call: impl Fn(&str, &str, &Value) -> Result<String, String> + Sync,
    action: impl FnOnce(&Server) -> T,
) -> Result<T, String> {
    let agents = Agents::default();
    let key = Arc::new(Key::new()?);
    let (calls, queue) = mpsc::channel::<ToolCall>();
    let explain = |error| format!("cannot start the server: {error}");
    let runtime = runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(explain)?;
    // Only this computer can reach it, and the system chooses the port.
    let listener = runtime.block_on(TcpListener::bind((Ipv4Addr::LOCALHOST, 0)));
    let listener = listener.map_err(explain)?;
    let address = listener.local_addr().map_err(explain)?;
    thread::scope(|scope| {
        // Calls borrow the run, which tasks of the runtime cannot.
        let call = &call;
        scope.spawn(move || {
            for waiting in queue {
                // If there is no thread left, the call is dropped, and the agent gets an
                // error.
                let _ = thread::Builder::new().spawn_scoped(scope, move || waiting.answer(call));
            }
        });
        // Dropped before the scope waits for the calls, also if `action` panics. That
        // closes all connections and the queue.
        let runtime = runtime;
        let roles = tools.keys().copied().collect();
        let tools = Tools::new(tools, agents.clone(), calls);
        runtime.spawn(http::listen(
            listener,
            Arc::clone(&key),
            agents.clone(),
            tools,
        ));
        Ok(action(&Server {
            address,
            key,
            agents,
            roles,
        }))
    })
}

impl Server {
    /// Lets an agent call tools. Refuses a name that is registered now, or that has
    /// other characters than letters, digits, `-` and `_`. If there are several roles, use
    /// [`Self::register_as`], because nobody may get the tools of another role by mistake.
    pub fn register(&self, agent: &str) -> Result<(), String> {
        match self.roles[..] {
            [role] => self.register_as(agent, role),
            _ => Err(format!("nobody said which role the agent {agent} has")),
        }
    }

    /// The same with a role, which must be the same each time.
    pub fn register_as(&self, agent: &str, role: Role) -> Result<(), String> {
        match self.roles.contains(&role) {
            true => self.agents.register(agent, role),
            false => Err(format!("no agent can have the role {role:?} here")),
        }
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

    /// Writes the configuration to a new file that only this user can read. Whoever calls
    /// this deletes the file as soon as the agent has ended.
    pub fn write_configuration(&self, agent: &str, path: &Path) -> Result<(), String> {
        let mut options = OpenOptions::new();
        let file = options.write(true).create_new(true).mode(0o600).open(path);
        let written =
            file.and_then(|mut file| file.write_all(self.configuration(agent).as_bytes()));
        written.map_err(|error| format!("cannot write {}: {error}", path.display()))
    }

    pub fn activity(&self, agent: &str) -> Activity {
        self.agents.activity(agent)
    }
}
