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
    record_raise(&test, 2000.0, 650.0);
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

/// A last count can be lower than the estimate that stopped the run. That opens nothing again.
#[test]
fn only_a_raise_continues_what_an_estimate_stopped() {
    let lower = |estimate| {
        let last = ended("interrupted", 0, 7);
        format!("last='{last}'\n{}", writing(estimate))
    };
    let of_round = [FIRST, SECOND, "round1-group3-agent1"];
    let has_waited = |test: &Test| {
        for agent in of_round {
            assert!(test.seen(agent, 1, "id").is_none(), "{agent}");
        }
    };
    let silent = print(&[begun("session")]) + "hang\n";
    // The first agent stops the others. One that ends before `claude.sh` has written its ID
    // would not count, and its next process would be the silent one again.
    let after_others = |step: &str| {
        let others = of_round[1..].iter().map(|agent| format!(" {agent}.0/id"));
        format!("wait_for{}\n{step}", others.collect::<String>())
    };

    let test = test("reserve_lower_count", 2);
    test.step(FIRST, 0, &after_others(&lower(95)));
    of_round[1..]
        .iter()
        .for_each(|agent| test.step(agent, 0, &silent));
    // Something else stops the report, so it can go on later.
    let limit = json!({"type": "rate_limit_event", "rate_limit_info": {
        "status": "rejected", "errorCode": "credits_required"}});
    test.step(REPORT, 0, &print(&[begun("session"), limit]));
    let [worked, written] = round_and_report(&test, DIVIDED);
    assert_eq!(worked, Err(Stop::BudgetUsed));
    assert!(matches!(written, Err(Stop::Everyone(_))), "{written:?}");
    assert!(spent(&test).values().sum::<f64>() < 450.0);
    for _ in 0..2 {
        let result = divided(&test, DIVIDED, |swarm| {
            let client = Client::new(swarm);
            let written = swarm.write_report(&client, TEXT);
            // The end of the report opens nothing for a round.
            (written, swarm.check())
        });
        assert_eq!(result, Ok((Ok(()), Err(Stop::BudgetUsed))));
        assert_eq!(
            round_and_report(&test, DIVIDED),
            [Err(Stop::BudgetUsed), Ok(())]
        );
    }
    has_waited(&test);
    assert!(test.seen(REPORT, 1, "id").is_some());
    assert_eq!(test.agents().len(), 4);
    assert_eq!(budget_stops(&test), 1);
    assert!(stops(&test).last().unwrap().contains("nobody raised it"));

    // The same for the whole budget, which the report used up.
    let test = super::test("reserve_lower_count_of_report", 2);
    test.step(FIRST, 0, &after_others(&working(100, 70)));
    of_round[1..]
        .iter()
        .for_each(|agent| test.step(agent, 0, &silent));
    test.step(REPORT, 0, &lower(45));
    for _ in 0..2 {
        let result = round_and_report(&test, DIVIDED);
        assert_eq!(result, [Err(Stop::BudgetUsed), Err(Stop::BudgetUsed)]);
    }
    assert!(spent(&test).values().sum::<f64>() < 650.0);
    has_waited(&test);
    assert!(test.seen(REPORT, 1, "id").is_none());
    // Then all of them go on.
    record_raise(&test, 2000.0, 650.0);
    let raised = Budget {
        whole: 2000.0,
        ..DIVIDED
    };
    assert_eq!(round_and_report(&test, raised), [Ok(()), Ok(())]);
    for agent in of_round {
        assert!(test.seen(agent, 1, "id").is_some(), "{agent}");
    }
}

/// The budget was not used up before, so only the end of the report closes the reserve.
#[test]
fn the_reserve_is_closed_after_the_report() {
    let test = test("reserve_closed", 1);
    let limits = Limits {
        inside: MOST,
        outside: MOST,
    };
    let third = "round2-group1-agent1";
    test.step(third, 0, &working(100, 10));
    let result = divided(&test, DIVIDED, |swarm| {
        let client = Client::new(swarm);
        let work = |number| {
            let round = Round::new(swarm, &client, number, limits)?;
            round.work(|round| add_all(round, &[MOST; 2]))
        };
        assert_eq!(work(0), Ok(()));
        // It has 300 now, and 150 more for the round, in which one place still waits.
        let report = swarm.write_report(&client, TEXT);
        (report, work(1))
    });
    assert_eq!(result, Ok((Ok(()), Err(Stop::BudgetUsed))));
    assert!(!test.agents().contains(&"round2-group2-agent1".into()));
}

/// Its agents could use the reserve.
#[test]
fn no_round_works_during_the_report() {
    let test = test_of_three("reserve_busy_report");
    let report = "round1-group5-agent1";
    test.step(
        report,
        0,
        &["wait_for refused\n", &*finished("done")].concat(),
    );
    let limits = Limits {
        inside: MOST,
        outside: MOST,
    };
    let refused = divided(&test, DIVIDED, |swarm| {
        let client = Client::new(swarm);
        let round = Round::new(swarm, &client, 0, limits).unwrap();
        // The last place waits, and nobody says that no more come.
        let stopped = round.work(|round| {
            round.add(MOST, "orchestrator", true).unwrap();
            add_all(round, &[MOST; 4])?;
            round.wait_until(|| false)
        });
        assert_eq!(stopped, Err(Stop::BudgetUsed));
        thread::scope(|scope| {
            let other = scope.spawn(|| {
                wait_until(|| has_started(&test, report));
                let refused = round.work(|_| Ok(()));
                fs::write(test.steps().join("refused"), "").unwrap();
                refused
            });
            let _ = swarm.write_report(&client, TEXT);
            other.join().unwrap()
        })
    });
    let Ok(Err(Stop::Everyone(why))) = refused else {
        panic!("{refused:?}")
    };
    assert!(why.contains("a round cannot work while"), "{why}");
    assert!(!test.agents().contains(&"round1-group4-agent1".into()));
    for agent in [FIRST, SECOND, "round1-group3-agent1"] {
        assert!(test.seen(agent, 1, "id").is_none(), "{agent}");
    }
}

/// Only the budget may be used up. After an error for everybody, no agent can work.
#[test]
fn no_report_begins_after_another_stop() {
    let test = test("reserve_other_stop", 1);
    let wrong = Err(Stop::Everyone("something is wrong".into()));
    let limits = Limits {
        inside: MOST,
        outside: MOST,
    };
    let result = divided(&test, DIVIDED, |swarm| {
        let client = Client::new(swarm);
        let round = Round::new(swarm, &client, 0, limits).unwrap();
        assert_eq!(round.work(|_| wrong.clone()), wrong);
        swarm.write_report(&client, TEXT)
    });
    assert_eq!(result, Ok(wrong));
    assert_eq!(reports(&test, 200.0), []);
    assert_eq!(test.agents(), [""; 0]);
}

/// Everybody has to wait, but the reserve stays for the report.
#[test]
fn the_report_goes_on_after_a_rate_limit() {
    let guess = print(&[begun("session"), limited(None)]) + "hang\n";
    for (name, script) in [
        ("reserve_rate_limit", refused_for(2)),
        ("reserve_rate_limit_guess", guess),
    ] {
        let test = test_of_three(name);
        test.step(REPORT, 0, &script);
        let stopped = [Err(Stop::BudgetUsed), Ok(())];
        assert_eq!(round_and_report(&test, DIVIDED), stopped, "{name}");
        assert!(test.seen(REPORT, 1, "id").is_some(), "{name}");
        assert_eq!(test.agents().len(), 4, "{name}");
    }
}

/// Nobody would work on it, and the log would forget the report.
#[test]
fn a_round_gets_no_place_during_the_report() {
    let test = test_of_three("reserve_add_late");
    test.step(
        REPORT,
        0,
        &["wait_for added\n", &*finished("done")].concat(),
    );
    let limits = Limits {
        inside: MOST,
        outside: MOST,
    };
    let result = divided(&test, DIVIDED, |swarm| {
        let client = Client::new(swarm);
        let round = Round::new(swarm, &client, 0, limits).unwrap();
        let stopped = round.work(|round| {
            round.add(MOST, "orchestrator", true).unwrap();
            add_all(round, &[MOST; 3])
        });
        assert_eq!(stopped, Err(Stop::BudgetUsed));
        thread::scope(|scope| {
            scope.spawn(|| {
                wait_until(|| has_started(&test, REPORT));
                let late = round.add(MOST, "late", false);
                fs::write(test.steps().join("added"), "").unwrap();
                assert_eq!(late, Err(NotAdded::ReportIsWritten));
            });
            assert_eq!(swarm.write_report(&client, TEXT), Ok(()));
        });
        let late = round.add(MOST, "late", false);
        assert_eq!(late, Err(NotAdded::Stopped(Stop::BudgetUsed)));
        swarm.write_report(&client, TEXT)
    });
    assert_eq!(result, Ok(Ok(())));
    assert_eq!(reports(&test, 200.0), [(0, 3)]);
    assert_eq!(test.agents().len(), 4);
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
