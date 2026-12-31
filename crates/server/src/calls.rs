//! Translates between MCP and the tools of a run.
use std::{
    collections::BTreeMap,
    sync::{Arc, mpsc},
    time::Duration,
};

use harness::tools::Description;
use rmcp::{
    ErrorData, RoleServer, ServerHandler,
    model::{
        CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
        ListToolsResult, MetaObject, PaginatedRequestParams, ProgressNotificationParam,
        ServerCapabilities, ServerConfig, Tool,
    },
    service::RequestContext,
};
use serde_json::{Value, json};
use tokio::{sync::oneshot, time};

use crate::{
    agents::{Agents, Role, Running},
    server::AGENT,
};

/// Claude Code gives up a call without any sign of life after some minutes.
const PROGRESS: Duration = Duration::from_secs(20);

/// Claude Code writes longer answers to a file, which agents cannot read. This is the
/// most that it allows.
const LONGEST_ANSWER: u32 = 500_000;

/// A call on its way to a thread that answers it.
pub struct ToolCall {
    agent: String,
    tool: String,
    arguments: Value,
    answer: oneshot::Sender<Result<String, String>>,
    running: Running,
}

impl ToolCall {
    /// Ends the call even if the agent does not wait any more.
    pub fn answer(self, call: impl Fn(&str, &str, &Value) -> Result<String, String>) {
        let answer = call(&self.agent, &self.tool, &self.arguments);
        drop(self.running);
        // Nobody waits if the connection is closed.
        let _ = self.answer.send(answer);
    }
}

/// What `rmcp` asks for each message.
#[derive(Clone)]
pub struct Tools {
    agents: Agents,
    calls: mpsc::Sender<ToolCall>,
    roles: Arc<BTreeMap<Role, Vec<Tool>>>,
}

impl Tools {
    pub fn new(
        roles: BTreeMap<Role, Vec<Description>>,
        agents: Agents,
        calls: mpsc::Sender<ToolCall>,
    ) -> Self {
        let describe = |tool: Description| {
            let Value::Object(arguments) = tool.arguments else {
                unreachable!("the arguments of every tool are an object")
            };
            let Value::Object(meta) = json!({
                "anthropic/maxResultSizeChars": LONGEST_ANSWER,
                "anthropic/alwaysLoad": true,
            }) else {
                unreachable!("it is written as an object")
            };
            Tool::new(tool.name, tool.description, arguments).with_meta(MetaObject(meta))
        };
        let roles = roles
            .into_iter()
            .map(|(role, tools)| (role, tools.into_iter().map(describe).collect()));
        Self {
            agents,
            calls,
            roles: Arc::new(roles.collect()),
        }
    }

    /// The tools of the role of this agent. The error is for an agent that has ended.
    fn of(&self, agent: &str) -> Result<&[Tool], ErrorData> {
        let role = self.agents.role(agent);
        let tools = role.and_then(|role| self.roles.get(&role));
        tools.map(Vec::as_slice).ok_or_else(has_ended)
    }

    /// Whether the run may see a call of this tool. A run with one role gets all of them,
    /// because its log shows wrong names too. With several, it cannot know whether the tool
    /// belongs to another role.
    fn may_reach_the_run(&self, agent: &str, tool: &str) -> Result<bool, ErrorData> {
        let own = self.of(agent)?;
        Ok(self.roles.len() == 1 || own.iter().any(|known| known.name == *tool))
    }
}

fn has_ended() -> ErrorData {
    let ended = "your work has ended, and the tools do not answer you any more. Stop here";
    ErrorData::invalid_request(ended, None)
}

/// The agent that sent this request. The runner wrote this header, and the LLM cannot see or
/// change it.
fn caller(context: &RequestContext<RoleServer>) -> &str {
    let parts = context.extensions.get::<hyper::http::request::Parts>();
    let agent = parts.and_then(|parts| parts.headers.get(AGENT)?.to_str().ok());
    agent.unwrap_or_default()
}

impl ServerHandler for Tools {
    fn get_info(&self) -> ServerConfig {
        let capabilities = ServerCapabilities::builder().enable_tools().build();
        let name = Implementation::new("vb", env!("CARGO_PKG_VERSION"));
        ServerConfig::new(capabilities).with_server_info(name)
    }

    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let tools = self.of(caller(&context))?;
        Ok(ListToolsResult::with_all_items(tools.to_vec()))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let agent = caller(&context).to_owned();
        if !self.may_reach_the_run(&agent, &request.name)? {
            // The same for every name, so nobody learns that others have such a tool.
            let text = "you have no tool with this name. Nothing was changed";
            return Ok(CallToolResult::error(vec![ContentBlock::text(text)]).into());
        }
        let running = self.agents.begin(&agent, &request.name);
        let running = running.ok_or_else(has_ended)?;
        let (answer, mut waiting) = oneshot::channel();
        let call = ToolCall {
            agent,
            tool: request.name.into_owned(),
            arguments: Value::Object(request.arguments.unwrap_or_default()),
            answer,
            running,
        };
        let ending = "the run is stopping. Nothing was changed. Do not call again";
        let ending = |_| ErrorData::internal_error(ending, None);
        self.calls.send(call).map_err(ending)?;

        // The first message goes out at once. With the MCP version of 2026-07-28, which
        // Claude Code 2.1.358 uses, it also starts the response.
        let mut ticks = time::interval(PROGRESS);
        let token = context.meta.get_progress_token();
        let mut done = 0.0;
        let answer = loop {
            tokio::select! {
                answer = &mut waiting => break answer,
                _ = ticks.tick() => if let Some(token) = &token {
                    let progress = ProgressNotificationParam::new(token.clone(), done);
                    // If nobody listens any more, the call still ends as usual.
                    let _ = context.peer.notify_progress(progress).await;
                    done += 1.0;
                },
            }
        };
        // Also if the call panicked, which `Run` prevents.
        let answer = answer.unwrap_or_else(|_| {
            let text = "the call did not work, perhaps because this computer is too busy. Look at \
                        `work_list` to see whether something changed, and then try again";
            Err(text.into())
        });
        let result = match answer {
            Ok(text) => CallToolResult::success(vec![ContentBlock::text(text)]),
            Err(text) => CallToolResult::error(vec![ContentBlock::text(text)]),
        };
        Ok(result.into())
    }
}
