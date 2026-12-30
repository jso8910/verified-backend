//! Translates between MCP and the tools of a run.
use std::{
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
    agents::{Agents, Running},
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
    tools: Arc<[Tool]>,
}

impl Tools {
    pub fn new(tools: Vec<Description>, agents: Agents, calls: mpsc::Sender<ToolCall>) -> Self {
        let tools = tools.into_iter().map(|tool| {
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
        });
        Self {
            agents,
            calls,
            tools: tools.collect(),
        }
    }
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
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(self.tools.to_vec()))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        // The runner wrote this header, and the LLM cannot see or change it.
        let parts = context.extensions.get::<hyper::http::request::Parts>();
        let agent = parts.and_then(|parts| parts.headers.get(AGENT)?.to_str().ok());
        let agent = agent.unwrap_or_default().to_owned();
        let running = self.agents.begin(&agent, &request.name);
        let running =
            running.ok_or_else(|| ErrorData::invalid_request("this agent may not call", None))?;
        let (answer, mut waiting) = oneshot::channel();
        let call = ToolCall {
            agent,
            tool: request.name.into_owned(),
            arguments: Value::Object(request.arguments.unwrap_or_default()),
            answer,
            running,
        };
        let ending = |_| ErrorData::internal_error("the server is ending", None);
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
        let answer = answer.unwrap_or_else(|_| Err("the server could not start the call".into()));
        let result = match answer {
            Ok(text) => CallToolResult::success(vec![ContentBlock::text(text)]),
            Err(text) => CallToolResult::error(vec![ContentBlock::text(text)]),
        };
        Ok(result.into())
    }
}
