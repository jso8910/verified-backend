//! Accepts connections, and lets only registered agents with the key through. `rmcp`
//! does the rest: it refuses a foreign `Host` or `Origin` header and huge requests, and
//! reads the messages.
use std::{sync::Arc, time::Duration};

use hyper::{
    Request, Response, StatusCode, body::Incoming, header::AUTHORIZATION, server::conn::http1,
    service::Service, service::service_fn,
};
use hyper_util::{rt::TokioIo, service::TowerToHyperService};
use rmcp::transport::streamable_http_server::{
    StreamableHttpServerConfig, StreamableHttpService, session::never::NeverSessionManager,
};
use tokio::net::TcpListener;

use crate::{
    agents::Agents,
    calls::Tools,
    server::{AGENT, Key},
};

/// Runs until the runtime ends.
pub async fn listen(listener: TcpListener, key: Arc<Key>, agents: Agents, tools: Tools) {
    // Without sessions, each request stands for itself, so an agent whose process starts
    // again can go on at once.
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .enforce_origin_validation();
    let sessions = Arc::new(NeverSessionManager::default());
    let mcp = StreamableHttpService::new(move || Ok(tools.clone()), sessions, config);
    let mcp = TowerToHyperService::new(mcp);
    loop {
        let Ok((stream, _)) = listener.accept().await else {
            // For example, too many files are open. Trying again at once would not help.
            tokio::time::sleep(Duration::from_millis(100)).await;
            continue;
        };
        let (key, agents, mcp) = (Arc::clone(&key), agents.clone(), mcp.clone());
        let service = service_fn(move |request| {
            let may_call = may_call(&request, &key, &agents);
            let answer = may_call.then(|| mcp.call(request));
            async move {
                match answer {
                    Some(answer) => answer.await,
                    None => {
                        let mut refusal = Response::default();
                        *refusal.status_mut() = StatusCode::UNAUTHORIZED;
                        Ok(refusal)
                    }
                }
            }
        });
        tokio::spawn(http1::Builder::new().serve_connection(TokioIo::new(stream), service));
    }
}

fn may_call(request: &Request<Incoming>, key: &Key, agents: &Agents) -> bool {
    let headers = request.headers();
    let given = headers.get(AUTHORIZATION);
    let given = given.and_then(|value| value.as_bytes().strip_prefix(b"Bearer "));
    let agent = headers.get(AGENT).and_then(|value| value.to_str().ok());
    given.is_some_and(|given| key.is(given)) && agent.is_some_and(|name| agents.is_registered(name))
}
