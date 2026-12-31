//! What an agent, another website or another program on this computer could send to get
//! an answer that is not for it, or to stop the server for everybody.
use std::{
    io::{ErrorKind, Read, Write},
    net::{Shutdown, TcpStream},
};

use super::*;

const WORK_LIST: &str = r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"work_list","arguments":{}}}"#;

fn connect(client: &Client) -> TcpStream {
    let stream = TcpStream::connect(&client.address).unwrap();
    // Only reached if something hangs.
    let limit = Some(Duration::from_secs(300));
    stream.set_read_timeout(limit).unwrap();
    stream
}

/// Sends bytes as they are, and returns everything that comes back until the server
/// closes the connection.
fn raw(client: &Client, bytes: &[u8]) -> String {
    let mut stream = connect(client);
    // The server can refuse it before it has read everything.
    let _ = stream.write_all(bytes);
    read_all(stream)
}

/// The same for a client that is gone before the request is complete.
fn cut_off(client: &Client, bytes: &[u8]) -> String {
    let mut stream = connect(client);
    let _ = stream.write_all(bytes);
    let _ = stream.shutdown(Shutdown::Write);
    read_all(stream)
}

fn read_all(mut stream: TcpStream) -> String {
    let mut answer = vec![];
    if let Err(error) = stream.read_to_end(&mut answer) {
        // A refusal can close the connection while the client still writes.
        assert_eq!(error.kind(), ErrorKind::ConnectionReset, "{error}");
    }
    String::from_utf8_lossy(&answer).into_owned()
}

/// A request with these lines after the first one.
fn http(first: &str, headers: &[String], body: &str) -> Vec<u8> {
    let headers: String = headers.iter().map(|line| format!("{line}\r\n")).collect();
    let length = body.len();
    let common = "Content-Type: application/json\r\nAccept: application/json, text/event-stream";
    format!(
        "{first} HTTP/1.1\r\n{headers}{common}\r\nContent-Length: {length}\r\nConnection: close\
         \r\n\r\n{body}"
    )
    .into_bytes()
}

fn header(client: &Client, name: &str) -> String {
    let mut headers = client.headers.iter();
    let (_, value) = headers.find(|(known, _)| known == name).unwrap();
    format!("{name}: {value}")
}

fn assert_works(client: &Client) {
    let list = client.call("work_list", json!({})).unwrap();
    assert_eq!(list["covered"], 0);
}

/// A browser lets every website send requests to this computer. It does not know the
/// key, and must not learn from the answer that there is a server.
#[test]
fn a_website_gets_nothing() {
    with_run("website", |run, log| {
        serve(run, |server| {
            let a = client(server, "a");
            let host = format!("Host: {}", a.address);
            let origin = "Origin: https://example.com".to_owned();
            let preflight = [
                host.clone(),
                origin.clone(),
                "Access-Control-Request-Method: POST".into(),
                "Access-Control-Request-Headers: authorization, x-vb-agent".into(),
                "Access-Control-Request-Private-Network: true".into(),
            ];
            for method in ["OPTIONS", "GET", "HEAD", "POST", "PUT", "DELETE"] {
                for path in ["/mcp", "/", "/mcp?key=", "/../log.jsonl", "//mcp"] {
                    let answer = raw(
                        &a,
                        &http(&format!("{method} {path}"), &preflight, WORK_LIST),
                    );
                    assert!(
                        answer.starts_with("HTTP/1.1 401 "),
                        "{method} {path}: {answer}"
                    );
                    let (head, body) = answer.split_once("\r\n\r\n").unwrap();
                    let head = head.to_ascii_lowercase();
                    assert!(
                        !head.contains("access-control") && body.is_empty(),
                        "{answer}"
                    );
                }
            }

            // Even with the key, for example if a file with it was published.
            let known = [header(&a, "Authorization"), header(&a, "X-VB-Agent")];
            let port = a.address.split(':').nth(1).unwrap();
            for bad in [
                format!("Host: example.com:{port}"),
                "Host: 127.0.0.1.example.com".into(),
                format!("Host: localhost.example.com:{port}"),
                format!("Host: example.com#{}", a.address),
                "Host: 2130706433".into(),
                "Host:".into(),
            ] {
                let headers = [&known[..], &[bad.clone()]].concat();
                let answer = raw(&a, &http("POST /mcp", &headers, WORK_LIST));
                assert!(answer.starts_with("HTTP/1.1 4"), "{bad}: {answer}");
            }
            for bad in [
                format!("http://{}", a.address),
                format!("http://localhost:{port}"),
                "http://127.0.0.1.example.com".into(),
                "file://".into(),
                "NULL".into(),
                String::new(),
            ] {
                let headers = [&known[..], &[host.clone(), format!("Origin: {bad}")]].concat();
                let answer = raw(&a, &http("POST /mcp", &headers, WORK_LIST));
                assert!(answer.starts_with("HTTP/1.1 403 "), "{bad}: {answer}");
            }
            assert!(events(log, "called").is_empty());
            assert_works(&a);
        })
        .unwrap();
    });
}

/// The agent is only the one in the header that the runner wrote. Everything that an LLM
/// can choose is in the message.
#[test]
fn nobody_can_speak_for_another_agent() {
    with_run("another_agent", |run, log| {
        serve(run, |server| {
            let a = client(server, "a");
            let b = client(server, "b");
            for name in ["A", "a, b", "a b", "b/../a", "a%00", "*", "\"a\"", "ä"] {
                let reply = b.with("X-VB-Agent", Some(name)).send(WORK_LIST.as_bytes());
                assert_eq!(reply.status, 401, "{name}");
            }
            for (key, value) in [
                ("Authorization", "Basic YTpi"),
                ("Authorization", "Bearer null"),
                ("Authorization", "Bearer *"),
                ("Authorization", "Bearer ../key"),
            ] {
                assert_eq!(
                    a.with(key, Some(value)).send(WORK_LIST.as_bytes()).status,
                    401
                );
            }

            // The message says that it is from `a`, in every place.
            let parameters = json!({
                "name": "submit_rule",
                "arguments": { "rules": ADD },
                "agent": "a",
                "_meta": { "X-VB-Agent": "a", "agent": "a" },
            });
            let mut message: Value =
                serde_json::from_str(&request("tools/call", parameters)).unwrap();
            message["X-VB-Agent"] = "a".into();
            let reply = b.send(message.to_string().as_bytes());
            if reply.status == 200 {
                let answer = reply.messages.last().unwrap();
                if answer.get("result").is_some() {
                    assert_eq!(result(answer).unwrap()["is_done"], false);
                }
            }
            // `b` has no entries.
            let refused = b.call("submit_rule", json!({ "rules": ADD })).unwrap();
            assert_eq!(refused["is_done"], false);
            b.call("submit_rule", json!({ "rules": ADD, "agent": "a" }))
                .unwrap_err();
            for call in ["called", "malformed"]
                .map(|kind| events(log, kind))
                .concat()
            {
                assert_eq!(call["agent"], "b");
            }

            // Two names or two keys do not mix the rights of two agents.
            let mut both = b.clone();
            both.headers.push(("X-VB-Agent".into(), "a".into()));
            let reply = both.send(
                request(
                    "tools/call",
                    json!({
                        "name": "submit_rule",
                        "arguments": { "rules": ADD },
                    }),
                )
                .as_bytes(),
            );
            if reply.status == 200 {
                assert_eq!(
                    result(reply.messages.last().unwrap()).unwrap()["is_done"],
                    false
                );
            }
            let mut keys = b.with("Authorization", Some("Bearer 0"));
            keys.headers.extend(b.headers.clone());
            assert_eq!(keys.send(WORK_LIST.as_bytes()).status, 401);
            assert_eq!(run.rules().unwrap().trim(), "");
            assert_works(&a);
        })
        .unwrap();
    });
}

/// A connection that is open already does not help an agent whose work has ended.
#[test]
fn an_open_connection_ends_with_its_agent() {
    with_run("open_connection", |run, log| {
        serve(run, |server| {
            let a = client(server, "a");
            let host = format!("Host: {}", a.address);
            let headers = [header(&a, "Authorization"), header(&a, "X-VB-Agent"), host];
            let call = http("POST /mcp", &headers, WORK_LIST);
            let call = String::from_utf8(call)
                .unwrap()
                .replace("Connection: close\r\n", "");
            let mut stream = connect(&a);
            stream.write_all(call.as_bytes()).unwrap();
            let mut answer = vec![];
            let mut part = [0; 4096];
            // The last piece of an answer has no length.
            while !answer.ends_with(b"\r\n0\r\n\r\n") {
                let length = stream.read(&mut part).unwrap();
                assert!(length > 0, "the connection was closed");
                answer.extend(&part[..length]);
            }
            assert!(answer.starts_with(b"HTTP/1.1 200 "));
            server.remove("a");
            stream.write_all(call.as_bytes()).unwrap();
            let length = stream.read(&mut part).unwrap();
            assert!(part[..length].starts_with(b"HTTP/1.1 401 "));
            assert_eq!(events(log, "called").len(), 1);
        })
        .unwrap();
    });
}

/// Every message gets an error or nothing, and the others still get their answers.
#[test]
fn messages_that_nobody_should_send() {
    with_run("strange_messages", |run, log| {
        serve(run, |server| {
            let a = client(server, "a");
            let with = |arguments: &str| {
                WORK_LIST.replace(r#""arguments":{}"#, &format!(r#""arguments":{arguments}"#))
            };
            let mut bodies: Vec<Vec<u8>> = [
                with("[]"),
                with("1"),
                with("\"{}\""),
                with(r#"{"entry":"\ud800"}"#),
                with(r#"{"section":1e999}"#),
                with(r#"{"entry":["`add`"]}"#),
                WORK_LIST.replace("\"work_list\"", "null"),
                WORK_LIST.replace("\"work_list\"", "[\"work_list\"]"),
                WORK_LIST.replace("tools/call", "tools/\\u0000"),
                WORK_LIST.replace("tools/call", "../../log"),
                WORK_LIST.replace("\"2.0\"", "2.0"),
                format!("[{WORK_LIST},{WORK_LIST}]"),
                format!("{WORK_LIST}{WORK_LIST}"),
                WORK_LIST[..WORK_LIST.len() - 1].into(),
            ]
            .map(String::into_bytes)
            .into();
            bodies.push(with(r#"{"entry":"X"}"#).replace('X', "\u{1}").into());
            let mut not_text = with(r#"{"entry":"X"}"#).into_bytes();
            let place = not_text.iter().position(|byte| *byte == b'X').unwrap();
            not_text[place] = 0xff;
            bodies.push(not_text);
            for body in bodies {
                let reply = a.send(&body);
                let text = String::from_utf8_lossy(&body);
                let is_error = |message: &Value| {
                    message.get("error").is_some() || message["result"]["isError"] == true
                };
                let is_refused = (400..500).contains(&reply.status)
                    || !reply.messages.is_empty() && reply.messages.iter().all(is_error);
                assert!(is_refused, "{text}: {reply:?}");
            }

            let before = events(log, "called").len();
            // Lengths that are not true, and what is not HTTP at all.
            let headers = [
                header(&a, "Authorization"),
                header(&a, "X-VB-Agent"),
                format!("Host: {}", a.address),
            ];
            let good = String::from_utf8(http("POST /mcp", &headers, WORK_LIST)).unwrap();
            let length = format!("Content-Length: {}", WORK_LIST.len());
            for changed in [
                good.replace(&length, "Content-Length: 10"),
                good.replace(&length, "Content-Length: -1"),
                good.replace(&length, "Content-Length: 99999999999999999999999"),
                good.replace(&length, "Content-Length: 1\r\nContent-Length: 2"),
                good.replace(&length, "Transfer-Encoding: chunked"),
                good.replace(" HTTP/1.1", ""),
                format!("X: {}\r\n", "x".repeat(1 << 20)),
                "PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n".into(),
            ] {
                let answer = raw(&a, changed.as_bytes());
                assert!(
                    !answer.starts_with("HTTP/1.1 200"),
                    "{changed:.300}: {answer}"
                );
            }
            for unfinished in [
                &*good.replace(&length, "Content-Length: 1000"),
                &good[..good.len() / 2],
                "\u{16}\u{3}\u{1}",
            ] {
                let answer = cut_off(&a, unfinished.as_bytes());
                assert!(
                    !answer.starts_with("HTTP/1.1 200"),
                    "{unfinished}: {answer}"
                );
            }
            assert_eq!(events(log, "called").len(), before);
            assert_works(&a);
        })
        .unwrap();
    });
}

/// Connections that never finish a request hold nobody up.
#[test]
fn many_unfinished_requests() {
    with_run("unfinished", |run, _| {
        serve(run, |server| {
            let a = client(server, "a");
            let open: Vec<_> = (0..200)
                .map(|index| {
                    let mut stream = connect(&a);
                    let start = [&b""[..], b"POST /mcp HT", b"POST /mcp HTTP/1.1\r\nHost: "];
                    stream.write_all(start[index % 3]).unwrap();
                    stream
                })
                .collect();
            assert_works(&a);
            drop(open);
        })
        .unwrap();
    });
}

/// Huge calls of one agent, all that it can have at once. The others get their answers in
/// the meantime, and what is too long for a message does not reach the run.
#[test]
fn huge_calls_hold_nobody_up() {
    with_run("huge", |run, log| {
        serve(run, |server| {
            let a = client(server, "a");
            let b = client(server, "b");
            let huge = json!({ "rules": "(".repeat(3 << 20) });
            thread::scope(|scope| {
                for _ in 0..8 {
                    scope.spawn(|| a.call("submit_rule", huge.clone()).unwrap_err());
                }
                for _ in 0..5 {
                    assert_works(&b);
                }
            });
            assert!(fs::metadata(log).unwrap().len() < 1 << 20);
            assert_works(&a);
        })
        .unwrap();
    });
}

/// A right rule that the solver does not prove in a short time.
const SLOW: &str = "rewrite slow
  (add (mul (and $a $b) (or $a $b)) (mul (and $a (xor $b -1)) (and $b (xor $a -1))))
  (mul $a $b)";

/// One submission with as many slow proofs as are allowed. It ends in the time that the limits
/// explain. In the meantime, the others get their answers and can add rules, and a run that is
/// killed goes on from its log.
#[test]
fn many_slow_proofs_hold_nobody_up() {
    const PROOF: Duration = Duration::from_millis(500);
    let folder = folder("slow-proofs");
    let mut settings = Settings::new(PROOF);
    settings.stack_pointer_limit = PROOF;
    let count = settings.submission_rules;
    let run = Run::start(model("toymin"), &folder, "run", settings.clone()).unwrap();
    let entries: Vec<_> = run.work_list().unwrap().entries.clone();
    let names = entries.into_iter().map(|entry| entry.name);
    let (own, others): (Vec<_>, Vec<_>) = names.partition(|name| name != "`sub`");
    run.assign("a", &own).unwrap();
    run.assign("b", &others).unwrap();
    let (_, body) = SLOW.split_once('\n').unwrap();
    let kind = SLOW.split(' ').next().unwrap();
    let rules = (0..count).map(|index| format!("{kind} slow{index}\n{body}"));
    let rules = rules.collect::<Vec<_>>().join("\n\n");
    let sub = "select sub\n  (sub $a $b)\n  SUB rd=$dst ra=$a rb=$b";
    serve(&run, |server| {
        let a = client(server, "a");
        let b = client(server, "b");
        let start = Instant::now();
        thread::scope(|scope| {
            let submission = scope.spawn(|| {
                let answer = a.call("submit_rule", json!({ "rules": rules }));
                (answer.unwrap(), start.elapsed())
            });
            while server.activity("a").running.is_empty() {
                assert!(start.elapsed() < Duration::from_secs(60));
                thread::sleep(Duration::from_millis(5));
            }
            let asked = Instant::now();
            b.call("work_list", json!({})).unwrap();
            // On a busy computer, even this easy proof can take longer than the limit.
            loop {
                let answer = b.call("submit_rule", json!({ "rules": sub })).unwrap();
                if answer["is_done"] == true {
                    break;
                }
                let problem = &answer["rules"][0]["problem"];
                assert!(problem.get("unknown").is_some(), "{answer}");
                assert!(asked.elapsed() < Duration::from_secs(60), "{answer}");
            }
            let waited = asked.elapsed();
            assert!(!submission.is_finished(), "nobody waited for the proofs");

            // As after SIGKILL: only the log is left.
            let copy = runs::folder("slow-proofs-killed");
            fs::create_dir_all(copy.join("run")).unwrap();
            fs::copy(folder.join("run/log.jsonl"), copy.join("run/log.jsonl")).unwrap();
            let rules = copy.join("rules");
            let killed = Run::resume(run.model(), &copy, "run", &rules, settings).unwrap();
            assert!(killed.rules().unwrap().contains("select sub"));
            assert!(!killed.rules().unwrap().contains("slow"));
            assert!(!submission.is_finished(), "the proofs have ended before");

            let (answer, time) = submission.join().unwrap();
            println!("others waited {waited:?}, the submission took {time:?}");
            assert_eq!(answer["is_done"], false);
            let results = answer["rules"].as_array().unwrap();
            assert_eq!(results.len(), count);
            for result in results {
                assert!(result["problem"].get("unknown").is_some(), "{result}");
            }
            // Two questions for each rule. What the solver does not limit gets as much again,
            // and a minute for a busy computer.
            let limits = 2 * PROOF * u32::try_from(count).unwrap();
            assert!(time < 2 * limits + Duration::from_secs(60), "{time:?}");
            assert!(waited < limits, "{waited:?}");
        });
        // The whole time allows much for a busy computer. So this compares the time of the
        // solver for one rule with the limit too. The median, because some can be slow.
        let log = fs::read_to_string(folder.join("run/log.jsonl")).unwrap();
        let lines = log.lines().map(|line| serde_json::from_str(line).unwrap());
        let proofs = lines.filter_map(|line: Line| Some(line.event.questions()?.proofs.clone()));
        let proofs = proofs
            .flatten()
            .filter(|proof| proof.rule.starts_with("slow"));
        let times = proofs.map(|proof| proof.solver);
        let mut times: Vec<_> = times
            .filter_map(|solver| solver.bits_milliseconds)
            .collect();
        assert_eq!(times.len(), count);
        times.sort();
        let median = Duration::from_millis(times[count / 2]);
        println!("the median of the solver was {median:?}");
        assert!(median < 2 * PROOF, "{median:?}");
        assert!(!run.rules().unwrap().contains("slow"));
    })
    .unwrap();
}
