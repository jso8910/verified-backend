//! Written logs, with invented programs. Each line says only what the report needs.
use harness::log::parse;
use serde_json::json;

use super::*;

const LINE_TIME: u64 = 60_000;

fn log(events: &[Value]) -> Vec<Line> {
    let lines = events.iter().enumerate().map(|(number, event)| {
        let milliseconds = number as u64 * LINE_TIME;
        json!({ "number": number, "milliseconds": milliseconds, "event": event }).to_string() + "\n"
    });
    parse(lines.collect::<String>().as_bytes()).unwrap()
}

fn report(events: &[Value]) -> String {
    let lines = log(events);
    OptimizationReport::new("opt", &lines).unwrap().to_string()
}

#[track_caller]
fn has(text: &str, parts: &[&str]) {
    for part in parts {
        assert!(text.contains(part), "{part} is missing in\n{text}");
    }
}

fn start() -> Value {
    json!({ "optimizes": {
        "isa": "toymin", "run": "run", "proof_seconds": 60.0, "question_seconds": 60.0,
        "prover": search::Versions::current(), "versions": {}, "has_areas": true, "rules": [],
        "not_checked": ["nobody looked"], "left_out": ["big: needs more"], "proofs": [], "stack_pointer": [],
    } })
}

fn happened(event: Value) -> Value {
    json!({ "optimization": event })
}

fn called(agent: &str, tool: &str, arguments: Value) -> Value {
    json!({ "called": { "agent": agent, "call": { "tool": tool, "arguments": arguments } } })
}

fn answered(call: usize, answer: Value, refused: &[&str]) -> Value {
    json!({ "answered": {
        "call": call, "answer": { "Ok": answer }, "milliseconds": 1, "proofs": [],
        "stack_pointer": [], "refused": refused, "limit": null,
    } })
}

fn moved(submission: usize, to: Value) -> Value {
    happened(json!({ "moved": {
        "submission": submission, "to": to, "proofs": [], "stack_pointer": [],
    } }))
}

fn measured(submission: usize, version: u64, cycles: [u64; 2]) -> Value {
    happened(json!({ "measured": {
        "submission": submission, "result": compared(version, cycles),
    } }))
}

/// The tool has measured the rules of the start without this one.
fn tried_without(name: &str, version: u64, result: Value) -> Value {
    happened(json!({ "tried_without": {
        "version": version, "entries": [format!("`{name}`")], "rules": [name], "uncovered": [],
        "result": result,
    } }))
}

/// One program with these cycles before and after. Its size stays, and it is twice as fast at
/// `-Os` as at `-O2`.
fn compared(version: u64, [old, new]: [u64; 2]) -> Value {
    let numbers = |cycles: u64| json!({ "cycles": cycles, "instructions": 5, "bytes": 70 });
    let level = |divided: u64| json!([numbers(old / divided), numbers(new / divided)]);
    let ratios = json!({ "cycles": new as f64 / old as f64, "bytes": 1.0 });
    let means = json!({ "integer": ratios, "floating_point": null, "all": ratios });
    let changed = json!({ "files": 1, "compared": 2, "groups": 1 });
    let compared = json!({
        "version": version,
        "programs": [{ "name": "invented", "group": 0, "levels": [level(1), level(2)] }],
        "groups": [], "totals": [means, means], "changed": [changed, changed, changed],
        "has_unneeded_classes": false, "broken_functions": [], "notes": [], "ran": 1, "stored": 1,
        "milliseconds": { "prepare": 1, "accepted": 1, "submission": 1 },
    });
    json!({ "compared": compared })
}

/// A log that grows, because lines name others by their number.
struct Written(Vec<Value>);

impl Written {
    fn add(&mut self, event: Value) -> usize {
        self.0.push(event);
        self.0.len() - 1
    }

    fn submit(&mut self, agent: &str, number: u64, note: &str) -> usize {
        let arguments = json!({ "rules": "", "replaces": [], "note": note });
        let call = self.add(called(agent, "submit_change", arguments));
        self.add(happened(json!({ "submitted": {
            "call": call, "agent": agent, "number": number, "replaced": [],
            "note": { "name": note, "text": "" },
        } })));
        call
    }

    fn prove(&mut self, submission: usize) {
        self.add(moved(submission, json!({ "proved": { "rules": [] } })));
    }

    fn accept(&mut self, agent: &str, number: u64) {
        let call = self.add(called(agent, "accept", json!({ "submission": number })));
        self.add(json!({ "changed": { "call": call, "removed": [], "added": [] } }));
    }

    fn refuse(&mut self, submission: usize, decision: Value) {
        let to = json!({ "refused": {
            "refused": ["outside_area"], "why": ["It is outside."], "rules": [],
            "areas": [{ "Refused": decision }],
        } });
        self.add(moved(submission, to));
    }

    fn question(&mut self, number: u64, about: &str, text: &str) {
        let call = self.add(called("boss", "wait_for_news", json!({})));
        let question = json!({
            "question": number, "agent": "a", "area": "sums", "about": about, "text": text,
        });
        self.add(answered(call, json!({ "news": ["hello", question] }), &[]));
    }

    fn decide(&mut self, question: u64, about: Value, is_allowed: bool) {
        self.add(happened(json!({ "decided": {
            "question": question, "about": about, "is_allowed": is_allowed, "reason": "",
        } })));
    }

    fn ask(&mut self, about: Value, text: &str) -> usize {
        self.add(happened(json!({ "asked": {
            "call": 0, "agent": "a", "about": about, "text": text,
        } })))
    }
}

#[test]
fn accepted_changes_are_added_up() {
    let mut log = Written(vec![start()]);
    let first = log.submit("a", 1, "one");
    let second = log.submit("a", 2, "two");
    let third = log.submit("a", 3, "three");
    let checked = json!({ "checked": {
        "are_costs_compared": true, "areas": [{ "InScope": "List" }, { "InScope": "Needed" }],
    } });
    for submission in [first, second, third] {
        log.add(moved(submission, checked.clone()));
    }
    log.prove(first);
    log.add(measured(first, 0, [1000, 800]));
    // Its first result is from before the other change.
    log.prove(second);
    log.add(measured(second, 0, [1000, 900]));
    log.accept("a", 1);
    let renewed = json!({ "renewed": { "submission": second, "has_new_rules": true } });
    log.add(happened(renewed));
    log.prove(second);
    log.add(measured(second, 1, [800, 600]));
    // The new agent has the numbers of the old one.
    log.add(happened(json!({ "took_over": { "old": "a", "new": "b" } })));
    log.accept("b", 2);
    log.prove(third);
    log.add(measured(third, 2, [600, 660]));
    let call = log.add(called("b", "accept", json!({ "submission": 3 })));
    let answer = json!({ "submission": 3, "why": "it is slower" });
    log.add(answered(call, answer, &[]));
    let text = report(&log.0);
    has(
        &text,
        &[
            "- -O2: cycles -40.00 %, bytes +0.00 %",
            "| invented | 1000 -> 600 | 70 -> 70 | 500 -> 300 | 70 -> 70 |",
            "Accepted (2):\n- submission 1 of b, first of a, `one`, line 2. -O2: cycles -20.00 %",
            "- submission 2 of b, first of a, `two`, line 4. -O2: cycles -25.00 %",
            "Waiting (1):\n- submission 3 of b, first of a, `three`, line 6: proved and measured. -O2: cycles \
             +10.00 %",
            "`accept` said: it is slower",
            "Waiting submissions: 1.",
            "Not checked before the start:\n- nobody looked",
            "Programs that cannot be measured on this ISA (1):\n- big: needs more",
            "The log does not say that it has ended",
            "only because a rule in scope needed them: 2.",
        ],
    );
    assert!(!text.contains("does not count"), "{text}");

    log.add(happened(json!({ "round_ended": { "by": "runner" } })));
    log.add(json!("finished"));
    has(
        &report(&log.0),
        &[
            "Not accepted before their round ended (1):\n- submission 3",
            "Waiting: none.",
            "It has ended.",
        ],
    );

    // An agent of the next round goes on with it.
    let began = json!({ "began": { "agent": "c", "area": "sums", "ideas": [third] } });
    log.add(happened(began));
    has(
        &report(&log.0),
        &["Waiting (1):\n- submission 1 of c, first of a, `three`"],
    );
    log.add(measured(third, 2, [600, 300]));
    log.accept("c", 1);
    has(
        &report(&log.0),
        &[
            "| invented | 1000 -> 300 |",
            "Accepted (3):",
            "Waiting: none.",
        ],
    );
}

/// No agent has called `accept` for a change by the tool. The totals have both.
#[test]
fn the_tool_changes_rules_before_the_agents_begin() {
    let measured_now = |cycles| json!({ "measured": compared(0, cycles) });
    let mut log = Written(vec![start()]);
    log.0[0]["optimizes"]["tries_start_rules"] = true.into();
    let first = log.add(tried_without("eq", 0, measured_now([1000, 1100])));
    let change = |line: usize, added: &[&str]| json!({ "changed": { "call": line, "removed": [], "added": added } });
    let needed = json!({ "needed": ["no rule covers it"] });
    let needed = log.add(tried_without("ltu", 0, needed));
    let bad = log.add(tried_without("lts", 0, measured_now([1000, 800])));
    log.0[bad]["optimization"]["tried_without"]["uncovered"] = json!(["`les`"]);
    log.add(change(bad, &[]));
    has(
        &report(&log.0),
        &["The tool has not tried all of them, or the log ends before."],
    );
    // Only this one counts for `eq`.
    let again = compared(1, [800, 790]);
    log.add(tried_without("eq", 1, json!({ "measured": again })));
    log.add(happened(json!("start_rules_tried")));
    let call = log.submit("a", 1, "one");
    log.prove(call);
    log.add(measured(call, 1, [800, 600]));
    log.accept("a", 1);
    let text = report(&log.0);
    has(
        &text,
        &[
            "from the start to the end:\n- -O2: cycles -40.00 %, bytes +0.00 %",
            "only the removals by the tool before the agents began:\n- -O2: cycles -20.00 %",
            "only the changes by agents:\n- -O2: cycles -25.00 %",
            "| invented | 1000 -> 600 |",
            "Removed by the tool, in this order (1):\n- `lts` (rules lts), line 4. Without them, \
             -O2: cycles -20.00 %, bytes +0.00 %. -Os: cycles -20.00 %, bytes +0.00 %. These have \
             no rule without them either: `les`.",
            "Tried and not removed (2):\n- `ltu` (rules ltu), line 3. The reason: the compiler \
             needs them: no rule covers it.\n- `eq` (rules eq), line 6. Without them, -O2: cycles \
             -1.25 %",
            "The reason: not both means get better without them.",
            "Accepted (1):\n- submission 1 of a",
        ],
    );
    assert!(!text.contains("nothing can be said"), "{text}");
    assert!(!text.contains("has not tried all"), "{text}");

    let error = |change: Value| {
        let mut events = log.0[..=bad].to_vec();
        events.push(change);
        let lines = self::log(&events);
        let error = OptimizationReport::new("opt", &lines).map(drop);
        let error = error.unwrap_err();
        error.split_once(": ").expect("the line").1.to_owned()
    };
    assert_eq!(error(change(0, &[])), "no call for the change");
    let added = "the tool added rules to those of the start";
    assert_eq!(error(change(bad, &["select x"])), added);
    let without = "the tool removed rules without a comparison";
    assert_eq!(error(change(needed, &[])), without);
    // The numbers of the next change must begin where the last ones end.
    let first = [&log.0[..=bad], &[change(first, &[])], &log.0[bad + 2..]].concat();
    let text = report(&first);
    let wrong = "The numbers of submission 1 of a";
    has(&text, &[wrong, "nothing can be said about all changes"]);
}

/// A wrong program is a warning about the compiler, also if the tool removes nothing.
#[test]
fn a_wrong_result_without_rules_of_the_start_comes_first() {
    let mut result = compared(0, [1000, 800]);
    let wrong = json!({ "problem": "wrong_result", "why": "" });
    result["compared"]["programs"][0]["levels"][1][1] = wrong;
    let mut first = start();
    first["optimizes"]["tries_start_rules"] = true.into();
    let mut with = |problem: &str| {
        result["compared"]["programs"][0]["levels"][1][1]["problem"] = problem.into();
        let result = json!({ "measured": result });
        report(&[first.clone(), tried_without("lts", 0, result)])
    };
    let text = with("wrong_result");
    let wrong = "WRONG RESULT: invented at -Os without the rules of `lts`.";
    assert!(text.starts_with(wrong), "{text}");
    let kept = "The reason: wrong result: invented at -Os without the rules of `lts`.";
    has(&text, &["Removed by the tool, in this order: none.", kept]);
    let text = with("too_long");
    assert!(!text.contains("WRONG RESULT"), "{text}");
    let failed = "The reason: a program failed: invented at -Os without them.";
    has(&text, &[failed]);
    let limit = "reaches its limit of combining steps.";
    has(&with("step_limit"), &[limit]);
    // Nobody reads this section as if the tool had found nothing.
    has(
        &report(&[start()]),
        &["## Rules of the start\n\nThe tool did not try to remove any."],
    );
}

/// Nothing of it is proved, and the report does not say so either.
#[test]
fn a_submission_can_wait_because_of_its_costs() {
    let mut log = Written(vec![start()]);
    let submission = log.submit("a", 1, "one");
    let costs = json!([{ "rule": "r", "costs": { "not_cheaper": { "examples": [] } } }]);
    log.add(moved(submission, json!({ "waiting": { "costs": costs } })));
    let line = "Waiting (1):\n- submission 1 of a, `one`, line 2: waits without a proof, because \
                of its costs";
    has(&report(&log.0), &[line]);

    // It was looked at again.
    for (held, why) in [
        (json!("questions"), "until fewer questions are open"),
        (json!({ "tool": "late" }), "because the tool had a problem"),
    ] {
        let waiting = json!({ "waiting": { "costs": [], "held": held } });
        log.add(moved(submission, waiting));
        let line = format!("line 2: waits without a proof, {why}");
        has(&report(&log.0), &[&line]);
    }

    // Another change made it worthwhile, and its agent asked for the measurement.
    log.prove(submission);
    let wanted = json!({ "measurement_wanted": { "submission": submission } });
    log.add(happened(wanted));
    has(&report(&log.0), &["line 2: proved, without a measurement"]);
}

/// The means of the single changes would be multiplied to something wrong, and nobody would
/// see it.
#[test]
fn numbers_that_do_not_fit_together_give_no_result() {
    let mut log = Written(vec![start()]);
    for (number, cycles) in [(1, [1000, 800]), (2, [900, 700])] {
        let call = log.submit("a", number, "idea");
        log.prove(call);
        log.add(measured(call, number - 1, cycles));
        log.accept("a", number);
    }
    let text = report(&log.0);
    has(
        &text,
        &["The numbers of submission 2 of a do not begin where"],
    );
    assert!(!text.contains("| invented |"), "{text}");
}

#[test]
fn what_the_log_does_not_have_is_no_zero() {
    let text = report(&[start()]);
    has(
        &text,
        &[
            "The numbers are not in the log",
            "Commit of the tool: not in the log.",
            "Together: not in the log.",
            "for everything that it did: not in the log.",
            "only because a rule in scope needed them: not in the log.",
            "Nobody has written the final report.",
        ],
    );
    // The start has the numbers of each program.
    let mut first = start();
    first["optimizes"]["programs"] = json!(["invented"]);
    let numbers = json!({ "cycles": 1000, "instructions": 5, "bytes": 70 });
    first["optimizes"]["numbers"] = json!([[numbers, numbers]]);
    has(
        &report(&[first]),
        &["| invented | 1000 -> 1000 | 70 -> 70 |"],
    );
    // Without a change, the end is the start.
    let mut log = Written(vec![start()]);
    let call = log.submit("a", 1, "one");
    log.prove(call);
    log.add(measured(call, 0, [1000, 800]));
    has(
        &report(&log.0),
        &["| invented | 1000 -> 1000 |", "- -O2: cycles +0.00 %"],
    );
    log.0.extend(agents());
    has(
        &report(&log.0),
        &[
            "Together: 120 weighted tokens, without 1 agents whose tokens are not in the log.",
            "for everything that it did: 120 weighted tokens.",
            "- a, sums (round 1): not in the log. it is done",
            "- boss, orchestrator (round 1): 120 weighted tokens. Its end is not in the log.",
            "Work whose end is not in the log (1):\n- orchestrator (round 1)",
            "Commit of the tool: abc, with changed files.",
        ],
    );
}

/// The orchestrator and an agent, which has no line about its tokens.
fn agents() -> Vec<Value> {
    let place = |group: usize, text: &str, is_outside: bool| {
        json!({ "place": {
            "round": 0, "group": group, "limit": 1000.0, "text": text, "is_outside": is_outside,
            "is_report": false,
        } })
    };
    let agent = |group: usize, name: &str| {
        json!({ "agent": {
            "agent": name, "round": 0, "group": group, "system": "", "first_message": "",
            "tools": "",
        } })
    };
    let weights = json!({
        "input": 1.0, "output": 5.0, "cache_read": 0.1, "cache_write_5_minutes": 1.25,
        "cache_write_1_hour": 2.0,
    });
    let tokens = |input: u64, output: u64| {
        json!({
            "input": input, "output": output, "cache_read": 0, "cache_write_5_minutes": 0,
            "cache_write_1_hour": 0,
        })
    };
    let events = [
        json!({ "began": {
            "version": "1", "model": "m", "cache": "5m", "variables": [],
            "settings": {
                "budget": 1000.0, "previous_budget": null,
                "options": { "weights": weights, "commit": { "hash": "abc", "is_changed": true } },
            },
        } }),
        json!({ "round": { "round": 0, "groups": [] } }),
        place(0, "orchestrator", true),
        place(1, "sums", false),
        agent(0, "boss"),
        agent(1, "a"),
        json!({ "tokens": { "agent": "boss", "count": {
            "total": tokens(20, 20), "reported": tokens(0, 0), "answered_at": 0, "cached": 0,
        } } }),
        json!({ "group_ended": { "round": 0, "group": 1, "reason": "it is done" } }),
    ];
    events.map(|event| json!({ "runner": event })).into()
}

#[test]
fn the_report_says_what_the_areas_cost() {
    let mut log = Written(vec![start()]);
    let list = log.submit("a", 1, "overruled");
    log.refuse(list, json!({ "OtherArea": "loads" }));
    let given_up = log.submit("a", 2, "given up");
    log.refuse(given_up, json!("Orchestrator"));
    let again = log.submit("a", 3, "again");
    log.refuse(again, json!({ "OtherArea": "loads" }));
    // From this line, it waits for four lines.
    let waits = log.submit("a", 4, "again");
    log.add(moved(waits, json!({ "asking": { "parts": [[0, "New"]] } })));
    log.question(1, "new_rule", "");
    let rule = |part: &str| json!({ "rule": { "submission": waits, "edit": 0, "part": part } });
    log.decide(1, rule("New"), false);
    log.refuse(waits, json!("Orchestrator"));
    let asked = log.ask(json!({ "refused_idea": { "submission": list } }), "please");
    log.question(2, "refused_idea", "please");
    log.decide(2, json!({ "asked": { "line": asked } }), true);
    log.ask(json!("area_too_large"), "too much");
    log.question(3, "area_too_large", "too much");
    // No answer of a tool shows this one.
    log.decide(4, rule("Old"), true);
    let arguments = json!({ "rules": "", "replaces": [], "note": "none" });
    let call = log.add(called("a", "submit_change", arguments));
    log.add(answered(call, json!({}), &["no_note"]));
    has(
        &report(&log.0),
        &[
            "Submissions outside of the area: 2 because of a list, 2 because the orchestrator had",
            "the orchestrator overruled this for 1.",
            "submission with the same note followed: 2.",
            "- new_rule: 0 yes, 1 no\n- old_rule: 1 yes, 0 no\n- refused_idea: 1 yes, 0 no",
            "needed any more: 1.",
            "without the stops of the program: 4.0 minutes.",
            "asked by themselves: 2, with an answer: 1, after 3.0 minutes",
            "an area is too large: 1.",
            "Refused (4):\n- submission 1 of a, `overruled`, line 2: It is outside. (outside_area)",
            "became no submission (1):\n- no_note: 1",
        ],
    );
}

/// The reason in the log is about the place. It must not look like that of an earlier agent.
#[test]
fn agents_that_stopped_early_are_counted_for_each_place() {
    let agent = |name: &str| {
        json!({ "agent": {
            "agent": name, "round": 0, "group": 1, "system": "", "first_message": "",
            "tools": "",
        } })
    };
    let failed = |name: &str| json!({ "failed": { "agent": name, "reason": "secret words" } });
    let mut events = vec![start()];
    events.extend(agents());
    let ended = events.pop().unwrap();
    let more = [
        // The same agent twice, because its session went on.
        failed("a"),
        failed("a"),
        json!({ "lost": { "agent": "a", "reason": "secret words" } }),
        agent("b"),
        failed("b"),
        json!({ "too_long": { "agent": "b" } }),
        json!({ "replaced": { "agent": "b", "note": "secret words" } }),
        agent("c"),
    ];
    events.extend(more.map(|event| json!({ "runner": event })));
    events.push(ended);
    let text = report(&events);
    has(
        &text,
        &[
            "- a, sums (round 1): not in the log. Another agent went on with its work.",
            "- b, sums (round 1): not in the log. Another agent went on with its work.",
            "- c, sums (round 1): not in the log. it is done",
            "can count several times (1):",
            "- sums (round 1): crashed or was stuck: 2, lost its session: 1, had too long a \
             conversation: 1, was replaced with a note or without one: 1\n",
        ],
    );
    assert!(!text.contains("secret"), "{text}");
    has(&report(&[start()]), &["can count several times: none."]);
}

/// Q469. The orchestrator answers three times. The second answer calls `decide`, and reads the
/// conversation from the cache.
#[test]
fn the_tokens_for_decisions_are_those_of_the_answers_that_decide() {
    let mut log = Written(vec![start()]);
    log.0.extend(agents());
    let runner = |event: Value| json!({ "runner": event });
    let tokens = |agent: &str, answered_at: u64, input: u64, output: u64, cache_read: u64| {
        runner(json!({ "tokens": { "agent": agent, "count": {
            "total": {
                "input": input, "output": output, "cache_read": cache_read,
                "cache_write_5_minutes": 0, "cache_write_1_hour": 0,
            },
            "reported": Tokens::default(), "answered_at": answered_at, "cached": 0,
        } } }))
    };
    let message = |agent: &str, tool: &str| {
        let call = json!({ "type": "tool_use", "id": "1", "name": format!("mcp__vb__{tool}") });
        let message = json!({ "type": "assistant", "message": { "content": [call] } });
        runner(json!({ "message": { "agent": agent, "message": message.to_string() } }))
    };
    let answered = |log: &mut Written, answered_at, [begin, end]: [[u64; 3]; 2], tools: &[&str]| {
        log.add(tokens("boss", answered_at, begin[0], begin[1], begin[2]));
        for tool in tools {
            log.add(message("boss", tool));
        }
        log.add(tokens("boss", answered_at, end[0], end[1], end[2]));
    };
    answered(&mut log, 1, [[30, 21, 0], [30, 30, 0]], &["overview"]);
    // 10 of input, 20 of output and 1000 from the cache: 10 + 100 + 100.
    let both = ["work_list", "decide", "decide"];
    answered(&mut log, 2, [[40, 31, 1000], [40, 50, 1000]], &both);
    // Nobody else can decide.
    log.add(message("a", "decide"));
    log.add(tokens("a", 1, 500, 500, 0));
    let expected = "For its 1 answers that call `decide`, with the conversation that they read \
                    from the cache: 210 weighted tokens";
    has(&report(&log.0), &[expected]);
    let tokens_of = |input| {
        json!({
            "input": input, "output": 0, "cache_read": 0, "cache_write_5_minutes": 0,
            "cache_write_1_hour": 0,
        })
    };
    // Then a summary follows, which is no part of the answer.
    let mut summary = tokens("boss", 2, 40 + 500, 50 + 7, 1000);
    let estimated = &mut summary["runner"]["tokens"]["count"]["estimated"];
    *estimated = tokens_of(500);
    estimated["output"] = json!(7);
    log.add(summary);
    has(&report(&log.0), &[expected]);
    log.add(runner(json!({ "compared": {
        "agent": "boss", "counted": tokens_of(1), "reported": tokens_of(1), "is_possible": true,
    } })));
    // A helper request of the process that has ended.
    log.add(tokens("boss", 2, 940, 50, 1000));
    has(&report(&log.0), &[expected]);
    answered(
        &mut log,
        3,
        [[950, 51, 2000], [950, 60, 2000]],
        &["overview"],
    );
    has(
        &report(&log.0),
        &[expected, "everything that it did: 1450 weighted tokens"],
    );
    let text = report(&log.0);
    assert!(!text.contains("not exact"), "{text}");
    let uncertain = json!({ "agent": "boss", "why": ["only an estimate"] });
    log.add(runner(json!({ "count_uncertain": uncertain })));
    has(
        &report(&log.0),
        &["Processes after which the count of tokens was not exact: 1. The log says why"],
    );
}

/// Q481. Each line is a minute after the one before, except for the stops.
#[test]
fn waiting_times_leave_out_the_stops_of_the_program() {
    let mut log = Written(vec![start()]);
    let waits = log.submit("a", 1, "idea");
    log.add(moved(waits, json!({ "asking": { "parts": [[0, "New"]] } })));
    let asked = log.ask(json!("area_too_large"), "too much");
    log.add(json!({ "runner": { "stopped": { "reason": "somebody asked" } } }));
    let continued = || {
        json!({ "continued": {
            "proof_seconds": 60.0, "question_seconds": 60.0, "proofs": [], "stack_pointer": [],
        } })
    };
    let first = log.add(continued());
    // Killed at once, without a line.
    let second = log.add(continued());
    log.decide(1, json!({ "asked": { "line": asked } }), true);
    log.refuse(waits, json!("Orchestrator"));
    let mut lines = self::log(&log.0);
    for (from, hours) in [(first, 5), (second, 7)] {
        for line in &mut lines[from..] {
            line.milliseconds += hours * 60 * LINE_TIME;
        }
    }
    let text = OptimizationReport::new("opt", &lines).unwrap();
    // The minutes before the two lines of the starts do not count either.
    has(
        &text.to_string(),
        &[
            "without the stops of the program: 4.0 minutes.",
            "with an answer: 1, after 2.0 minutes",
            "with all stops: 729.0 minutes",
        ],
    );
    // It still waits, and the log ends with a stop.
    let text = OptimizationReport::new("opt", &lines[..=second]).unwrap();
    has(
        &text.to_string(),
        &["without the stops of the program: 2.0 minutes."],
    );
}

/// The log of `start` is one from before it could say this.
#[test]
fn says_whether_agents_saw_the_shares_of_the_rules() {
    let (with, without) = ("Agents and the orchestrator had", "Nobody had");
    for (shows_shares, said, other) in [
        (None, without, with),
        (Some(false), without, with),
        (Some(true), with, without),
    ] {
        let mut first = start();
        if let Some(shows_shares) = shows_shares {
            first["optimizes"]["shows_shares"] = shows_shares.into();
        }
        let text = report(&[first]);
        has(&text, &[&format!("{said} `time_shares`")]);
        assert!(!text.contains(other), "{text}");
    }
}

#[test]
fn a_rule_that_was_searched_again_is_named() {
    let text = report(&[start()]);
    assert!(!text.contains("was replaced before the start"), "{text}");
    let version = |tool: &str| json!({ "specification": "s", "tool": tool, "z3": "1" });
    let mut first = start();
    first["optimizes"]["searched_again"] = json!({
        "optimization": "first", "old_name": "old", "old": { "text": "select old", "line": 3 },
        "reason": "it is wrong for 5", "lines_of_run": 9, "old_prover": version("before"),
        "prover": version("now"), "new_name": "search.new", "new": "select search.new",
    });
    has(
        &report(&[first]),
        &[
            "One rule of the run was replaced before the start: the prover refuses `old` now, \
             and a search without an LLM found `search.new` instead. Its origin is \
             `search:run/first`. The reason: it is wrong for 5. The old rule was proved with",
            "before",
            "and is refused with",
            "does not count for the old rule.",
        ],
    );
}

#[test]
fn what_makes_a_result_worthless_comes_first() {
    let mut first = start();
    first["optimizes"]["from"] = json!("before");
    let mut log = Written(vec![first]);
    let call = log.submit("a", 1, "idea");
    log.prove(call);
    let failure = json!({
        "program": "invented", "level": "-Os", "is_new": true, "problem": "wrong_result",
        "why": "",
    });
    log.add(happened(json!({ "measured": {
        "submission": call, "result": { "tool_failed": { "failures": [failure] } },
    } })));
    log.add(json!({ "runner": { "stopped": { "reason": "somebody asked" } } }));
    let wrong = "WRONG RESULT: invented at -Os with the submission.";
    let text = report(&log.0);
    assert!(text.starts_with(wrong), "{text}");
    has(
        &text,
        &[
            "optimization before had accepted, so its result does not count in comparisons.",
            "can go on: somebody asked",
            "proved, but the tool failed in the measurement",
        ],
    );
    let worthless = "THE RESULT DOES NOT COUNT";
    assert!(!text.contains(worthless), "{text}");
    log.add(json!({ "contradicted": [{ "reason": "both", "rule": "" }] }));
    let text = report(&log.0);
    assert!(text.starts_with(wrong), "{text}");
    assert!(
        text.lines().nth(1).unwrap().starts_with(worthless),
        "{text}"
    );
}

#[test]
fn files_from_before_a_change_are_named() {
    let mut log = Written(vec![start()]);
    let writing = json!({ "writing": { "files": { "toymin.rules": "" } } });
    let now = "Its rules are in rules/toymin/run.opt, with their proofs.";
    let old = "rules/toymin/run.opt has its rules with their proofs from before the last change";
    log.add(writing.clone());
    has(&report(&log.0), &[now]);
    log.submit("a", 1, "one");
    has(&report(&log.0), &[now]);
    log.accept("a", 1);
    let text = report(&log.0);
    has(&text, &[old]);
    assert!(!text.contains(now), "{text}");
    log.add(writing);
    has(&report(&log.0), &[now]);
}

#[test]
fn texts_of_agents_do_not_look_like_the_report() {
    let mut log = Written(vec![start()]);
    let arguments = json!({ "kind": "harness", "text": "# Areas\nThey are too small." });
    let call = log.add(called("a", "report", arguments));
    log.add(answered(call, json!({ "is_done": true }), &[]));
    let arguments = json!({ "kind": "areas", "text": "Mine has two halves." });
    let call = log.add(called("a", "report", arguments));
    log.add(answered(call, json!({ "is_done": true }), &[]));
    log.add(happened(json!({ "run_ended": { "note": "the end" } })));
    let written = json!({ "report_written": { "agent": "r", "text": "all is well" } });
    log.add(happened(written));
    let text = report(&log.0);
    has(
        &text,
        &[
            "a, harness:\n> # Areas\n> They are too small.",
            "a, areas:\n> Mine has two halves.",
            "Reports below that complain about areas: 1.",
            "## Last note of the orchestrator\n\n> the end",
            "## Final report of an agent\n\n> all is well",
        ],
    );
    assert!(!text.contains("Nobody has written"), "{text}");
    has(&text, &["ended it, and the final report is written"]);
    assert!(!text.contains("with their proofs"), "{text}");
    // Writing the files does not hide who ended it.
    log.add(json!({ "writing": { "files": { "toymin.rules": "" } } }));
    log.add(json!("ending"));
    log.add(json!("finished"));
    let text = report(&log.0);
    has(
        &text,
        &[
            "ended it, and the final report is written",
            "Its rules are in rules/toymin/run.opt, with their proofs.",
        ],
    );
    assert!(!text.contains("INCOMPLETE"), "{text}");
    log.add(json!({ "writing": { "files": { "INCOMPLETE.txt": "" } } }));
    has(
        &report(&log.0),
        &["They are INCOMPLETE. INCOMPLETE.txt there"],
    );
    log.add(json!({ "runner": "reserve_used" }));
    has(&report(&log.0), &["The budget is used up"]);
}

#[test]
fn the_log_of_a_selection_run_has_no_such_report() {
    let lines = log(&[json!({ "started": {
        "isa": "toymin", "proof_seconds": 60.0, "question_seconds": 60.0,
    } })]);
    assert!(OptimizationReport::new("opt", &lines).is_err());
    assert!(OptimizationReport::new("opt", &[]).is_err());
}
