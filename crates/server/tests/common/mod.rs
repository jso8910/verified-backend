//! A client that speaks just enough MCP over HTTP to play an agent.
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpStream,
    time::Duration,
};

use serde_json::{Value, json};

/// Reads everything about a server from the configuration for Claude Code.
#[derive(Clone)]
pub struct Client {
    pub address: String,
    pub headers: Vec<(String, String)>,
}

/// What came back for one request.
#[derive(Debug)]
pub struct Reply {
    pub status: u16,
    /// Each JSON message, in the order in which it came.
    pub messages: Vec<Value>,
}

impl Client {
    pub fn new(configuration: &str) -> Self {
        let configuration: Value = serde_json::from_str(configuration).unwrap();
        let server = &configuration["mcpServers"]["vb"];
        let url = server["url"].as_str().unwrap();
        let address = url.strip_prefix("http://").unwrap();
        let headers = server["headers"].as_object().unwrap().iter();
        let headers = headers.map(|(name, value)| (name.clone(), value.as_str().unwrap().into()));
        Self {
            address: address.strip_suffix("/mcp").unwrap().into(),
            headers: headers.collect(),
        }
    }

    /// The same client with another value of a header, or without it.
    pub fn with(&self, name: &str, value: Option<&str>) -> Self {
        let mut client = self.clone();
        client.headers.retain(|(known, _)| known != name);
        client
            .headers
            .extend(value.map(|value| (name.into(), value.into())));
        client
    }

    /// Sends a body as it is, and returns the connection.
    pub fn open(&self, body: &[u8]) -> BufReader<TcpStream> {
        let mut stream = TcpStream::connect(&self.address).unwrap();
        let limit = Some(Duration::from_secs(300));
        stream.set_read_timeout(limit).unwrap();
        // With this old version, the answer is not cut into pieces.
        let mut head = format!("POST /mcp HTTP/1.0\r\nContent-Length: {}\r\n", body.len());
        if !self.headers.iter().any(|(name, _)| name == "Host") {
            head += &format!("Host: {}\r\n", self.address);
        }
        head += "Content-Type: application/json\r\nAccept: application/json, text/event-stream\r\n";
        for (name, value) in &self.headers {
            head += &format!("{name}: {value}\r\n");
        }
        stream.write_all((head + "\r\n").as_bytes()).unwrap();
        // The server may refuse a huge body before it has read all of it.
        let _ = stream.write_all(body);
        BufReader::new(stream)
    }

    pub fn send(&self, body: &[u8]) -> Reply {
        let mut answer = String::new();
        // A refusal can close the connection while the client still writes.
        let _ = self.open(body).read_to_string(&mut answer);
        let status = answer.split(' ').nth(1).map(|status| status.parse());
        let (_, body) = answer.split_once("\r\n\r\n").unwrap_or_default();
        let lines = body.lines();
        let messages = lines.filter_map(|line| {
            serde_json::from_str(line.strip_prefix("data:").unwrap_or(line).trim()).ok()
        });
        Reply {
            status: status.unwrap().unwrap(),
            messages: messages.collect(),
        }
    }

    pub fn request(&self, method: &str, parameters: Value) -> Reply {
        self.send(request(method, parameters).as_bytes())
    }

    /// Calls a tool, and returns its answer or its error.
    pub fn call(&self, tool: &str, arguments: Value) -> Result<Value, String> {
        let parameters = json!({ "name": tool, "arguments": arguments });
        let reply = self.request("tools/call", parameters);
        assert_eq!(reply.status, 200, "{reply:?}");
        result(reply.messages.last().expect("an answer"))
    }
}

pub fn request(method: &str, parameters: Value) -> String {
    let request = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": parameters });
    request.to_string()
}

/// The answer or the error of a tool.
pub fn result(message: &Value) -> Result<Value, String> {
    let result = &message["result"];
    let text = result["content"][0]["text"].as_str();
    let text = text.unwrap_or_else(|| panic!("no answer of a tool: {message}"));
    match result["isError"].as_bool() {
        Some(true) => Err(text.into()),
        _ => Ok(serde_json::from_str(text).unwrap_or_else(|_| text.into())),
    }
}

/// The next JSON message of an open answer.
pub fn next_message(answer: &mut impl BufRead) -> Option<Value> {
    let mut lines = answer.lines().map(|line| line.unwrap());
    lines.find_map(|line| serde_json::from_str(line.strip_prefix("data:")?.trim()).ok())
}
