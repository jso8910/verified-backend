//! Rounds that get new places while agents work, with a small client that adds them.
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::atomic::{AtomicBool, Ordering},
};

use harness::Run;
use runner::{
    BeforeLimit, Budget, Interrupts, Kind, Left, Limits, NotAdded, Place, Round, Stop, Swarm, Work,
    with_agents,
};
use server::{Prompt, Role, Server, serve};

use super::*;

mod at_once;
mod attacks;
mod before_limit;
mod reserve;
mod roles;
pub use at_once::{KILLED, TWICE, three_that_wait};

/// The highest limit of a place.
const MOST: f64 = 1000.0;
const SECOND: &str = "round1-group2-agent1";
const LIMIT_USED: &str = "the limit of the place is used up";
const DONE: &str = "the agent has nothing more to do";
/// The test whose runner is in another process.
pub const IN_ANOTHER_PROCESS: &str = "places_interrupted";

type Places<'s, 'a, 'm> = Round<'s, 'a, Run<'m>, Client<'s, 'a, 'm>>;

/// Every place has work until its agent ends by itself.
struct Client<'s, 'a, 'm> {
    swarm: &'s Swarm<'a, Run<'m>>,
    /// Only for places inside of the number of agents.
    before_limit: Option<BeforeLimit<'static>>,
    has_roles: bool,
}

impl<'s, 'a, 'm> Client<'s, 'a, 'm> {
    fn new(swarm: &'s Swarm<'a, Run<'m>>) -> Self {
        Self {
            swarm,
            before_limit: None,
            has_roles: false,
        }
    }
}

impl Work for Client<'_, '_, '_> {
    type Left = String;

    const LIMIT_USED: &'static str = LIMIT_USED;

    fn left(&self, place: Place) -> Result<Left<String>, Stop> {
        Ok(Left::Something(self.swarm.text(place).unwrap()))
    }

    fn assign(
        &self,
        agent: &str,
        _: Place,
        text: &String,
        note: Option<&str>,
    ) -> Result<Prompt, Stop> {
        Ok(Prompt {
            system: format!("system of {agent}"),
            first_message: format!("{text}, note: {note:?}"),
            tools: String::new(),
        })
    }

    fn go_on(&self) -> &str {
        "please go on"
    }

    fn ask_for_note(&self) -> &str {
        "please write a note"
    }

    fn before_limit(&self, place: Place) -> Option<BeforeLimit<'_>> {
        let is_inside = self.swarm.kind(place) == Some(Kind::Inside);
        self.before_limit.filter(|_| is_inside)
    }

    fn role(&self, place: Place) -> Option<Role> {
        self.has_roles.then(|| match self.swarm.kind(place) {
            Some(Kind::Outside) => Role::Orchestrator,
            Some(Kind::Report) => Role::Reporter,
            _ => Role::Agent,
        })
    }
}

/// Starts or continues the first round of a run. `add` is for the places.
fn work(test: &Test, add: impl FnOnce(&Places) -> Result<(), Stop>) -> Result<(), Stop> {
    work_in_round(test, 0, MOST, add)
}

fn work_in_round(
    test: &Test,
    number: usize,
    most: f64,
    add: impl FnOnce(&Places) -> Result<(), Stop>,
) -> Result<(), Stop> {
    let limits = Limits {
        inside: most,
        outside: most,
    };
    work_with(test, |swarm| {
        Round::new(swarm, &Client::new(swarm), number, limits)?.work(add)
    })
}

/// Starts or continues the run.
fn work_with<T>(test: &Test, act: impl FnOnce(&Swarm<Run>) -> T) -> T {
    let run = open(test);
    let result = serve(&run, |server| {
        serve_agents(test, &run, server, test.settings.budget, act)
    });
    result.unwrap().unwrap()
}

fn serve_agents<T>(
    test: &Test,
    run: &Run,
    server: &Server,
    budget: impl Into<Budget>,
    act: impl FnOnce(&Swarm<Run>) -> T,
) -> Result<T, String> {
    let interrupts = Interrupts::listen().unwrap();
    let folder = test.folder.join(RUN);
    with_agents(
        run,
        server,
        &test.settings,
        budget,
        &interrupts,
        &folder,
        act,
    )
}

fn open(test: &Test) -> Run<'static> {
    let model = model("toymin");
    let settings = test.harness.clone();
    let run = match test.log().is_empty() {
        true => Run::start(model, &test.folder, RUN, settings),
        false => Run::resume(
            model,
            &test.folder,
            RUN,
            &test.folder.join("rules"),
            settings,
        ),
    };
    run.unwrap()
}

/// As a harness does it, when the designer allows a larger budget. Without it, a run that its
/// budget stopped does not go on.
fn raise(test: &mut Test, budget: f64) {
    record_raise(test, budget, test.settings.budget);
    test.settings.budget = budget;
}

fn record_raise(test: &Test, budget: f64, previous: f64) {
    let settings = harness::log::RunnerSettings {
        budget,
        previous_budget: Some(previous),
        options: Value::Null,
    };
    let began = RunnerEvent::Began {
        version: VERSION.into(),
        model: MODEL.into(),
        cache: "5m".into(),
        variables: vec![],
        settings: Some(settings),
    };
    open(test).record_runner(began).unwrap();
}

/// Adds the places that are not there yet, each with its limit. The text is the number.
fn add_all(round: &Places, limits: &[f64]) -> Result<(), Stop> {
    for (number, limit) in limits.iter().enumerate().skip(round.added().len()) {
        add(round, *limit, &number.to_string())?;
    }
    Ok(())
}

fn add(round: &Places, limit: f64, text: &str) -> Result<Place, Stop> {
    round.add(limit, text, false).map_err(|error| match error {
        NotAdded::Stopped(stop) => stop,
        error => panic!("{error:?}"),
    })
}

/// A run without entries, because the client has none.
fn test(name: &str, agents: usize) -> Test {
    let mut test = Test::new(name, 0);
    test.settings.agents = agents;
    test
}

fn has_started(test: &Test, agent: &str) -> bool {
    test.steps().join(format!("{agent}.0/id")).exists()
}

/// The places in the log, by number, with limit and text.
fn places(test: &Test) -> Vec<(usize, f64, String)> {
    test.pick(|event| match event {
        RunnerEvent::Place {
            round: 0,
            group,
            limit,
            text,
            ..
        } => Some((group, limit, text)),
        _ => None,
    })
}

/// The weighted tokens of each agent, by its last count.
fn spent(test: &Test) -> std::collections::BTreeMap<String, f64> {
    let counts = test.pick(|event| match event {
        RunnerEvent::Tokens { agent, count } => {
            Some((agent, test.settings.weights.of(count.total)))
        }
        _ => None,
    });
    counts.into_iter().collect()
}

#[test]
fn a_place_can_come_while_others_work() {
    let test = test("places_added", 2);
    test.step(FIRST, 0, &format!("wait_for said\n{}", finished("done")));
    test.step(
        SECOND,
        0,
        &format!("touch \"$steps/said\"\n{}", finished("done")),
    );
    let result = work(&test, |round| {
        let first = add(round, MOST, "first")?;
        round.wait_until(|| has_started(&test, FIRST))?;
        assert!(!round.has_ended(first));
        // The first one waits for this one, so a free worker must take it at once.
        assert_eq!(add(round, 500.0, "second")?, (0, 1));
        round.wait_until(|| round.has_ended(first))
    });
    assert_eq!(result, Ok(()));
    assert_eq!(
        places(&test),
        [(0, MOST, "first".into()), (1, 500.0, "second".into())]
    );
    assert_eq!(test.ends(), [DONE; 2]);
    // The place is in the log before its agent.
    let place = |group| {
        let added =
            test.place(|event| matches!(event, RunnerEvent::Place { group: g, .. } if *g == group));
        let agent =
            test.place(|event| matches!(event, RunnerEvent::Agent { group: g, .. } if *g == group));
        added.unwrap() < agent.unwrap()
    };
    assert!(place(0) && place(1));
    let closed = test.pick(|event| matches!(event, RunnerEvent::RoundClosed { .. }).then_some(()));
    assert_eq!(closed.len(), 1);
    assert!(
        test.arguments(SECOND, 0)
            .contains(&"system of round1-group2-agent1".into())
    );
    // A round that has ended gets nothing more, also when the run continues.
    let again = work(&test, |_| panic!("nobody asks again"));
    assert_eq!(again, Ok(()));
    assert_eq!(test.agents().len(), 2);
}

#[test]
fn more_places_than_workers_wait() {
    let test = test("places_wait", 2);
    let outside = "round1-group1-agent1";
    // It works all the time, beside the two others.
    test.step(outside, 0, &format!("wait_for last\n{}", finished("done")));
    let count = format!(
        r#"mkdir -p "$steps/working"
        touch "$steps/working/$agent"
        ls "$steps/working" | wc -l >"$seen/count"
        [ "$agent" = round1-group2-agent1 ] && wait_for working/round1-group3-agent1
        sleep 0.2
        rm "$steps/working/$agent"
        {}"#,
        finished("done")
    );
    test.default_step(&count);
    let last = "round1-group7-agent1";
    test.step(last, 0, &format!("touch \"$steps/last\"\n{count}"));
    let result = work(&test, |round| {
        assert_eq!(round.add(MOST, "outside", true), Ok((0, 0)));
        assert_eq!(
            round.add(MOST, "another", true),
            Err(NotAdded::OutsideTaken)
        );
        (1..7).try_for_each(|number| add(round, MOST, &number.to_string()).map(|_| ()))
    });
    assert_eq!(result, Ok(()));
    assert_eq!(test.ends(), [DONE; 7]);
    // The one outside can start before or after the others.
    let mut agents = test.agents();
    agents.retain(|agent| agent != outside);
    // The two workers take the places in order, but one can be slower until its agent starts.
    // `waiting_places_start_in_their_order` has only one that is free.
    agents[..2].sort();
    assert_eq!(agents[..2], [SECOND, "round1-group3-agent1"]);
    agents.sort();
    assert_eq!(
        agents,
        [2, 3, 4, 5, 6, 7].map(|n| format!("round1-group{n}-agent1"))
    );
    let most = agents.iter().map(|agent| {
        let count = test.seen(agent, 0, "count").unwrap();
        count.trim().parse::<usize>().unwrap()
    });
    assert_eq!(most.max(), Some(2));
}

/// One worker has the first place all the time, so the other one takes the rest.
#[test]
fn waiting_places_start_in_their_order() {
    let test = test("places_order", 2);
    let all = [1, 2, 3, 4, 5, 6].map(|n| format!("round1-group{n}-agent1"));
    let wait = format!("wait_for {}.0\n{}", all[5], finished("done"));
    test.step(FIRST, 0, &wait);
    let result = work(&test, |round| {
        add(round, MOST, "first")?;
        round.wait_until(|| has_started(&test, FIRST))?;
        add_all(round, &[MOST; 6])
    });
    assert_eq!(result, Ok(()));
    assert_eq!(test.agents(), all);
}

/// Workers wait while nobody works, until somebody says that nothing more comes.
#[test]
fn a_place_can_come_when_the_last_agent_ends() {
    let test = test("places_last", 2);
    let result = work(&test, |round| {
        for number in 0..6 {
            let place = add(round, MOST, &number.to_string())?;
            round.wait_until(|| match number % 2 {
                0 => round.has_ended(place),
                // The process has said everything, so its place ends at this moment.
                _ => test
                    .place(|event| {
                        matches!(event, RunnerEvent::Compared { agent, .. }
                        if *agent == format!("round1-group{}-agent1", number + 1))
                    })
                    .is_some(),
            })?;
        }
        Ok(())
    });
    assert_eq!(result, Ok(()));
    assert_eq!(test.ends(), [DONE; 6]);
    assert_eq!(test.agents().len(), 6);
}

#[test]
fn the_limit_of_a_place_stops_only_this_one() {
    let test = test("places_limit", 2);
    // It uses 150 and crashes, so the next agent has only 100 left.
    let crash = format!("{}exit 3\n", working(100, 10).replace("hang\n", ""));
    test.step(FIRST, 0, &crash);
    test.step("round1-group1-agent2", 0, &working(100, 0));
    let ended = "wait_for round1-group1-agent2.0/id\n";
    let much = finished("done").replace("100", "900");
    test.step(SECOND, 0, &format!("{ended}{much}"));
    assert_eq!(work(&test, |round| add_all(round, &[250.0, MOST])), Ok(()));
    let mut ends = test.ends();
    ends.sort();
    assert_eq!(ends, [DONE, LIMIT_USED]);
    let spent = spent(&test);
    assert_eq!(spent[FIRST] + spent["round1-group1-agent2"], 250.0);
    assert_eq!(spent[SECOND], 950.0);
}

/// Also if the run was killed and continues, a place never gets its limit again.
#[test]
fn a_continued_place_keeps_its_limit() {
    let mut test = test("places_limit_continued", 1);
    test.settings.budget = 150.0;
    test.step(FIRST, 0, &working(100, 10));
    let stopped = work(&test, |round| add_all(round, &[250.0]));
    assert_eq!(stopped, Err(Stop::BudgetUsed));
    raise(&mut test, 1e9);
    // The count of the session includes the first process.
    let mut messages = vec![begun("session")];
    messages.extend(answer("b", 100, 0));
    test.step(
        FIRST,
        1,
        &(print(&messages) + "hang\n").replace("hang", "trap 'exit 130' INT; hang"),
    );
    assert_eq!(work(&test, |round| add_all(round, &[250.0])), Ok(()));
    assert_eq!(test.ends(), [LIMIT_USED]);
    assert_eq!(spent(&test)[FIRST], 250.0);
    let arguments = test.arguments(FIRST, 1);
    assert!(arguments.contains(&"--resume".into()));
    assert!(arguments.contains(&"please go on".into()));
}

#[test]
fn wrong_places_are_refused() {
    let test = test("places_refused", 1);
    let result = work(&test, |round| {
        for limit in [MOST + 1.0, f64::INFINITY] {
            let too_large = Err(NotAdded::LimitTooLarge { most: MOST });
            assert_eq!(round.add(limit, "much", false), too_large);
            assert_eq!(round.add(limit, "much", true), too_large);
        }
        for limit in [0.0, -1.0, f64::NAN] {
            assert_eq!(round.add(limit, "nothing", false), Err(NotAdded::NoLimit));
        }
        assert_eq!(round.added(), []);
        thread::scope(|scope| {
            // Another thread can add places too.
            scope.spawn(|| add(round, MOST, "right").unwrap());
        });
        // Only one place at a time can be outside of the number of agents.
        for number in 1..3 {
            let place = round.add(MOST, "outside", true).unwrap();
            assert_eq!(place, (0, number));
            round.wait_until(|| round.has_ended(place))?;
        }
        Ok(())
    });
    assert_eq!(result, Ok(()));
    let texts: Vec<_> = places(&test).into_iter().map(|place| place.2).collect();
    assert_eq!(texts, ["right", "outside", "outside"]);
}

#[test]
fn a_round_starts_only_after_the_one_before() {
    let mut test = test("places_rounds", 1);
    let refused = |test: &Test, number, most| {
        let result = work_in_round(test, number, most, |_| panic!("the round begins"));
        let Err(Stop::Everyone(why)) = result else {
            panic!("{result:?}")
        };
        assert!(test.log().contains(&why), "the log does not say {why}");
    };
    for most in [0.0, f64::NAN, f64::INFINITY] {
        refused(&test, 0, most);
    }
    refused(&test, 1, MOST);
    // The first round stops before anybody has said that nothing more comes.
    test.settings.budget = 150.0;
    let stopped = work(&test, |round| {
        add_all(round, &[MOST])?;
        round.wait_until(|| false)
    });
    assert_eq!(stopped, Err(Stop::BudgetUsed));
    raise(&mut test, 1e9);
    refused(&test, 1, MOST);
    assert_eq!(work(&test, |round| add_all(round, &[MOST])), Ok(()));
    let second = work_in_round(&test, 1, MOST, |round| {
        assert_eq!(round.added(), []);
        assert_eq!(add(round, MOST, "again")?, (1, 0));
        Ok(())
    });
    assert_eq!(second, Ok(()));
    assert_eq!(test.agents(), [FIRST, "round2-group1-agent1"]);
    refused(&test, 0, MOST);
    test.settings.agents = 0;
    refused(&test, 2, MOST);
}

#[test]
fn a_place_that_waits_is_kept_when_the_budget_ends() {
    let mut test = test("places_budget", 1);
    test.settings.budget = 150.0;
    test.step(FIRST, 0, &working(100, 10));
    let limits = [MOST; 2];
    let stopped = work(&test, |round| {
        add_all(round, &limits)?;
        // It would wait for ever if the stop did not wake it.
        let result = round.wait_until(|| false);
        let late = round.add(MOST, "late", false);
        assert_eq!(late, Err(NotAdded::Stopped(Stop::BudgetUsed)));
        result
    });
    assert_eq!(stopped, Err(Stop::BudgetUsed));
    assert_eq!(test.agents(), [FIRST]);
    assert_eq!(places(&test).len(), 2);

    raise(&mut test, 1e9);
    assert_eq!(work(&test, |round| add_all(round, &limits)), Ok(()));
    assert_eq!(test.agents(), [FIRST, SECOND]);
    assert_eq!(places(&test).len(), 2);
    assert_eq!(test.ends(), [DONE; 2]);
}

#[test]
fn a_place_that_waits_starts_after_the_rate_limit() {
    let test = test("places_rate_limit", 2);
    test.step(FIRST, 0, &refused_for(2));
    let is_paused = |event: &RunnerEvent| matches!(event, RunnerEvent::Paused { .. });
    let result = work(&test, |round| {
        add(round, MOST, "first")?;
        round.wait_until(|| test.place(is_paused).is_some())?;
        add(round, MOST, "second").map(|_| ())
    });
    assert_eq!(result, Ok(()));
    let unpaused = test.place(|event| matches!(event, RunnerEvent::Unpaused));
    let second =
        test.place(|event| matches!(event, RunnerEvent::Agent { agent, .. } if agent == SECOND));
    assert!(unpaused.unwrap() < second.unwrap());
    assert_eq!(test.failures(), [""; 0]);
    assert_eq!(test.ends(), [DONE; 2]);
}

#[test]
fn each_agent_that_crashes_is_replaced_in_its_place() {
    let test = test("places_crash", 2);
    test.default_step(&format!(
        "{}exit 3\n",
        working(100, 10).replace("hang\n", "")
    ));
    // Only the second agent of the last place works.
    test.step("round1-group3-agent2", 0, &finished("done"));
    assert_eq!(work(&test, |round| add_all(round, &[MOST; 3])), Ok(()));
    let mut agents = test.agents();
    agents.sort();
    let all = [1, 2, 3].map(|group| [1, 2].map(|n| format!("round1-group{group}-agent{n}")));
    assert_eq!(agents, all.concat());
    assert_eq!(test.failures().len(), 5);
    let failed = "its agents failed too often";
    let mut ends = test.ends();
    ends.sort();
    assert_eq!(ends, [failed, failed, DONE]);
    assert_eq!(spent(&test).values().sum::<f64>(), 6.0 * 150.0);
    let events = test.events();
    let ended = |group| {
        let is_it = |event: &RunnerEvent| matches!(event, RunnerEvent::GroupEnded { group: g, .. } if *g == group);
        events.iter().filter(|event| is_it(event)).count()
    };
    assert_eq!([0, 1, 2].map(ended), [1; 3]);
}

#[test]
fn a_panic_of_whoever_adds_places_ends_the_round() {
    let test = test("places_panic", 2);
    test.step(FIRST, 0, &working(100, 10));
    let panicked = catch_unwind(AssertUnwindSafe(|| {
        work(&test, |round| {
            add(round, MOST, "first")?;
            round.wait_until(|| has_started(&test, FIRST))?;
            panic!("on purpose");
        })
    }));
    assert!(panicked.is_err());
    wait_until(|| !is_running_as(&test, FIRST, 0));
}

/// What the other process does: nobody works, and nobody adds anything.
pub fn wait_for_ever(name: &str) {
    let test = Test::at(name, 0);
    let result = work(&test, |round| {
        let place = add(round, MOST, "only")?;
        round.wait_until(|| round.has_ended(place))?;
        fs::write(test.steps().join("waits"), "").unwrap();
        round.wait_until(|| false)
    });
    assert_eq!(result, Err(Stop::Interrupted));
    std::process::exit(7);
}

#[test]
fn ctrl_c_wakes_everybody_who_waits_for_work() {
    let test = test(IN_ANOTHER_PROCESS, 1);
    let mut runner = in_another_process(IN_ANOTHER_PROCESS).spawn().unwrap();
    wait_until(|| test.steps().join("waits").exists());
    interrupt(&runner);
    assert_eq!(status_of_stopped(&mut runner).code(), Some(7));
    // More can come when the run continues.
    assert_eq!(work(&test, |round| add_all(round, &[MOST; 2])), Ok(()));
    assert_eq!(test.agents(), [FIRST, SECOND]);
}

/// An area and the orchestrator have different limits.
#[test]
fn each_kind_of_place_has_its_own_highest_limit() {
    let test = test("places_kinds", 1);
    let limits = Limits {
        inside: 400.0,
        outside: 800.0,
    };
    let result = work_with(&test, |swarm| {
        Round::new(swarm, &Client::new(swarm), 0, limits)?.work(|round| {
            for (limit, is_outside, most) in [(401.0, false, 400.0), (801.0, true, 800.0)] {
                let refused = round.add(limit, "much", is_outside);
                assert_eq!(refused, Err(NotAdded::LimitTooLarge { most }));
            }
            assert_eq!(round.add(800.0, "orchestrator", true), Ok((0, 0)));
            assert_eq!(round.add(400.0, "area", false), Ok((0, 1)));
            Ok(())
        })
    });
    assert_eq!(result, Ok(()));
    for (inside, outside) in [(0.0, 1.0), (1.0, f64::NAN)] {
        let wrong = Limits { inside, outside };
        let result = work_with(&test, |swarm| {
            Round::new(swarm, &Client::new(swarm), 1, wrong).err()
        });
        assert!(matches!(result, Some(Stop::Everyone(_))), "{result:?}");
    }
}

#[test]
fn places_without_an_agent_can_be_dropped() {
    let test = test("places_dropped", 1);
    // It crashes after the others are dropped, and its place still gets a new agent.
    let crash = working(100, 10).replace("hang\n", "wait_for dropped\nexit 3\n");
    test.step(FIRST, 0, &crash);
    let result = work(&test, |round| {
        add_all(round, &[MOST; 3])?;
        round.wait_until(|| has_started(&test, FIRST))?;
        round.drop_waiting("nobody needs it")?;
        assert_eq!(
            [0, 1, 2].map(|n| round.has_ended((0, n))),
            [false, true, true]
        );
        fs::write(test.steps().join("dropped"), "").unwrap();
        Ok(())
    });
    assert_eq!(result, Ok(()));
    assert_eq!(test.ends(), ["nobody needs it", "nobody needs it", DONE]);
    assert_eq!(test.agents(), [FIRST, "round1-group1-agent2"]);
    // They are gone, also when the run continues.
    assert_eq!(work(&test, |_| panic!("the round is closed")), Ok(()));
    assert_eq!(test.agents().len(), 2);
}

/// A worker has taken this place already, but waits for the rate limit.
#[test]
fn a_place_can_be_dropped_while_its_worker_waits() {
    let test = test("places_dropped_paused", 2);
    test.step(FIRST, 0, &refused_for(2));
    let is_paused = |event: &RunnerEvent| matches!(event, RunnerEvent::Paused { .. });
    let result = work(&test, |round| {
        add(round, MOST, "first")?;
        round.wait_until(|| test.place(is_paused).is_some())?;
        add(round, MOST, "second")?;
        thread::sleep(Duration::from_millis(300));
        round.drop_waiting("nobody needs it")
    });
    assert_eq!(result, Ok(()));
    assert_eq!(test.agents(), [FIRST]);
    assert_eq!(test.ends(), ["nobody needs it", DONE]);
}

/// Fails instead of waiting for ever.
fn until_ended(round: &Places, places: &[Place]) -> Result<(), Stop> {
    let start = Instant::now();
    round.wait_until(|| {
        assert!(start.elapsed() < LONG, "nobody tries again");
        places.iter().all(|place| round.has_ended(*place))
    })
}

/// A process that is refused, and nobody knows until when.
fn refused_without_end(last: &str) -> String {
    let mut messages = vec![begun("session")];
    messages.extend(answer("a", 100, 0));
    messages.extend([result("a"), limited(None)]);
    format!("last='{last}'\n{}hang\n", print(&messages))
}

/// Everybody waits for the first one that tries again. It can be one whose place was dropped.
#[test]
fn dropped_places_do_not_keep_the_others_waiting() {
    let mut test = test("places_dropped_guess", 6);
    test.settings.retry_after = Duration::from_secs(1);
    test.step(FIRST, 0, &refused_without_end(""));
    let is_paused = |event: &RunnerEvent| matches!(event, RunnerEvent::Paused { .. });
    let result = work(&test, |round| {
        let first = add(round, MOST, "first")?;
        round.wait_until(|| test.place(is_paused).is_some())?;
        for _ in 0..5 {
            add(round, MOST, "more")?;
        }
        thread::sleep(Duration::from_millis(300));
        round.drop_waiting("nobody needs it")?;
        until_ended(round, &[first])
    });
    assert_eq!(result, Ok(()));
    assert_eq!(test.agents(), [FIRST]);
}

/// The last count of the refused process reaches the limit, so it does not try again.
#[test]
fn a_used_up_place_does_not_keep_the_others_waiting() {
    let test = test("places_limit_guess", 1);
    let last = ended("interrupted", 400, 0).to_string();
    test.step(FIRST, 0, &refused_without_end(&last));
    let result = work(&test, |round| {
        let places = [add(round, 300.0, "first")?, add(round, MOST, "second")?];
        until_ended(round, &places)
    });
    assert_eq!(result, Ok(()));
    assert_eq!(test.ends(), [LIMIT_USED, DONE]);

    // The same in the selection harness.
    let mut test = Test::new("groups_limit_guess", 2);
    test.settings.open.group_size = 1;
    test.settings.entry_limit = 300.0;
    test.step(FIRST, 0, &refused_without_end(&last));
    let ended = AtomicBool::new(false);
    thread::scope(|scope| {
        scope.spawn(|| {
            let start = Instant::now();
            while !ended.load(Ordering::SeqCst) {
                if start.elapsed() > LONG {
                    // Nothing else ends the threads that wait.
                    eprintln!("nobody tries again");
                    std::process::exit(1);
                }
                thread::sleep(Duration::from_millis(50));
            }
        });
        let outcome = test.start();
        ended.store(true, Ordering::SeqCst);
        outcome.unwrap();
    });
    assert!(test.agents().contains(&"round1-group2-agent1".into()));
}

#[test]
fn a_round_waits_for_all_places_of_the_one_before() {
    let mut test = test("places_closed_and_open", 1);
    test.settings.budget = 150.0;
    test.step(
        FIRST,
        0,
        &["wait_for closed\n", &*working(100, 10)].concat(),
    );
    thread::scope(|scope| {
        scope.spawn(|| {
            let is_closed = |event: &RunnerEvent| matches!(event, RunnerEvent::RoundClosed { .. });
            wait_until(|| test.place(is_closed).is_some());
            fs::write(test.steps().join("closed"), "").unwrap();
        });
        let stopped = work(&test, |round| add_all(round, &[MOST; 2]));
        assert_eq!(stopped, Err(Stop::BudgetUsed));
    });
    raise(&mut test, 1e9);
    let early = work_in_round(&test, 1, MOST, |_| panic!("the round begins"));
    assert!(matches!(early, Err(Stop::Everyone(_))), "{early:?}");
    assert_eq!(work(&test, |_| panic!("it is closed")), Ok(()));
    assert_eq!(work_in_round(&test, 1, MOST, |_| Ok(())), Ok(()));
}

/// Whoever adds places forgets the stop. More can still come when the run continues.
#[test]
fn a_stopped_round_is_not_closed() {
    let mut test = test("places_forgotten_stop", 1);
    test.settings.budget = 150.0;
    test.step(FIRST, 0, &working(100, 10));
    let stopped = work(&test, |round| {
        add_all(round, &[MOST])?;
        assert_eq!(round.wait_until(|| false), Err(Stop::BudgetUsed));
        Ok(())
    });
    assert_eq!(stopped, Err(Stop::BudgetUsed));
    raise(&mut test, 1e9);
    assert_eq!(work(&test, |round| add_all(round, &[MOST; 2])), Ok(()));
    assert_eq!(test.agents(), [FIRST, SECOND]);
}

/// As if the runner had been killed after each line of the log.
#[test]
fn a_round_continues_after_every_line_of_its_log() {
    let whole = test("places_cut", 1);
    let crash = format!("{}exit 3\n", working(100, 10).replace("hang\n", ""));
    whole.step(FIRST, 0, &crash);
    let limits = [MOST, 500.0, 700.0];
    assert_eq!(work(&whole, |round| add_all(round, &limits)), Ok(()));
    let log = whole.log();
    let lines: Vec<_> = log.split_inclusive('\n').collect();
    let expected = places(&whole);
    assert_eq!(expected.len(), 3);
    for length in 1..=lines.len() {
        let test = test("places_cut_again", 1);
        fs::create_dir_all(test.folder.join(RUN)).unwrap();
        let cut = lines[..length].concat();
        fs::write(test.folder.join(RUN).join("log.jsonl"), &cut).unwrap();
        let before = spent(&test);
        let agents = test.agents();
        let sessions = test.pick(|event| match event {
            RunnerEvent::Session { agent, .. } => Some(agent),
            _ => None,
        });
        let ends = test.ends().len();
        let failures = test.failures().len();

        assert_eq!(work(&test, |round| add_all(round, &limits)), Ok(()));
        assert!(test.log().starts_with(&cut), "{length}");
        assert_eq!(places(&test), expected, "{length}");
        assert_eq!(test.ends().len(), 3, "{length}");
        let after = spent(&test);
        for (agent, tokens) in &before {
            assert!(after[agent] >= *tokens, "{length}: {agent}");
        }
        // The agent that was working goes on, with its session if it had one.
        if agents.len() > ends + failures {
            let agent = agents.last().unwrap();
            let arguments = test.arguments(agent, 0);
            let is_continued = arguments.contains(&"--resume".into());
            assert_eq!(is_continued, sessions.contains(agent), "{length}");
        }
        // Nobody starts twice, and the places keep their order.
        let all = test.agents();
        let mut sorted = all.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(all, sorted, "{length}");
    }
}
