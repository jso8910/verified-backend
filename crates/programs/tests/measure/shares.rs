//! Shares of the cycles, with numbers that are calculated by hand.
use std::collections::{BTreeMap, BTreeSet};

use programs::measure::{Failure, NoShares, Share, Shares, Time, Timed, Uses};

use super::{time::time, *};

fn timed(group: Option<usize>, marks: &[(&str, u64)], unmarked: u64) -> Timed {
    Timed {
        group,
        time: Ok(time(marks, unmarked)),
    }
}

/// A group with two programs, one with a single program, and a program without a group.
fn two_groups() -> List {
    List {
        groups: vec![
            group("first", Arithmetic::Integer, &["a", "b"]),
            group("second", Arithmetic::FloatingPoint, &["c"]),
        ],
        others: vec![program("d")],
    }
}

fn is_share(found: Share, of_cycles: f64, groups: usize) {
    assert!((found.of_cycles - of_cycles).abs() < 1e-12, "{found:?}");
    assert_eq!(found.groups, groups);
}

/// A mean over all programs, or one that also counts `d`, would give other numbers.
#[test]
fn each_group_counts_once() {
    let times = [
        timed(
            Some(0),
            &[("add", 50), ("add:copy:tied_copy", 20), ("mul$five", 10)],
            20,
        ),
        // Long, and it counts no more than the short one.
        timed(Some(0), &[("add:spill", 1000), ("never", 0)], 3000),
        timed(Some(1), &[("mul$five$six", 1), ("jump:long_jump", 1)], 2),
        timed(None, &[("other", 7), ("add", 90)], 3),
    ];
    let shares = Shares::of(&two_groups(), &times).unwrap();
    let names: Vec<_> = shares.rules.keys().map(String::as_str).collect();
    assert_eq!(names, ["add", "jump", "mul", "never"]);
    is_share(shares.rules["add"], (0.7 + 0.25) / 2.0 / 2.0, 1);
    is_share(shares.rules["mul"], (0.1 / 2.0 + 0.25) / 2.0, 2);
    is_share(shares.rules["jump"], 0.25 / 2.0, 1);
    // Its instructions never ran.
    is_share(shares.rules["never"], 0.0, 0);
    is_share(shares.no_rule, ((0.2 + 0.75) / 2.0 + 0.5) / 2.0, 2);
    assert_eq!(shares.groups, 2);

    let rules = shares.rules.values().map(|share| share.of_cycles);
    let all = rules.sum::<f64>() + shares.no_rule.of_cycles;
    assert!((all - 1.0).abs() < 1e-12, "{all}");

    // These are parts of the same cycles. A copy with two purposes counts once.
    is_share(shares.with_purpose, ((0.2 + 0.25) / 2.0 + 0.25) / 2.0, 2);
    is_share(shares.rewrites["five"], (0.1 / 2.0 + 0.25) / 2.0, 2);
    is_share(shares.rewrites["six"], 0.25 / 2.0, 1);
}

/// `d` has no group.
#[test]
fn uses_are_added_up_over_the_groups() {
    let with = |group, uses: &[(&str, u64)]| {
        let uses = uses.iter().map(|(name, count)| (name.to_string(), *count));
        let time = Time {
            uses: uses.collect(),
            ..time(&[("add", 1)], 1)
        };
        Timed {
            group,
            time: Ok(time),
        }
    };
    let times = [
        with(Some(0), &[("add", 2), ("five", 1)]),
        with(Some(0), &[("add", 3)]),
        with(Some(1), &[("add", 4), ("six", 7)]),
        with(None, &[("add", 100), ("other", 1)]),
    ];
    let shares = Shares::of(&two_groups(), &times).unwrap();
    let uses = [("add", 9, 2), ("five", 1, 1), ("six", 7, 1)];
    let uses = uses.map(|(name, places, groups)| (name.to_owned(), Uses { places, groups }));
    assert_eq!(shares.uses, BTreeMap::from(uses));
    // Also rules that wrote no instruction.
    let names: BTreeSet<_> = shares.names().map(String::as_str).collect();
    assert_eq!(names, BTreeSet::from(["add", "five", "six"]));
}

#[test]
fn there_is_no_part_of_an_overview() {
    let list = two_groups();
    let good = || {
        vec![
            timed(Some(0), &[("add", 1)], 1),
            timed(Some(0), &[], 2),
            timed(Some(1), &[("add", 1)], 1),
            timed(None, &[], 1),
        ]
    };
    assert!(Shares::of(&list, &good()).is_ok());
    // Also the one without a group counts here (Q380).
    for index in 0..4 {
        let failure = Failure {
            problem: Problem::TooLong,
            text: "p at -O2: too long".into(),
        };
        let mut times = good();
        times[index].time = Err(failure.clone());
        let shares = Shares::of(&list, &times);
        assert_eq!(shares, Err(NoShares::Failed(vec![failure])));
    }
    let is_wrong = |times: &[Timed]| {
        let shares = Shares::of(&list, times);
        assert!(matches!(shares, Err(NoShares::Wrong(_))), "{shares:?}");
    };
    is_wrong(&good()[1..]);
    is_wrong(&good()[..2]);
    let mut times = good();
    times[1].group = Some(2);
    is_wrong(&times);
    times[1] = timed(Some(0), &[("add", 0)], 0);
    is_wrong(&times);
    // Something is missing.
    times[1].time = Ok(Time {
        cycles: 5,
        ..time(&[("add", 1)], 3)
    });
    is_wrong(&times);

    let without = List {
        groups: vec![],
        ..two_groups()
    };
    let shares = Shares::of(&without, &good()[3..]);
    assert_eq!(shares, Err(NoShares::NoGroups));
}
