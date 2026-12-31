//! The runner gives each agent the tools of its place.
use std::{collections::BTreeMap, sync::Mutex};

use harness::tools::Description;
use server::serve_roles;

use super::*;

/// Also after the run continues, because the role follows from the place.
#[test]
fn only_the_orchestrator_can_start_agents() {
    let test = test("places_roles", 1);
    let tool = |name| Description {
        name,
        description: "Does nothing.",
        arguments: json!({ "type": "object" }),
    };
    let tools = [
        (Role::Agent, vec![tool("read")]),
        (Role::Orchestrator, vec![tool("read"), tool("start_agent")]),
    ];
    let tools = BTreeMap::from(tools);
    let both = "call start_agent '{}'\ncall read '{}'\n";
    for agent in [FIRST, SECOND] {
        test.step(agent, 0, &[both, &*working(100, 10)].concat());
        test.step(agent, 1, &[both, &*finished("done")].concat());
    }
    let calls = Mutex::new(vec![]);
    let call = |agent: &str, tool: &str, _: &Value| {
        calls.lock().unwrap().push(format!("{agent}: {tool}"));
        Ok("done".into())
    };
    let limits = Limits {
        inside: MOST,
        outside: MOST,
    };
    for (budget, expected) in [(300.0, Err(Stop::BudgetUsed)), (1e9, Ok(()))] {
        if expected.is_ok() {
            record_raise(&test, budget, 300.0);
        }
        let run = open(&test);
        let result = serve_roles(tools.clone(), call, |server| {
            serve_agents(&test, &run, server, budget, |swarm| {
                let client = Client {
                    has_roles: true,
                    ..Client::new(swarm)
                };
                Round::new(swarm, &client, 0, limits)?.work(|round| {
                    if round.added().is_empty() {
                        round.add(MOST, "orchestrator", true).unwrap();
                        round.add(MOST, "area", false).unwrap();
                    }
                    Ok(())
                })
            })
        });
        assert_eq!(result.unwrap().unwrap(), expected);
        let mut calls = std::mem::take(&mut *calls.lock().unwrap());
        calls.sort();
        let start = format!("{FIRST}: start_agent");
        let expected = [format!("{FIRST}: read"), start, format!("{SECOND}: read")];
        assert_eq!(calls, expected);
    }
}
