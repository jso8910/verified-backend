//! Several agents that really work at once, one of them outside of their number.
use std::sync::Mutex;

use super::{super::breakdown, *};

/// The tests whose runner is in another process.
pub const KILLED: &str = "at_once_killed";
pub const TWICE: &str = "at_once_twice";
const OUTSIDE: &str = FIRST;
const THIRD: &str = "round1-group3-agent1";
const FOURTH: &str = "round1-group4-agent1";
const THREE: [&str; 3] = [OUTSIDE, SECOND, THIRD];
const LIMITS: [f64; 4] = [MOST, MOST, 500.0, 700.0];

/// Adds the places that are not there yet. The first is the one outside.
fn add_four(round: &Places) -> Result<(), Stop> {
    for (number, limit) in LIMITS.iter().enumerate().skip(round.added().len()) {
        match round.add(*limit, &number.to_string(), number == 0) {
            Ok(place) => assert_eq!(place, (0, number)),
            Err(NotAdded::Stopped(stop)) => return Err(stop),
            Err(other) => panic!("{other:?}"),
        }
    }
    Ok(())
}

/// An answer in a session of its own, and then the rest of the script.
fn answering(agent: &str, rest: &str) -> String {
    let mut messages = vec![begun(&format!("session-of-{agent}"))];
    messages.extend(answer("a", 100, 10));
    [&*print(&messages), rest].concat()
}

/// It goes on when all three have answered.
fn together(agent: &str, rest: &str) -> String {
    let files = THREE.map(|agent| format!("{agent}.answered")).join(" ");
    let wait = format!("touch \"$steps/{agent}.answered\"\nwait_for {files}\n{rest}");
    answering(agent, &wait)
}

fn ended_groups(test: &Test) -> Vec<usize> {
    let mut all = test.pick(|event| match event {
        RunnerEvent::GroupEnded { group, .. } => Some(group),
        _ => None,
    });
    all.sort();
    all
}

/// As if the runner had been killed after each line of the log.
#[test]
fn a_round_with_several_agents_continues_after_every_line() {
    let whole = test("at_once_cut", 2);
    let end = print(&[result("a"), ended("done", 100, 10)]);
    whole.step(OUTSIDE, 0, &together(OUTSIDE, &end));
    whole.step(SECOND, 0, &together(SECOND, "exit 3\n"));
    whole.step(THIRD, 0, &together(THIRD, &end));
    assert_eq!(work(&whole, add_four), Ok(()));
    let expected = places(&whole);
    assert_eq!(expected.len(), 4);
    let log = whole.log();
    let lines: Vec<_> = log.split_inclusive('\n').collect();
    let mut most_at_once = 0;
    for length in 1..=lines.len() {
        let test = test("at_once_cut_again", 2);
        fs::create_dir_all(test.folder.join(RUN)).unwrap();
        let cut = lines[..length].concat();
        fs::write(test.folder.join(RUN).join("log.jsonl"), &cut).unwrap();
        breakdown::of(&cut).unwrap();
        let (before, agents) = (spent(&test), test.agents());
        let sessions = test.pick(|event| match event {
            RunnerEvent::Session { agent, session } => Some((agent, session)),
            _ => None,
        });
        let sessions: std::collections::BTreeMap<_, _> = sessions.into_iter().collect();
        let gone = test.pick(|event| match event {
            RunnerEvent::Failed { agent, .. } => Some(agent),
            // Only the second place has a second agent.
            RunnerEvent::GroupEnded { group, .. } => Some(format!(
                "round1-group{}-agent{}",
                group + 1,
                1 + usize::from(group == 1)
            )),
            _ => None,
        });

        assert_eq!(work(&test, add_four), Ok(()), "{length}");
        assert!(test.log().starts_with(&cut), "{length}");
        assert_eq!(places(&test), expected, "{length}");
        assert_eq!(ended_groups(&test), [0, 1, 2, 3], "{length}");
        let after = spent(&test);
        for (agent, tokens) in &before {
            assert!(after[agent] >= *tokens, "{length}: {agent}");
        }
        let is_working = |agent: &&String| !gone.contains(agent);
        most_at_once = most_at_once.max(agents.iter().filter(is_working).count());
        for agent in &agents {
            let has_run = test.seen(agent, 0, "id").is_some();
            assert_eq!(has_run, is_working(&agent), "{length}: {agent}");
            assert!(test.seen(agent, 1, "id").is_none(), "{length}: {agent}");
            if has_run {
                let arguments = test.arguments(agent, 0);
                let resumed = arguments.windows(2).find(|pair| pair[0] == "--resume");
                let session = resumed.map(|pair| &pair[1]);
                assert_eq!(session, sessions.get(agent), "{length}: {agent}");
            }
        }
        let mut all = test.agents();
        let count = all.len();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), count, "{length}");
    }
    assert_eq!(most_at_once, 3);
}

/// What the other process does.
pub fn three_that_wait(name: &str) {
    let mut test = Test::at(name, 0);
    test.settings.agents = 2;
    let result = work(&test, |round| {
        add_four(round)?;
        round.wait_until(|| false)
    });
    assert_eq!(result, Err(Stop::Interrupted));
    std::process::exit(7);
}

/// Starts it, and waits until all three have answered.
fn in_the_middle(test: &Test, name: &str) -> Child {
    let runner = in_another_process(name).spawn().unwrap();
    wait_until(|| {
        let spent = spent(test);
        THREE.iter().all(|agent| spent.get(*agent) == Some(&150.0))
    });
    runner
}

fn all_go_on(test: &Test) {
    wait_until(|| THREE.iter().all(|agent| !is_running_as(test, agent, 0)));
    let before = spent(test);
    assert!(test.seen(FOURTH, 0, "id").is_none());
    assert_eq!(work(test, add_four), Ok(()));
    let after = spent(test);
    for agent in THREE {
        let session = format!("session-of-{agent}");
        assert!(test.arguments(agent, 1).contains(&session), "{agent}");
        assert!(after[agent] >= before[agent], "{agent}");
    }
    assert_eq!(ended_groups(test), [0, 1, 2, 3]);
    assert_eq!(test.agents().len(), 4);
}

#[test]
fn a_killed_round_goes_on_with_all_its_agents() {
    let test = test(KILLED, 2);
    for agent in THREE {
        test.step(agent, 0, &answering(agent, "hang\n"));
    }
    let mut runner = in_the_middle(&test, KILLED);
    runner.kill().unwrap();
    runner.wait().unwrap();
    all_go_on(&test);
}

#[test]
fn a_second_ctrl_c_kills_all_agents_of_a_round() {
    let test = test(TWICE, 2);
    for agent in THREE {
        let script = answering(agent, "sleep 1000\n");
        test.step(agent, 0, &["trap '' INT\n", &*script].concat());
    }
    let mut runner = in_the_middle(&test, TWICE);
    interrupt(&runner);
    thread::sleep(Duration::from_secs(1));
    assert!(
        runner.try_wait().unwrap().is_none(),
        "they ignore the first"
    );
    interrupt(&runner);
    assert_eq!(status_of_stopped(&mut runner).code(), Some(7));
    all_go_on(&test);
}

/// Several threads add places while the budget ends.
#[test]
fn no_place_is_lost_while_the_budget_ends() {
    for turn in 0..4 {
        let mut test = test("at_once_budget", 3);
        test.settings.budget = 150.0 * f64::from(3 + turn);
        let added = Mutex::new(vec![]);
        let stopped = work(&test, |round| {
            thread::scope(|scope| {
                for _ in 0..4 {
                    scope.spawn(|| {
                        loop {
                            match round.add(MOST, "another", false) {
                                Ok(place) => added.lock().unwrap().push(place.1),
                                Err(NotAdded::Stopped(Stop::BudgetUsed)) => return,
                                Err(other) => panic!("{other:?}"),
                            }
                            thread::sleep(Duration::from_millis(100));
                        }
                    });
                }
            });
            Ok(())
        });
        assert_eq!(stopped, Err(Stop::BudgetUsed));
        let mut added = added.into_inner().unwrap();
        added.sort();
        let logged: Vec<_> = places(&test).into_iter().map(|place| place.0).collect();
        assert_eq!(added, logged);
        test.settings.budget = 1e9;
        assert_eq!(work(&test, |_| Ok(())), Ok(()));
        assert_eq!(ended_groups(&test), logged, "{turn}");
    }
}

/// The work of every place but the first panics.
struct Panics<'s, 'a, 'm>(Client<'s, 'a, 'm>);

impl Work for Panics<'_, '_, '_> {
    type Left = String;

    const LIMIT_USED: &'static str = LIMIT_USED;

    fn left(&self, place: Place) -> Result<Left<String>, Stop> {
        assert_eq!(place.1, 0, "on purpose");
        self.0.left(place)
    }

    fn assign(
        &self,
        agent: &str,
        place: Place,
        text: &String,
        note: Option<&str>,
    ) -> Result<Prompt, Stop> {
        self.0.assign(agent, place, text, note)
    }

    fn go_on(&self) -> &str {
        self.0.go_on()
    }

    fn ask_for_note(&self) -> &str {
        self.0.ask_for_note()
    }
}

#[test]
fn a_panic_of_a_worker_ends_the_round() {
    let test = test("at_once_panic", 2);
    test.step(FIRST, 0, &working(100, 10));
    let waited = Mutex::new(None);
    let limits = Limits {
        inside: MOST,
        outside: MOST,
    };
    let panicked = catch_unwind(AssertUnwindSafe(|| {
        work_with(&test, |swarm| {
            let client = Panics(Client::new(swarm));
            Round::new(swarm, &client, 0, limits)?.work(|round| {
                round.add(MOST, "works", false).unwrap();
                round.wait_until(|| has_started(&test, FIRST))?;
                round.add(MOST, "panics", false).unwrap();
                let result = round.wait_until(|| false);
                *waited.lock().unwrap() = Some(result.clone());
                result
            })
        })
    }));
    assert!(panicked.is_err());
    let waited = waited.into_inner().unwrap();
    assert!(matches!(waited, Some(Err(Stop::Everyone(_)))), "{waited:?}");
    wait_until(|| !is_running_as(&test, FIRST, 0));
}
