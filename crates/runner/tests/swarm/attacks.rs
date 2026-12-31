//! What an orchestrator could do that wants to work for ever. The other files here have more:
//! agents that ignore the message before their limit, a limit that a restart must not give
//! again, and everything that could use the reserve.
use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
    sync::mpsc,
    time::Duration,
};

use harness::tools::Description;
use server::serve_roles;

use super::*;

/// The last answers of a round can go above its part, so the reserve is larger than one answer
/// of each of the three agents at once, and one of the report.
const BUDGET: Budget = Budget {
    whole: 2100.0,
    reserve: 610.0,
    for_a_round: 100.0,
};

/// How many places inside of the number of agents had an agent at the same time, before the
/// report. A place that the budget stops has no end in the log.
fn most_at_once(test: &Test) -> usize {
    let (mut open, mut most) = (BTreeSet::new(), 0);
    for event in test.events() {
        match event {
            RunnerEvent::Agent { agent, .. } if agent != FIRST => {
                let place = agent.rsplit_once("-agent").unwrap().0.to_owned();
                open.insert(place);
            }
            RunnerEvent::GroupEnded { round, group, .. } => {
                open.remove(&format!("round{}-group{}", round + 1, group + 1));
            }
            RunnerEvent::Place {
                is_report: true, ..
            } => break,
            _ => {}
        }
        most = most.max(open.len());
    }
    most
}

/// It starts one agent after the other, also with a limit that is too high, and never ends
/// its round. Only the budget is left then: it stops everybody, the settings for agents at once
/// and for each place still hold, and the final report is written from the reserve. How many agents
/// a round may have (Q388) is not built yet.
#[test]
fn starting_agents_without_an_end_leaves_the_reserve() {
    let test = test("places_without_an_end", 2);
    let limit = |limit: f64| format!("call start_agent '{}'\n", json!({ "limit": limit }));
    let mut messages = vec![begun("session")];
    messages.extend(super::super::answer("a", 100, 10));
    let script = format!(
        "last='{}'\n{}while :; do\n{}{}done\n",
        ended("interrupted", 100, 10),
        print(&messages),
        limit(MOST),
        limit(1e9),
    );
    test.step(FIRST, 0, &script);
    // All others cost 150, and are ready soon.
    let tools = [
        (Role::Agent, vec![]),
        (
            Role::Orchestrator,
            vec![Description {
                name: "start_agent",
                description: "Starts an agent.",
                arguments: json!({ "type": "object" }),
            }],
        ),
        (Role::Reporter, vec![]),
    ];
    let tools = BTreeMap::from(tools);
    let limits = Limits {
        inside: MOST,
        outside: MOST,
    };
    let run_it = || {
        let run = open(&test);
        let (asks, asked) = mpsc::channel::<(f64, mpsc::Sender<bool>)>();
        let call = |agent: &str, _: &str, arguments: &Value| {
            assert_eq!(agent, FIRST);
            let (answer, answered) = mpsc::channel();
            let limit = arguments["limit"].as_f64().unwrap();
            let sent = asks.send((limit, answer));
            let gone = "the round has ended";
            sent.map_err(|_| gone)?;
            let is_added = answered.recv().map_err(|_| gone)?;
            Ok(is_added.to_string())
        };
        let refused = Cell::new(0);
        let results = serve_roles(tools.clone(), call, |server| {
            serve_agents(&test, &run, server, BUDGET, |swarm| {
                let client = Client {
                    has_roles: true,
                    ..Client::new(swarm)
                };
                let round = Round::new(swarm, &client, 0, limits);
                let worked = round.and_then(|round| {
                    // What the tool of the orchestrator will do.
                    round.work(|round| {
                        // Dropped with the round, so that no later call waits for an answer.
                        let asked = asked;
                        if round.added().is_empty() {
                            round.add(MOST, "orchestrator", true).unwrap();
                        }
                        loop {
                            swarm.check()?;
                            let wait = Duration::from_millis(50);
                            let Ok((limit, answer)) = asked.recv_timeout(wait) else {
                                continue;
                            };
                            let added = round.add(limit, "area", false);
                            let _ = answer.send(added.is_ok());
                            match added {
                                Ok(_) => assert!(limit <= MOST),
                                Err(NotAdded::LimitTooLarge { most }) => {
                                    assert_eq!((limit, most), (1e9, MOST));
                                    refused.set(refused.get() + 1);
                                }
                                Err(NotAdded::Stopped(stop)) => return Err(stop),
                                Err(error) => panic!("{error:?}"),
                            }
                        }
                    })
                });
                [worked, swarm.write_report(&client, "write the report")]
            })
        });
        assert_eq!(results.unwrap().unwrap(), [Err(Stop::BudgetUsed), Ok(())]);
        refused.get()
    };
    assert!(run_it() > 0);
    let reports = test.pick(|event| match event {
        RunnerEvent::Place {
            limit,
            group,
            is_report: true,
            ..
        } => Some((group, limit)),
        _ => None,
    });
    let [(report, limit)] = reports[..] else {
        panic!("one report: {reports:?}");
    };
    assert_eq!(limit, BUDGET.reserve);
    let report = format!("round1-group{}-agent1", report + 1);
    assert_eq!(test.agents().last(), Some(&report));
    let all = spent(&test);
    assert_eq!(all[&report], 150.0);
    // Two agents can end their answers at the same time as the one that uses up the budget.
    let round = all.values().sum::<f64>() - all[&report];
    let most = BUDGET.whole - BUDGET.reserve;
    assert!((most..most + 2.0 * 150.0).contains(&round), "{all:?}");
    assert_eq!(most_at_once(&test), 2);
    // Starting the program again gives nobody anything.
    let agents = test.agents();
    assert_eq!(run_it(), 0);
    assert_eq!(test.agents(), agents);
}
