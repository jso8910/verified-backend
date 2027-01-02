//! What Claude Code prints with `--output-format stream-json`: one JSON object in each
//! line. Only the fields that the runner needs are read. Their names are from the
//! documentation of version 2.1.358, except where `docs/harnesses.md` says that something
//! was tested.
use harness::log::Tokens;
use serde::Deserialize;
use serde_json::Value;

#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    /// The first message of each process.
    Started(Started),
    /// An answer begins. The output is only what the API had counted at that moment.
    Begun { id: String, tokens: Tokens },
    /// So many characters of the answer arrived.
    Part(usize),
    /// All output of the answer until now. The last one of an answer is exact.
    Output(u64),
    /// A part of the answer is complete.
    Answer(Answer),
    /// The results of these calls went back to the LLM.
    Results(Vec<String>),
    /// Claude Code replaced the conversation by a summary. With the tokens that the conversation
    /// had before and after, if the message says so.
    Shortened {
        before: Option<u64>,
        after: Option<u64>,
    },
    /// The API refused a request because of a rate limit.
    RateLimit(RateLimit),
    /// The account pays for usage, or may do so when its usage limit is reached. With the
    /// field that says so.
    MayPay(String),
    /// The end of a process.
    Ended(Ended),
    /// A message that only shows that the process is alive.
    Other,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Started {
    pub session_id: String,
    pub claude_code_version: String,
    pub model: String,
    pub tools: Vec<String>,
    pub mcp_servers: Vec<Server>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Server {
    pub name: String,
    pub status: String,
}

/// A part of an answer of the LLM. An answer with several parts comes as several messages
/// with the same ID, and each one has the tokens of the whole answer.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub id: String,
    /// The output is only what the API had counted when the answer began.
    pub tokens: Tokens,
    pub text: String,
    /// The calls of tools in this part.
    pub calls: Vec<String>,
    /// The kind of error, if Claude Code wrote this instead of the LLM.
    pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RateLimit {
    /// Seconds since 1970. The documentation does not promise that it is there.
    pub resets_at: Option<u64>,
    /// Waiting does not help, because the account would have to buy credits.
    pub needs_credits: bool,
}

/// What the subtype of the last message says. The names are from the documentation of the
/// Agent SDK ("How the agent loop works", "Handle the result"), and are also in the
/// program 2.1.358.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EndKind {
    Known,
    /// The process reached `--max-budget-usd`.
    DollarLimit,
    /// Nobody knows what it means, so it must not look like something harmless.
    Unknown,
}

impl EndKind {
    fn of(subtype: &str) -> Self {
        match subtype {
            "success"
            | "error_during_execution"
            | "error_max_turns"
            | "error_max_structured_output_retries" => Self::Known,
            "error_max_budget_usd" => Self::DollarLimit,
            _ => Self::Unknown,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ended {
    pub kind: EndKind,
    /// What Claude Code estimates that the session cost, in dollars.
    pub dollars: Option<f64>,
    /// Why it failed, if it did.
    pub error: Option<String>,
    /// The HTTP status of the API, if the error came from there.
    pub status: Option<u16>,
    pub text: String,
    /// The tokens of all models. Whether earlier processes of the session are included
    /// depends on how they ended: see [`crate::tokens::Counter`].
    pub tokens: Tokens,
    /// Whether the tokens include helper requests, such as those for summaries.
    pub has_helpers: bool,
}

/// The first field that says that paid usage is on or in use, or that has a value whose
/// meaning is not known. "Budget, rate limits and context" in `docs/harnesses.md` says
/// where the values come from.
fn paid_usage(limit: &Value) -> Option<String> {
    let is_harmless = |name: &str| {
        let value = &limit[name];
        value.is_null()
            || match name {
                "overageStatus" => value == "rejected",
                // The limit that applies. If the request is allowed, it is a paid one.
                "rateLimitType" => value != "overage" || limit["status"] == "rejected",
                _ => value == false,
            }
    };
    let names = [
        "overageEnabled",
        "overageInUse",
        "isUsingOverage",
        "overageStatus",
        "rateLimitType",
    ];
    let name = names.into_iter().find(|name| !is_harmless(name))?;
    Some(format!("{name}: {}", start(&limit[name].to_string())))
}

/// Why the runner cannot use a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    Unreadable(String),
    /// It has tokens that nobody can count, so the budget would not stop anything.
    Uncounted(String),
}

/// The tokens in one answer, with the names of the API.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Usage {
    input_tokens: Option<u64>,
    output_tokens: Option<u64>,
    cache_read_input_tokens: Option<u64>,
    cache_creation_input_tokens: Option<u64>,
    cache_creation: Option<Creation>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Creation {
    ephemeral_5m_input_tokens: u64,
    ephemeral_1h_input_tokens: u64,
}

/// All fields with tokens in the usage of an answer. The last one is a part of the output.
const OF_ANSWERS: [&str; 7] = [
    "input_tokens",
    "output_tokens",
    "cache_read_input_tokens",
    "cache_creation_input_tokens",
    "cache_creation.ephemeral_5m_input_tokens",
    "cache_creation.ephemeral_1h_input_tokens",
    "output_tokens_details.thinking_tokens",
];

/// All fields with tokens in the usage of a model. The last two are a part of the output,
/// and a property of the model.
const OF_MODELS: [&str; 8] = [
    "inputTokens",
    "outputTokens",
    "cacheReadInputTokens",
    "cacheCreationInputTokens",
    "cacheCreationEphemeral5mInputTokens",
    "cacheCreationEphemeral1hInputTokens",
    "thinkingTokens",
    "maxOutputTokens",
];

/// The first field with tokens that is not known, and that has another value than 0.
fn unknown_field(usage: &Value, known: &[&str]) -> Option<String> {
    fn search(value: &Value, path: &str, known: &[&str]) -> Option<String> {
        let is_nothing = value.is_null() || value.as_f64() == Some(0.0);
        match value {
            Value::Object(fields) => fields.iter().find_map(|(name, value)| {
                let path = [path, name].into_iter().filter(|part| !part.is_empty());
                search(value, &path.collect::<Vec<_>>().join("."), known)
            }),
            Value::Array(parts) => parts.iter().find_map(|part| search(part, path, known)),
            _ => {
                let has_tokens = path.to_lowercase().contains("token");
                (has_tokens && !is_nothing && !known.contains(&path)).then(|| path.to_owned())
            }
        }
    }
    search(usage, "", known)
}

/// The usage of an answer, if the runner understands every number of tokens in it.
fn usage_of(message: &Value, usage: &Value) -> Result<Usage, Problem> {
    let mut rest = usage.clone();
    // The API lists the parts of an answer here, and their sums are in the other fields.
    let parts = rest.as_object_mut().and_then(|u| u.remove("iterations"));
    let parts = parts.as_ref().and_then(Value::as_array);
    let parts = || parts.into_iter().flatten();
    let is_missing = |name: &&&str| {
        let all: u64 = parts().filter_map(|part| part[**name].as_u64()).sum();
        usage[**name].as_u64().is_some_and(|sum| all > sum)
    };
    let mut unknown = unknown_field(&rest, &OF_ANSWERS);
    unknown = unknown.or_else(|| parts().find_map(|part| unknown_field(part, &OF_ANSWERS)));
    unknown = unknown.or_else(|| {
        let name = OF_ANSWERS[..4].iter().find(is_missing);
        name.map(|name| format!("iterations.{name}"))
    });
    match unknown {
        Some(field) => Err(uncounted(message, usage, &format!("`{field}` is unknown"))),
        None => {
            Usage::deserialize(usage).map_err(|error| uncounted(message, usage, &error.to_string()))
        }
    }
}

fn uncounted(message: &Value, usage: &Value, why: &str) -> Problem {
    let kinds = [&message["type"], &message["event"]["type"]];
    let kinds: Vec<_> = kinds.into_iter().filter_map(Value::as_str).collect();
    let ids = [
        &message["event"]["message"]["id"],
        &message["message"]["id"],
    ];
    let id = ids.into_iter().find_map(Value::as_str);
    let id = id.map_or(String::new(), |id| format!(" of the answer {id}"));
    Problem::Uncounted(format!(
        "nobody can count the tokens in the message `{}`{id}: {why}. Its numbers: {}",
        kinds.join("`, `"),
        start(&usage.to_string())
    ))
}

impl From<Usage> for Tokens {
    fn from(usage: Usage) -> Self {
        let creation = usage.cache_creation.unwrap_or_default();
        Self {
            input: usage.input_tokens.unwrap_or(0),
            output: usage.output_tokens.unwrap_or(0),
            cache_read: usage.cache_read_input_tokens.unwrap_or(0),
            ..written(
                usage.cache_creation_input_tokens.unwrap_or(0),
                creation.ephemeral_5m_input_tokens,
                creation.ephemeral_1h_input_tokens,
            )
        }
    }
}

/// The tokens of one model in the last message.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ModelUsage {
    input_tokens: u64,
    output_tokens: u64,
    #[serde(default)]
    cache_read_input_tokens: u64,
    #[serde(default)]
    cache_creation_input_tokens: u64,
    #[serde(default, rename = "cacheCreationEphemeral5mInputTokens")]
    five_minutes: u64,
    #[serde(default, rename = "cacheCreationEphemeral1hInputTokens")]
    one_hour: u64,
}

impl From<ModelUsage> for Tokens {
    fn from(usage: ModelUsage) -> Self {
        Self {
            input: usage.input_tokens,
            output: usage.output_tokens,
            cache_read: usage.cache_read_input_tokens,
            ..written(
                usage.cache_creation_input_tokens,
                usage.five_minutes,
                usage.one_hour,
            )
        }
    }
}

/// What is not known to be kept for 5 minutes counts as an hour, which costs more. The sum
/// of both can be missing.
fn written(all: u64, five_minutes: u64, one_hour: u64) -> Tokens {
    Tokens {
        cache_write_5_minutes: five_minutes,
        cache_write_1_hour: one_hour.max(all.saturating_sub(five_minutes)),
        ..Tokens::default()
    }
}

/// The error is for a line that is no JSON.
pub fn parse(line: &str) -> Result<Value, String> {
    serde_json::from_str(line).map_err(|error| unexpected(line, error))
}

fn unexpected(text: &str, error: serde_json::Error) -> String {
    let start = start(text);
    format!("Claude Code printed something unexpected ({error}): {start}")
}

fn start(text: &str) -> String {
    text.chars().take(200).collect()
}

/// Whether the log needs this message: not a part of one that comes again, and not the
/// result of a tool.
pub fn is_logged(message: &Value) -> bool {
    message["type"] != "stream_event" && message["type"] != "user"
}

/// Whether this part of an answer calls this tool of ours.
pub fn calls(message: &Value, tool: &str) -> bool {
    let names = parts(&message["message"], "tool_use", "name");
    let is_it = |name: &String| name.strip_prefix("mcp__vb__") == Some(tool);
    message["type"] == "assistant" && names.iter().any(is_it)
}

/// The error is for a message that the runner needs and cannot understand. A kind of
/// message that is not known is no error.
pub fn read(message: &Value) -> Result<Message, Problem> {
    let explain = |error| Problem::Unreadable(unexpected(&message.to_string(), error));
    let text = |name: &str| message[name].as_str().unwrap_or_default();
    // An agent of ours has no subagents. If one appears, its tokens are in the last message.
    let is_main = message["parent_tool_use_id"].is_null();
    Ok(match (text("type"), text("subtype")) {
        ("system", "init") => Message::Started(Started::deserialize(message).map_err(explain)?),
        ("system", "compact_boundary") => {
            // No conversation has 0 tokens, so that is a wrong number too.
            let tokens = |name: &str| {
                let tokens = message["compact_metadata"][name].as_u64();
                tokens.filter(|&tokens| tokens > 0)
            };
            Message::Shortened {
                before: tokens("pre_tokens"),
                after: tokens("post_tokens"),
            }
        }
        // Without `usage_limit`, it is a short pause that Claude Code makes by itself.
        ("system", "api_retry") if !message["usage_limit"].is_null() => {
            Message::RateLimit(RateLimit {
                resets_at: message["usage_limit"]["resets_at"].as_u64(),
                needs_credits: false,
            })
        }
        ("rate_limit_event", _) => {
            let limit = &message["rate_limit_info"];
            match paid_usage(limit) {
                Some(field) => Message::MayPay(field),
                None if limit["status"] == "rejected" => Message::RateLimit(RateLimit {
                    resets_at: limit["resetsAt"].as_u64(),
                    needs_credits: limit["errorCode"] == "credits_required",
                }),
                None => Message::Other,
            }
        }
        ("stream_event", _) if is_main => {
            let event = &message["event"];
            match event["type"].as_str().unwrap_or_default() {
                "message_start" => {
                    let answer = &event["message"];
                    let usage = usage_of(message, &answer["usage"])?;
                    if usage.input_tokens.is_none() {
                        let why = "`input_tokens` is missing";
                        return Err(uncounted(message, &answer["usage"], why));
                    }
                    let Some(id) = answer["id"].as_str() else {
                        // Its output could not be counted either.
                        return Err(uncounted(message, &answer["usage"], "`id` is missing"));
                    };
                    Message::Begun {
                        id: id.into(),
                        tokens: usage.into(),
                    }
                }
                "content_block_delta" => {
                    let parts = ["text", "partial_json", "thinking"];
                    let parts = parts
                        .iter()
                        .filter_map(|name| event["delta"][name].as_str());
                    Message::Part(parts.map(|part| part.chars().count()).sum())
                }
                "message_delta" => {
                    let output = usage_of(message, &event["usage"])?.output_tokens;
                    Message::Output(output.ok_or_else(|| {
                        uncounted(message, &event["usage"], "`output_tokens` is missing")
                    })?)
                }
                _ => Message::Other,
            }
        }
        ("assistant", _) if is_main => {
            let answer = &message["message"];
            let usage = usage_of(message, &answer["usage"])?;
            // Claude Code writes some errors itself, and they cost nothing.
            if usage.input_tokens.is_none() && message["error"].is_null() {
                let why = "`input_tokens` is missing";
                return Err(uncounted(message, &answer["usage"], why));
            }
            let tokens = Tokens::from(usage);
            if answer["id"].as_str().is_none() && tokens != Tokens::default() {
                return Err(uncounted(message, &answer["usage"], "`id` is missing"));
            }
            Message::Answer(Answer {
                id: String::deserialize(&answer["id"]).map_err(explain)?,
                tokens,
                text: parts(answer, "text", "text").concat(),
                calls: parts(answer, "tool_use", "id"),
                error: message["error"].as_str().map(str::to_owned),
            })
        }
        ("user", _) if is_main => {
            Message::Results(parts(&message["message"], "tool_result", "tool_use_id"))
        }
        ("result", kind) => {
            // An error of the API has the kind `success` too.
            let is_error = message["is_error"] == true || kind != "success";
            let usage = &message["modelUsage"];
            let uncounted = |why: &str| uncounted(message, usage, why);
            let models = Option::<serde_json::Map<String, Value>>::deserialize(usage);
            let models = models.map_err(|error| uncounted(&error.to_string()))?;
            let models = models.unwrap_or_default();
            if models.is_empty() && !is_error {
                return Err(uncounted("`modelUsage` is missing"));
            }
            // After an error, the only numbers can be those of the process. They have no
            // helper requests, but can have more than the answers that arrived.
            let all = &message["usage"];
            let of_process = match models.is_empty() && !all.is_null() {
                true => usage_of(message, all)?.into(),
                false => Tokens::default(),
            };
            let has_helpers = !models.is_empty();
            let models = models.values().map(|usage| {
                if let Some(field) = unknown_field(usage, &OF_MODELS) {
                    return Err(uncounted(&format!("`{field}` is unknown")));
                }
                let read = ModelUsage::deserialize(usage).map(Tokens::from);
                read.map_err(|error| uncounted(&error.to_string()))
            });
            let models: Vec<Tokens> = models.collect::<Result<_, _>>()?;
            let errors = message["errors"].as_array().into_iter().flatten();
            let errors: Vec<_> = errors.filter_map(Value::as_str).collect();
            let result = text("result");
            let error = [kind, result, &errors.join("; ")].map(str::to_owned);
            let error = error.into_iter().filter(|part| !part.is_empty());
            let status = message["api_error_status"].as_u64();
            Message::Ended(Ended {
                kind: EndKind::of(kind),
                dollars: message["total_cost_usd"].as_f64(),
                error: is_error.then(|| error.collect::<Vec<_>>().join(": ")),
                status: status.and_then(|status| status.try_into().ok()),
                text: result.into(),
                tokens: models.into_iter().sum::<Tokens>() + of_process,
                has_helpers,
            })
        }
        _ => Message::Other,
    })
}

/// One field of each part of this kind.
fn parts(message: &Value, kind: &str, field: &str) -> Vec<String> {
    let parts = message["content"].as_array().into_iter().flatten();
    let parts = parts.filter(|part| part["type"] == kind);
    let fields = parts.filter_map(|part| part[field].as_str());
    fields.map(str::to_owned).collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn message(value: Value) -> Message {
        read(&value).unwrap()
    }

    fn ended(value: Value) -> Ended {
        match message(value) {
            Message::Ended(ended) => ended,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn an_answer_has_its_tokens_text_and_calls() {
        let answer = message(json!({
            "type": "assistant", "parent_tool_use_id": null, "session_id": "s",
            "message": {
                "id": "msg_1",
                "content": [
                    {"type": "thinking", "thinking": "hidden"},
                    {"type": "text", "text": "I look. "},
                    {"type": "tool_use", "id": "toolu_1", "name": "mcp__vb__work_list", "input": {}},
                    {"type": "text", "text": "Then more."},
                ],
                "usage": {
                    "input_tokens": 3, "output_tokens": 5, "cache_read_input_tokens": 7,
                    "cache_creation_input_tokens": 30,
                    "cache_creation": {
                        "ephemeral_5m_input_tokens": 10, "ephemeral_1h_input_tokens": 20,
                    },
                },
            },
        }));
        let tokens = Tokens {
            input: 3,
            output: 5,
            cache_read: 7,
            cache_write_5_minutes: 10,
            cache_write_1_hour: 20,
        };
        let expected = Answer {
            id: "msg_1".into(),
            tokens,
            text: "I look. Then more.".into(),
            calls: vec!["toolu_1".into()],
            error: None,
        };
        assert_eq!(answer, Message::Answer(expected));
    }

    #[test]
    fn partial_messages_count_the_output() {
        let event = |event| message(json!({"type": "stream_event", "event": event}));
        let begun = event(json!({"type": "message_start", "message": {
            "id": "m",
            "usage": {"input_tokens": 3, "output_tokens": 2, "cache_creation": null},
        }}));
        let tokens = Tokens {
            input: 3,
            output: 2,
            ..Tokens::default()
        };
        let id = "m".into();
        assert_eq!(begun, Message::Begun { id, tokens });
        for delta in [
            json!({"type": "text_delta", "text": "h\u{e9}llo"}),
            json!({"type": "input_json_delta", "partial_json": "{\"a\":"}),
            json!({"type": "thinking_delta", "thinking": "I see"}),
        ] {
            let part = event(json!({"type": "content_block_delta", "delta": delta}));
            assert_eq!(part, Message::Part(5));
        }
        let end = json!({"type": "message_delta", "usage": {
            "output_tokens": 221, "input_tokens": null}});
        assert_eq!(event(end), Message::Output(221));
        assert_eq!(event(json!({"type": "message_stop"})), Message::Other);
        assert!(!is_logged(&json!({"type": "stream_event"})));
        assert!(!is_logged(&json!({"type": "user"})));
        assert!(is_logged(&json!({"type": "assistant"})));
    }

    #[test]
    fn the_last_message_has_the_tokens_of_all_models() {
        let ended = ended(json!({
            "type": "result", "subtype": "success", "is_error": false, "result": "done",
            "modelUsage": {
                "a": {"inputTokens": 1, "outputTokens": 2, "cacheReadInputTokens": 3,
                      "cacheCreationInputTokens": 4, "costUSD": 0.1},
                "b": {"inputTokens": 10, "outputTokens": 20, "cacheReadInputTokens": 30,
                      "cacheCreationInputTokens": 40, "cacheCreationEphemeral5mInputTokens": 15},
            },
        }));
        let expected = Ended {
            kind: EndKind::Known,
            dollars: None,
            error: None,
            status: None,
            text: "done".into(),
            tokens: Tokens {
                input: 11,
                output: 22,
                cache_read: 33,
                cache_write_5_minutes: 15,
                // Those of `a` too, because nobody knows for how long they are kept.
                cache_write_1_hour: 29,
            },
            has_helpers: true,
        };
        assert_eq!(ended, expected);
    }

    /// Otherwise, they would look like 0, and the budget would never stop anything.
    #[test]
    fn tokens_that_nobody_can_count_are_an_error() {
        let begun = |usage: Value| {
            json!({"type": "stream_event", "event": {
                "type": "message_start", "message": {"id": "msg_7", "usage": usage}}})
        };
        let part = |usage: Value| {
            json!({"type": "assistant", "message": {
                "id": "msg_7", "usage": usage, "content": []}})
        };
        let end = |usage: Value| json!({"type": "stream_event", "event": {"type": "message_delta", "usage": usage}});
        let result = |usage: Value| {
            json!({"type": "result", "subtype": "success", "is_error": false, "result": "done",
                   "modelUsage": usage})
        };
        let uncounted = |message: Value, parts: &[&str]| match read(&message) {
            Err(Problem::Uncounted(error)) => {
                assert!(parts.iter().all(|part| error.contains(part)), "{error}");
            }
            other => panic!("{message}: {other:?}"),
        };
        for message in [&begun as &dyn Fn(Value) -> Value, &part] {
            for usage in [json!(null), json!({}), json!({"output_tokens": 3000})] {
                uncounted(message(usage), &["msg_7"]);
            }
            for (usage, field) in [
                (json!({"input_tokens": -1}), "msg_7"),
                (json!({"input_tokens": "5"}), "msg_7"),
                (
                    json!({"input_tokens": 5, "new_tokens": 3000}),
                    "`new_tokens`",
                ),
                (
                    json!({"input_tokens": 5, "new_tokens": "3000"}),
                    "`new_tokens`",
                ),
                (
                    json!({"input_tokens": 5, "new": {"input_tokens": 1}}),
                    "`new.input_tokens`",
                ),
                (
                    json!({"input_tokens": 5, "new": [{"audioTokens": 1}]}),
                    "`new.audioTokens`",
                ),
                (
                    json!({"input_tokens": 5, "iterations": [
                        {"input_tokens": 5}, {"input_tokens": 1}]}),
                    "`iterations.input_tokens`",
                ),
                (
                    json!({"input_tokens": 5, "iterations": [{"new_tokens": 1}]}),
                    "`new_tokens`",
                ),
            ] {
                uncounted(message(usage), &["msg_7", field]);
            }
        }
        uncounted(
            end(json!({})),
            &["message_delta", "`output_tokens` is missing"],
        );
        let new = json!({"output_tokens": 1, "new_tokens": 2});
        uncounted(end(new), &["message_delta", "`new_tokens`"]);
        for usage in [
            json!(null),
            json!({}),
            json!(3),
            json!({"a": {}}),
            json!({"a": 3}),
        ] {
            uncounted(result(usage), &["`result`"]);
        }
        let model = |name: &str, value: Value| {
            let mut usage = json!({"inputTokens": 1, "outputTokens": 2});
            usage[name] = value;
            result(json!({ "a": usage }))
        };
        uncounted(model("outputTokens", json!(null)), &["`result`"]);
        uncounted(model("newTokens", json!(5)), &["`newTokens`"]);
        // Also after an error, if there are numbers.
        let mut failed = model("newTokens", json!(5));
        failed["is_error"] = json!(true);
        uncounted(failed, &["`newTokens`"]);

        let mut failed = result(json!({}));
        failed["is_error"] = json!(true);
        failed["usage"] = json!({"input_tokens": 1, "new_tokens": 5});
        uncounted(failed, &["`result`", "`new_tokens`"]);
        // Nobody could say later which answer the tokens belong to.
        let tokens = json!({"input_tokens": 50_000});
        for (mut nameless, place) in [
            (begun(tokens.clone()), "/event/message"),
            (part(tokens), "/message"),
        ] {
            let answer = nameless.pointer_mut(place).unwrap();
            answer.as_object_mut().unwrap().remove("id");
            uncounted(nameless, &["50000", "`id` is missing"]);
        }

        // What Claude Code 2.1.358 writes, and new fields that say 0 or are no tokens.
        let usage = json!({
            "input_tokens": 2, "output_tokens": 7, "cache_read_input_tokens": 3,
            "cache_creation_input_tokens": 30,
            "cache_creation": {"ephemeral_5m_input_tokens": 30, "ephemeral_1h_input_tokens": 0},
            "output_tokens_details": {"thinking_tokens": 5}, "fallback_credit": null,
            "server_tool_use": {"web_search_requests": 1}, "service_tier": "standard",
            "new_tokens": 0, "other_tokens": null,
            "iterations": [{"type": "message", "input_tokens": 2, "output_tokens": 7,
                            "cache_read_input_tokens": 3, "cache_creation_input_tokens": 30}],
        });
        for message in [begun(usage.clone()), part(usage.clone()), end(usage)] {
            assert!(read(&message).is_ok(), "{message}");
        }
        for (name, value) in [("maxOutputTokens", 64_000), ("thinkingTokens", 1)] {
            assert!(read(&model(name, json!(value))).is_ok(), "{name}");
        }
        // The sum of what is written to the cache can be missing.
        let written = json!({"input_tokens": 1, "cache_creation": {
            "ephemeral_5m_input_tokens": 10, "ephemeral_1h_input_tokens": 20}});
        let Message::Begun { tokens, .. } = message(begun(written)) else {
            panic!("an answer begins")
        };
        let kept = (tokens.cache_write_5_minutes, tokens.cache_write_1_hour);
        assert_eq!(kept, (10, 20));
    }

    #[test]
    fn an_error_of_the_api_is_an_error_although_it_is_called_success() {
        let limit = ended(json!({
            "type": "result", "subtype": "success", "is_error": true, "api_error_status": 429,
            "result": "You've hit your session limit",
        }));
        assert_eq!(limit.status, Some(429));
        assert!(limit.error.unwrap().contains("session limit"));
        // This kind has no `result`, and says what happened in a list.
        let crash = ended(json!({
            "type": "result", "subtype": "error_during_execution", "is_error": false,
            "errors": ["one", "two"],
        }));
        assert_eq!(crash.error.unwrap(), "error_during_execution: one; two");
        assert_eq!(crash.kind, EndKind::Known);
        for (subtype, kind) in [
            ("error_max_budget_usd", EndKind::DollarLimit),
            ("error_max_budget", EndKind::Unknown),
        ] {
            let end = ended(json!({
                "type": "result", "subtype": subtype, "is_error": false, "total_cost_usd": 0.25,
            }));
            assert_eq!((end.kind, end.dollars), (kind, Some(0.25)));
            assert_eq!(end.error.as_deref(), Some(subtype));
        }
        // Without numbers for each model, those of the process count.
        let cut_off = ended(json!({
            "type": "result", "subtype": "error_during_execution", "is_error": true,
            "modelUsage": {}, "usage": {"input_tokens": 90_000, "output_tokens": 7},
        }));
        let tokens = Tokens {
            input: 90_000,
            output: 7,
            ..Tokens::default()
        };
        assert_eq!((cut_off.tokens, cut_off.has_helpers), (tokens, false));
        let login = message(json!({
            "type": "assistant", "error": "authentication_failed",
            "message": {"id": "m", "usage": {}, "content": []},
        }));
        let error = Some("authentication_failed".to_owned());
        assert!(matches!(login, Message::Answer(answer) if answer.error == error));
    }

    #[test]
    fn only_a_refused_request_is_a_rate_limit() {
        let event = |info| json!({"type": "rate_limit_event", "rate_limit_info": info});
        let limit = |resets_at, needs_credits| {
            Message::RateLimit(RateLimit {
                resets_at,
                needs_credits,
            })
        };
        for status in ["allowed", "allowed_warning"] {
            let event = event(json!({"status": status, "resetsAt": 9}));
            assert_eq!(message(event), Message::Other);
        }
        let refused = event(json!({"status": "rejected", "resetsAt": 9}));
        assert_eq!(message(refused), limit(Some(9), false));
        let credits = event(json!({"status": "rejected", "errorCode": "credits_required"}));
        assert_eq!(message(credits), limit(None, true));
        let mut retry = json!({"type": "system", "subtype": "api_retry", "error": "rate_limit"});
        assert_eq!(message(retry.clone()), Message::Other);
        retry["usage_limit"] = json!({"resets_at": 5});
        assert_eq!(message(retry), limit(Some(5), false));
    }

    #[test]
    fn every_sign_of_paid_usage_is_noticed() {
        let event = |status: &str, field: &str, value: &Value| {
            message(json!({"type": "rate_limit_event", "rate_limit_info": {
                "status": status, "resetsAt": 9, field: value}}))
        };
        let (yes, no) = (json!(true), json!(false));
        let unknown = [json!("new"), json!(1), json!({})];
        for status in ["allowed", "allowed_warning", "rejected"] {
            for field in [
                "overageEnabled",
                "overageInUse",
                "isUsingOverage",
                "overageStatus",
            ] {
                let is_status = field == "overageStatus";
                let (paid, free) = match is_status {
                    true => (
                        vec![json!("allowed"), json!("allowed_warning"), yes.clone()],
                        json!("rejected"),
                    ),
                    false => (vec![yes.clone()], no.clone()),
                };
                for value in paid.iter().chain(&unknown) {
                    let expected = Message::MayPay(format!("{field}: {value}"));
                    assert_eq!(event(status, field, value), expected, "{status}");
                }
                for value in [free, json!(null)] {
                    let is_limit = matches!(event(status, field, &value), Message::RateLimit(_));
                    let is_other = event(status, field, &value) == Message::Other;
                    let expected = (status == "rejected", status != "rejected");
                    assert_eq!((is_limit, is_other), expected, "{status}, {field}: {value}");
                }
            }
            let of_paid_usage = event(status, "rateLimitType", &json!("overage"));
            match status {
                "rejected" => assert!(matches!(of_paid_usage, Message::RateLimit(_))),
                _ => assert!(matches!(of_paid_usage, Message::MayPay(_)), "{status}"),
            }
            let of_plan = event(status, "rateLimitType", &json!("five_hour"));
            assert!(!matches!(of_plan, Message::MayPay(_)), "{status}");
        }
    }

    #[test]
    fn a_summary_says_how_long_the_conversation_was() {
        let shortened = |lengths: Value| {
            let value = json!({
                "type": "system", "subtype": "compact_boundary", "compact_metadata": lengths,
            });
            assert!(is_logged(&value));
            match message(value) {
                Message::Shortened { before, after } => (before, after),
                other => panic!("{other:?}"),
            }
        };
        // From a real run.
        let real = json!({"trigger": "auto", "pre_tokens": 115351, "post_tokens": 7585,
                          "cumulative_dropped_tokens": 107766, "duration_ms": 31893});
        assert_eq!(shortened(real), (Some(115_351), Some(7585)));
        assert_eq!(shortened(json!({"post_tokens": 7585})), (None, Some(7585)));
        for wrong in [
            json!(0),
            json!(-1),
            json!(1.5),
            json!("115351"),
            Value::Null,
        ] {
            let lengths = json!({"pre_tokens": 115351, "post_tokens": wrong});
            assert_eq!(shortened(lengths), (Some(115_351), None));
        }
        for wrong in [json!(null), json!([]), json!({}), json!(3)] {
            assert_eq!(shortened(wrong), (None, None));
        }
    }

    #[test]
    fn messages_of_a_subagent_are_not_those_of_the_agent() {
        let answer = json!({"type": "assistant", "parent_tool_use_id": "toolu_1",
                            "message": {"id": "m", "usage": {}, "content": []}});
        assert_eq!(message(answer), Message::Other);
        let result = json!({"type": "user", "parent_tool_use_id": null, "message": {"content": [
            {"type": "tool_result", "tool_use_id": "toolu_2"}]}});
        assert_eq!(message(result), Message::Results(vec!["toolu_2".into()]));
        let text = json!({"type": "user", "message": {"content": "only a text"}});
        assert_eq!(message(text), Message::Results(vec![]));
    }

    #[test]
    fn broken_lines_are_errors_and_new_kinds_are_not() {
        assert_eq!(message(json!({"type": "new"})), Message::Other);
        for line in ["Warning: something", r#"{"type": "assist"#, ""] {
            assert!(parse(line).is_err(), "{line}");
        }
        for line in [
            r#"{"type": "system", "subtype": "init"}"#,
            r#"{"type": "assistant", "message": {"id": "m", "usage": {"input_tokens": -1}}}"#,
            r#"{"type": "assistant", "message": {"id": "m"}}"#,
            r#"{"type": "assistant", "message": {"usage": {}}}"#,
            r#"{"type": "result", "subtype": "success", "modelUsage": 3}"#,
            r#"{"type": "stream_event", "event": {"type": "message_delta"}}"#,
            r#"{"type": "stream_event", "event": {"type": "message_start"}}"#,
        ] {
            assert!(read(&parse(line).unwrap()).is_err(), "{line}");
        }
    }
}
