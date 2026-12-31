//! The part of the budget that only the final report may use.
use super::{super::breakdown, *};

const DIVIDED: Budget = Budget {
    whole: 650.0,
    reserve: 200.0,
    for_a_round: 100.0,
};
const REPORT: &str = "round1-group4-agent1";
const TEXT: &str = "write the report";

/// Acts in a run whose budget is divided like this.
fn divided<T>(
    test: &Test,
    budget: Budget,
    act: impl FnOnce(&Swarm<Run>) -> T,
) -> Result<T, String> {
    let run = open(test);
    serve(&run, |server| serve_agents(test, &run, server, budget, act)).unwrap()
}

/// What a harness does: a round, and then the report. Returns how both ended.
fn round_and_report(test: &Test, budget: Budget) -> [Result<(), Stop>; 2] {
    let result = divided(test, budget, |swarm| {
        let client = Client::new(swarm);
        let limits = Limits {
            inside: MOST,
            outside: MOST,
        };
        let round = Round::new(swarm, &client, 0, limits);
        let add = |round: &Places| {
            for number in round.added().len()..3 {
                let added = round.add(MOST, "area", number == 0);
                if let Err(NotAdded::Stopped(stop)) = added {
                    return Err(stop);
                }
                added.unwrap();
            }
            Ok(())
        };
        let worked = round.and_then(|round| round.work(add));
        [worked, swarm.write_report(&client, TEXT)]
    });
    result.unwrap()
}

/// All three of the round work until the budget without the reserve is used up.
fn test_of_three(name: &str) -> Test {
    let test = test(name, 2);
    for agent in [FIRST, SECOND, "round1-group3-agent1"] {
        test.step(agent, 0, &working(100, 10));
    }
    test
}

fn stops(test: &Test) -> Vec<String> {
    test.pick(|event| match event {
        RunnerEvent::Stopped { reason } => Some(reason),
        _ => None,
    })
}

fn budget_stops(test: &Test) -> usize {
    test.pick(|event| matches!(event, RunnerEvent::BudgetStopped).then_some(()))
        .len()
}

/// The numbers of the places for reports, each with the whole reserve.
fn reports(test: &Test, reserve: f64) -> Vec<(usize, usize)> {
    test.pick(|event| match event {
        RunnerEvent::Place {
            round,
            group,
            is_report: true,
            limit,
            text,
            is_outside,
        } => {
            assert_eq!((limit, &*text, is_outside), (reserve, TEXT, false));
            Some((round, group))
        }
        _ => None,
    })
}

/// As the harness does it, when the designer allows a larger budget.
fn raise(test: &Test, budget: f64, previous: f64) {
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

#[test]
fn only_the_report_gets_the_reserve() {
    let mut test = test_of_three("reserve");
    test.settings.dollars_for_a_million = 10_000.0;
    assert_eq!(
        round_and_report(&test, DIVIDED),
        [Err(Stop::BudgetUsed), Ok(())]
    );
    assert_eq!(test.agents().last().unwrap(), REPORT);
    assert_eq!(test.ends(), [DONE]);
    assert_eq!(reports(&test, 200.0), [(0, 3)]);
    assert_eq!(spent(&test).values().sum::<f64>(), 600.0);
    let start = test.arguments(REPORT, 0).join("\n");
    assert!(start.contains(TEXT));
    // Claude Code's own limit stays the whole budget, for everybody.
    for agent in [FIRST, REPORT] {
        let arguments = test.arguments(agent, 0);
        let mut pairs = arguments.windows(2);
        let limit = pairs.find(|pair| pair[0] == "--max-budget-usd").unwrap();
        assert_eq!(limit[1].parse(), Ok(6.5), "{agent}");
    }
    let why = "the budget without the reserve is used up: 450 of 650 weighted tokens, of which \
               200 are kept back for the final report";
    assert_eq!(stops(&test), [why]);
    let log = test.pick(|event| match event {
        RunnerEvent::BudgetDivided {
            budget,
            reserve,
            for_a_round,
        } => Some((budget, reserve, for_a_round)),
        _ => None,
    });
    assert_eq!(log, [(650.0, 200.0, 100.0)]);
    breakdown::of(&test.log()).unwrap();

    // Without a raise, nobody works any more, and the report is not written again.
    assert_eq!(
        round_and_report(&test, DIVIDED),
        [Err(Stop::BudgetUsed), Ok(())]
    );
    assert_eq!(test.agents().len(), 4);
}

#[test]
fn a_report_that_uses_its_reserve_stops() {
    // The whole budget is used up at the same time.
    let test = test_of_three("reserve_used");
    let crash = working(100, 10).replace("hang\n", "exit 3\n");
    test.step(REPORT, 0, &crash);
    // Together, both have the reserve and not more.
    test.step("round1-group4-agent2", 0, &working(50, 0));
    let results = round_and_report(&test, DIVIDED);
    assert_eq!(results, [Err(Stop::BudgetUsed), Err(Stop::BudgetUsed)]);
    assert_eq!(spent(&test).values().sum::<f64>(), 650.0);
    let why = "the budget is used up, also the reserve of 200: 650 of 650 weighted tokens";
    assert_eq!(stops(&test)[1..], [why]);

    // Much of the budget is left, but the report has only the reserve.
    let test = super::test("reserve_limit", 2);
    test.step(REPORT, 0, &working(200, 0));
    let much = Budget {
        whole: 10_000.0,
        ..DIVIDED
    };
    assert_eq!(round_and_report(&test, much), [Ok(()), Ok(())]);
    assert_eq!(test.ends(), [DONE, DONE, DONE, LIMIT_USED]);
}

#[test]
fn a_round_does_not_start_if_too_little_is_left() {
    let test = test("reserve_for_a_round", 2);
    let budget = Budget {
        for_a_round: 101.0,
        whole: 750.0,
        ..DIVIDED
    };
    let limits = Limits {
        inside: MOST,
        outside: MOST,
    };
    let second = |budget| {
        divided(&test, budget, |swarm| {
            let client = Client::new(swarm);
            let round = Round::new(swarm, &client, 1, limits).map(|_| ());
            (round, swarm.write_report(&client, TEXT))
        })
    };
    // One place is left open, and the round can go on although too little is left for a new one.
    let first = |add: usize, stop: Result<(), Stop>| {
        divided(&test, budget, |swarm| {
            Round::new(swarm, &Client::new(swarm), 0, limits)?.work(|round| {
                for _ in 0..add {
                    let place = round.add(MOST, "area", false).unwrap();
                    round.wait_until(|| round.has_ended(place))?;
                }
                stop
            })
        })
        .unwrap()
    };
    let later = Err(Stop::Everyone("later".into()));
    assert_eq!(first(3, later.clone()), later);
    assert_eq!(first(0, Ok(())), Ok(()));
    let why = "round 2 does not start: 100 weighted tokens are left without the reserve of 200, \
               and a round needs 101";
    let too_little = Stop::TooLittleLeft(why.into());
    assert_eq!(second(budget), Ok((Err(too_little), Ok(()))));
    assert_eq!(stops(&test), ["later", why]);
    assert_eq!(budget_stops(&test), 0);
    assert_eq!(reports(&test, 200.0), [(0, 3)]);
    assert_eq!(test.agents().last().unwrap(), REPORT);
    let rounds = test.pick(|event| matches!(event, RunnerEvent::Round { .. }).then_some(()));
    assert_eq!(rounds.len(), 1);

    // Exactly enough is enough.
    let other = super::test("reserve_exactly_enough", 2);
    let enough = Budget {
        for_a_round: 450.0,
        ..DIVIDED
    };
    let begun = divided(&other, enough, |swarm| {
        Round::new(swarm, &Client::new(swarm), 0, limits).map(|_| ())
    });
    assert_eq!(begun, Ok(Ok(())));
}

#[test]
fn a_raised_run_works_on_and_gets_a_new_report() {
    let test = test_of_three("reserve_raised");
    let stopped = [Err(Stop::BudgetUsed), Ok(())];
    assert_eq!(round_and_report(&test, DIVIDED), stopped);
    let raised = Budget {
        whole: 2000.0,
        ..DIVIDED
    };
    // Only a raise in the log changes the budget, and nothing changes the reserve.
    let refused = |budget| divided(&test, budget, |_| panic!("agents could start")).unwrap_err();
    assert!(refused(raised).contains("cannot continue"));
    raise(&test, 2000.0, 650.0);
    for wrong in [
        DIVIDED,
        Budget {
            reserve: 100.0,
            ..raised
        },
        Budget {
            for_a_round: 50.0,
            ..raised
        },
        Budget::from(2000.0),
    ] {
        assert!(refused(wrong).contains("cannot continue"), "{wrong:?}");
    }
    assert_eq!(round_and_report(&test, raised), [Ok(()), Ok(())]);
    // The three went on in their sessions.
    for agent in [FIRST, SECOND, "round1-group3-agent1"] {
        assert!(test.arguments(agent, 1).contains(&"--resume".into()));
    }
    assert_eq!(reports(&test, 200.0), [(0, 3), (0, 4)]);
    let agents = test.agents();
    assert_eq!(agents[3..], [REPORT, "round1-group5-agent1"]);
    assert_eq!(test.ends(), [DONE; 5]);
}

#[test]
fn wrong_reserves_are_refused() {
    let test = test("reserve_wrong", 1);
    let wrong = [
        (f64::NAN, 1.0, 1.0),
        (f64::INFINITY, 1.0, 1.0),
        (100.0, f64::NAN, 1.0),
        (100.0, -1.0, 1.0),
        (100.0, 100.0, 0.0),
        (100.0, 1.0, f64::NAN),
        (100.0, 1.0, -1.0),
        (100.0, 50.0, 51.0),
    ];
    for (whole, reserve, for_a_round) in wrong {
        let budget = Budget {
            whole,
            reserve,
            for_a_round,
        };
        let result = divided(&test, budget, |_| panic!("agents could start"));
        assert!(result.unwrap_err().contains("cannot be divided"));
    }
    // A run that keeps nothing back, such as a selection run, has no report.
    let result = divided(&test, 1000.0.into(), |swarm| {
        swarm.write_report(&Client::new(swarm), TEXT)
    });
    assert!(matches!(result, Ok(Err(Stop::Everyone(_)))), "{result:?}");
    assert!(!test.log().contains("budget_divided"));
}

/// Otherwise the agents of the round could use the reserve.
#[test]
fn no_report_begins_while_a_round_works() {
    let test = test("reserve_busy", 1);
    let limits = Limits {
        inside: MOST,
        outside: MOST,
    };
    let result = divided(&test, DIVIDED, |swarm| {
        let client = Client::new(swarm);
        Round::new(swarm, &client, 0, limits)?.work(|_| swarm.write_report(&client, TEXT))
    });
    let Ok(Err(Stop::Everyone(why))) = result else {
        panic!("{result:?}")
    };
    assert!(why.contains("while agents work"), "{why}");
    assert_eq!(test.agents(), [""; 0]);
    assert_eq!(reports(&test, 200.0), []);
}

/// As if the runner had been killed after each line of the log.
#[test]
fn a_report_continues_after_every_line_of_the_log() {
    let whole = test_of_three("reserve_cut");
    // The three can answer once more after a cut, so the last answers need much more here.
    let budget = Budget {
        whole: 1100.0,
        reserve: 650.0,
        ..DIVIDED
    };
    let stopped = [Err(Stop::BudgetUsed), Ok(())];
    assert_eq!(round_and_report(&whole, budget), stopped);
    let log = whole.log();
    let lines: Vec<_> = log.split_inclusive('\n').collect();
    for length in 1..=lines.len() {
        let test = test_of_three("reserve_cut_again");
        fs::create_dir_all(test.folder.join(RUN)).unwrap();
        let cut = lines[..length].concat();
        fs::write(test.folder.join(RUN).join("log.jsonl"), &cut).unwrap();
        let begun = reports(&test, 650.0).len();
        let is_stopped = budget_stops(&test) > 0;
        let before = test.agents().len();

        assert_eq!(round_and_report(&test, budget), stopped, "{length}");
        assert!(test.log().starts_with(&cut), "{length}");
        assert_eq!(reports(&test, 650.0).len(), 1, "{length}");
        let ended = test.ends();
        assert_eq!(ended, [DONE], "{length}");
        // After the stop, only the agent of the report starts.
        if is_stopped {
            let after = test.agents()[before..].to_vec();
            assert!(after.iter().all(|agent| agent == REPORT), "{length}");
            for agent in [FIRST, SECOND, "round1-group3-agent1"] {
                assert!(test.seen(agent, 0, "id").is_none(), "{length}: {agent}");
            }
        }
        if begun == 1 {
            assert!(test.agents().len() <= before + 1, "{length}");
        }
        let spent = spent(&test);
        let of_round = spent.iter().filter(|(agent, _)| *agent != REPORT);
        // The last answers of the three can go above it.
        assert!(of_round.map(|(_, tokens)| tokens).sum::<f64>() < 450.0 + 3.0 * 150.0);
        breakdown::of(&test.log()).unwrap();
    }
}
