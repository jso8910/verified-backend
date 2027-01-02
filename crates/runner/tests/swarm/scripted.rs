//! What the tests with `claude.sh` share, also those of other crates: the messages of Claude
//! Code, the steps of agents and stopping a runner. `client` beside this calls the tools.
use std::{
    env, fs,
    path::Path,
    process::{Child, ExitStatus},
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use super::client::Client;

pub const CLIENT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../runner/tests/claude.sh");
/// Longer than anything here should take, also on a busy computer.
pub const LONG: Duration = Duration::from_secs(60);
/// The version that `claude.sh` prints.
pub const VERSION: &str = "1.2.3";
/// It must be one whose prices the runner knows.
pub const MODEL: &str = "claude-haiku-5-5";

/// Writes into this new folder what `claude.sh` needs to call tools. It is `steps`, beside the
/// folder of the run.
pub fn prepare(steps: &Path) {
    fs::create_dir_all(steps).unwrap();
    let tests = env::current_exe().unwrap();
    let (_, module) = module_path!().split_once("::").unwrap();
    let tool = format!("{module}::agent_that_calls_a_tool");
    // An agent does not get this variable, but our client can need it to find Z3.
    let libraries = env::var("LD_LIBRARY_PATH").unwrap_or_default();
    for (name, text) in [
        ("tests", tests.to_str().unwrap()),
        ("tool", &tool),
        ("libraries", &libraries),
    ] {
        fs::write(steps.join(name), text).unwrap();
    }
}

/// A command that prints these messages.
pub fn print(messages: &[Value]) -> String {
    let lines: Vec<_> = messages.iter().map(Value::to_string).collect();
    format!("cat <<'END'\n{}\nEND\n", lines.join("\n"))
}

pub fn begun(session: &str) -> Value {
    json!({
        "type": "system", "subtype": "init", "session_id": session, "model": MODEL,
        "claude_code_version": VERSION, "tools": ["mcp__vb__work_list"],
        "mcp_servers": [{"name": "vb", "status": "connected"}],
    })
}

/// An answer with so many tokens of new input and output, and a call of a tool.
pub fn answer(id: &str, input: u64, output: u64) -> Vec<Value> {
    let usage = |output| json!({"input_tokens": input, "output_tokens": output});
    let part = |content| {
        json!({"type": "assistant", "parent_tool_use_id": null,
               "message": {"id": id, "usage": usage(1), "content": [content]}})
    };
    let event = |event| json!({"type": "stream_event", "event": event});
    vec![
        event(json!({"type": "message_start", "message": {"id": id, "usage": usage(1)}})),
        // Two parts of the same answer, each with the same tokens.
        part(json!({"type": "text", "text": format!("text of {id}")})),
        part(json!({"type": "tool_use", "id": format!("call-{id}")})),
        event(json!({"type": "message_delta", "usage": {"output_tokens": output}})),
    ]
}

/// The tool answers the call in this answer.
pub fn result(id: &str) -> Value {
    json!({"type": "user", "message": {"content": [
        {"type": "tool_result", "tool_use_id": format!("call-{id}"), "content": "from a tool"}]}})
}

/// Claude Code replaced the conversation by a summary.
pub fn shortened(before: u64, after: u64) -> Value {
    json!({
        "type": "system", "subtype": "compact_boundary",
        "compact_metadata": {"trigger": "auto", "pre_tokens": before, "post_tokens": after},
    })
}

/// The last message, with the tokens of the process.
pub fn ended(text: &str, input: u64, output: u64) -> Value {
    json!({
        "type": "result", "subtype": "success", "is_error": false, "result": text,
        "modelUsage": {MODEL: {"inputTokens": input, "outputTokens": output}},
    })
}

/// A process with one answer, which costs 100 + 5 * 10 = 150, and ends normally.
pub fn finished(text: &str) -> String {
    let mut messages = vec![begun("session")];
    messages.extend(answer("a", 100, 10));
    messages.extend([result("a"), ended(text, 100, 10)]);
    print(&messages)
}

pub fn start_agent(name: &str, list: &[&str]) -> String {
    let arguments = json!({
        "name": name,
        "description": format!("the plan of {name}"),
        "list": list,
    });
    format!("call start_agent '{arguments}'\n")
}

/// Waits for news until nobody works.
pub const WAIT_FOR_ALL: &str = r#"
while ! grep -qF '"working":[]' "$seen/wait_for_news" 2>/dev/null; do
    call wait_for_news '{}'
done
"#;

/// An early end is refused once, and the answer says how to go on.
pub fn end_run() -> String {
    let done = finished("done");
    let ends = r#"call end_run '{"note": "the last note"}'"#;
    format!("{ends}\nif grep -qF 'call `end_run` again' \"$seen/end_run\"; then {ends}; fi\n{done}")
}

pub fn write_report() -> String {
    let done = finished("done");
    format!("call overview '{{}}'\ncall write_report '{{\"text\": \"the report\"}}'\n{done}")
}

/// What `claude.sh` starts to call a tool.
#[test]
#[ignore = "claude.sh starts it"]
fn agent_that_calls_a_tool() {
    let Ok(configuration) = env::var("VB_TEST_CONFIGURATION") else {
        return;
    };
    let client = Client::new(&fs::read_to_string(configuration).unwrap());
    let arguments = env::var("VB_TEST_ARGUMENTS").unwrap();
    let arguments = serde_json::from_str(&arguments).unwrap();
    let tool = env::var("VB_TEST_TOOL").unwrap();
    match client.call(&tool, arguments) {
        Ok(answer) => println!("{answer}"),
        Err(why) => println!("error: {why}"),
    }
}

pub fn wait_until(is_true: impl Fn() -> bool) {
    let start = Instant::now();
    while !is_true() {
        assert!(start.elapsed() < LONG);
        thread::sleep(Duration::from_millis(20));
    }
}

pub fn interrupt(runner: &Child) {
    let pid = nix::unistd::Pid::from_raw(runner.id() as i32);
    nix::sys::signal::kill(pid, nix::sys::signal::Signal::SIGINT).unwrap();
}

/// How the runner ends, which must happen soon after Ctrl-C.
pub fn status_of_stopped(runner: &mut Child) -> ExitStatus {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(status) = runner.try_wait().unwrap() {
            return status;
        }
        if Instant::now() >= deadline {
            runner.kill().unwrap();
            runner.wait().unwrap();
            panic!("the runner did not stop after Ctrl-C");
        }
        thread::sleep(Duration::from_millis(20));
    }
}
