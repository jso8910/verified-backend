//! The message for an agent whose limit is near.
use super::{super::breakdown, *};

const TEXT: &str = "Accept your best submission, or leave it.";
/// The message comes at 500.
const HALF: BeforeLimit = BeforeLimit {
    share: 0.5,
    text: TEXT,
};

/// Works on one place inside of the number of agents, after one outside if this is wanted.
fn work_with_message(test: &Test, message: BeforeLimit<'static>, with_outside: bool) {
    let limits = Limits {
        inside: MOST,
        outside: MOST,
    };
    let result = work_with(test, |swarm| {
        let client = Client {
            before_limit: Some(message),
            ..Client::new(swarm)
        };
        Round::new(swarm, &client, 0, limits)?.work(|round| {
            if round.added().is_empty() {
                round.add(MOST, "area", false).unwrap();
            }
            if with_outside && round.added().len() == 1 {
                round.add(MOST, "orchestrator", true).unwrap();
            }
            Ok(())
        })
    });
    assert_eq!(result, Ok(()));
}

/// The messages in the log, as the round, the place and the share.
fn messages(test: &Test) -> Vec<(usize, usize, f64)> {
    test.pick(|event| match event {
        RunnerEvent::LimitNear {
            round,
            group,
            share,
            text,
        } => {
            assert_eq!(text, TEXT);
            Some((round, group, share))
        }
        _ => None,
    })
}

/// How many processes of these agents got the message.
fn heard(test: &Test, agents: &[&str]) -> usize {
    let processes = agents
        .iter()
        .flat_map(|agent| (0..9).filter_map(|number| test.seen(agent, number, "arguments")));
    processes.filter(|all| all.contains(TEXT)).count()
}

/// The first answer has two calls, and the second result comes later.
fn two_calls(input: u64) -> String {
    let mut messages = vec![begun("session")];
    messages.extend(answer("a", input, 0));
    let mut other = answer("a", input, 0).swap_remove(2);
    other["message"]["content"][0]["id"] = json!("call-b");
    messages.extend([other, result("a")]);
    let rest = [
        json!({"type": "system", "subtype": "still_here"}),
        result("b"),
    ];
    let last = ended("interrupted", input, 0);
    format!(
        "last='{last}'\n{}sleep 1\n{}hang\n",
        print(&messages),
        print(&rest)
    )
}

#[test]
fn the_message_comes_once_after_all_results() {
    let test = test("before_limit", 1);
    test.step(FIRST, 0, &two_calls(600));
    // More results come afterwards, and the agent ends by itself.
    test.step(SECOND, 0, &finished("done").replace("100", "600"));
    work_with_message(&test, HALF, true);
    assert!(test.log().contains("still_here"));
    let asked = test.arguments(FIRST, 1);
    assert!(asked.contains(&TEXT.into()));
    assert!(asked.windows(2).any(|pair| pair == ["--resume", "session"]));
    assert!(test.seen(FIRST, 2, "id").is_none());
    assert_eq!(messages(&test), [(0, 0, 0.5)]);
    // The harness has none for the place outside.
    assert_eq!(heard(&test, &[FIRST, SECOND]), 1);
    assert_eq!(test.ends(), [DONE; 2]);
    assert_eq!(test.agents().len(), 2);
}

#[test]
fn an_agent_works_until_its_limit_after_the_message() {
    let test = test("before_limit_used", 1);
    test.step(FIRST, 0, &long(600));
    let mut more = vec![begun("session")];
    more.extend(answer("b", 100, 0));
    more.push(result("b"));
    more.extend(answer("c", 300, 0));
    let last = ended("interrupted", 400, 0);
    let script = format!("last='{last}'\n{}hang\n", print(&more));
    test.step(FIRST, 1, &script);
    work_with_message(&test, HALF, false);
    assert_eq!(messages(&test).len(), 1);
    assert_eq!(heard(&test, &[FIRST]), 1);
    assert_eq!(test.ends(), [LIMIT_USED]);
    assert_eq!(test.agents(), [FIRST]);
}

#[test]
fn nobody_hears_it_before_its_share() {
    let test = test("before_limit_early", 1);
    test.default_step(&finished("done").replace("100", "449"));
    work_with_message(&test, HALF, false);
    assert_eq!(messages(&test), []);
    assert_eq!(heard(&test, &[FIRST]), 0);
}

#[test]
fn the_note_comes_first_and_the_next_agent_gets_the_message() {
    let mut test = test("before_limit_note", 1);
    test.settings.conversation = Some(Conversation {
        note_at: 550,
        end_at: 800,
    });
    test.step(FIRST, 0, &long(600));
    test.step(FIRST, 1, &finished("try a shift next"));
    work_with_message(&test, HALF, false);
    let second = "round1-group1-agent2";
    assert!(
        test.arguments(FIRST, 1)
            .contains(&"please write a note".into())
    );
    let start = test.arguments(second, 0).join("\n");
    assert!(start.contains("try a shift next") && start.contains(TEXT));
    assert_eq!(heard(&test, &[FIRST, second]), 1);
    assert_eq!(messages(&test).len(), 1);
    assert_eq!(test.failures(), [""; 0]);
}

/// Each agent that takes over hears it (Q411), but the log has it once.
#[test]
fn a_crash_does_not_lose_the_message() {
    let mut test = test("before_limit_crash", 1);
    test.settings.attempts = 3;
    // It crashes before it could hear it.
    let crash = working(600, 0).replace("hang\n", "exit 3\n");
    test.step(FIRST, 0, &crash);
    let [second, third] = [2, 3].map(|n| format!("round1-group1-agent{n}"));
    test.step(&second, 0, &working(100, 0).replace("hang\n", "exit 3\n"));
    work_with_message(&test, HALF, false);
    assert!(test.arguments(&second, 0).join("\n").contains(TEXT));
    assert_eq!(test.agents(), [FIRST, &second, &third]);
    assert!(test.arguments(&third, 0).join("\n").contains(TEXT));
    assert_eq!(heard(&test, &[FIRST, &second, &third]), 2);
    assert_eq!(messages(&test).len(), 1);
}

/// The message is in the log then, but no process has started with it.
#[test]
fn a_lost_session_does_not_lose_the_message() {
    let test = test("before_limit_lost", 1);
    test.step(FIRST, 0, &long(600));
    test.step(FIRST, 1, "echo 'No conversation found' >&2\nexit 1\n");
    work_with_message(&test, HALF, false);
    let second = "round1-group1-agent2";
    assert_eq!(test.agents(), [FIRST, second]);
    assert!(test.arguments(second, 0).join("\n").contains(TEXT));
    assert_eq!(messages(&test).len(), 1);
    assert_eq!(test.ends(), [DONE]);
}

#[test]
fn a_wrong_share_is_refused() {
    for share in [0.0, 1.0, -0.5, f64::NAN, f64::INFINITY] {
        let test = test("before_limit_wrong", 1);
        let refused = catch_unwind(AssertUnwindSafe(|| {
            work_with_message(&test, BeforeLimit { share, ..HALF }, false);
        }));
        assert!(refused.is_err(), "{share}");
        assert!(test.log().contains("is no share of a limit"), "{share}");
        assert_eq!(test.agents(), [""; 0]);
    }
}

/// As if the runner had been killed after each line of the log.
#[test]
fn the_message_comes_once_after_every_cut() {
    // The message comes at 100.
    let early = BeforeLimit { share: 0.1, ..HALF };
    let whole = test("before_limit_cut", 1);
    whole.step(FIRST, 0, &long(200));
    work_with_message(&whole, early, false);
    let log = whole.log();
    let lines: Vec<_> = log.split_inclusive('\n').collect();
    let mut both = [0; 2];
    for length in 1..=lines.len() {
        let test = test("before_limit_cut_again", 1);
        fs::create_dir_all(test.folder.join(RUN)).unwrap();
        let cut = lines[..length].concat();
        fs::write(test.folder.join(RUN).join("log.jsonl"), &cut).unwrap();
        breakdown::of(&cut).unwrap();
        let near = test.place(|event| matches!(event, RunnerEvent::LimitNear { .. }));
        let was_heard = near.is_some_and(|near| {
            let later = &test.events()[near..];
            later
                .iter()
                .any(|event| matches!(event, RunnerEvent::Session { .. }))
        });
        let has_ended = !test.ends().is_empty();
        // If it has not heard it, it does so after its next result.
        test.step(FIRST, 0, &long(200));
        if near.is_some() {
            test.step(FIRST, 0, &finished("done"));
        }
        work_with_message(&test, early, false);
        assert!(test.log().starts_with(&cut), "{length}");
        let expected = usize::from(!was_heard);
        assert_eq!(heard(&test, &[FIRST]), expected, "{length}");
        assert_eq!(messages(&test).len(), 1, "{length}");
        assert_eq!(test.ends(), [DONE], "{length}");
        assert_eq!(test.seen(FIRST, 0, "id").is_none(), has_ended, "{length}");
        both[expected] += 1;
    }
    assert!(both.iter().all(|count| *count > 0), "{both:?}");
}
