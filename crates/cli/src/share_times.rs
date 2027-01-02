//! How long the shares of the rules take with a real compiler, and what they do to proofs that
//! run beside them. Prints no number of a single program, and no name of one that works.
use std::{
    fs,
    path::Path,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
    time::{Duration, Instant},
};

use anyhow::{Error, Result};
use cli::with_model;
use harness::{Compiler, Trials, built_with};
use model::TargetModel;
use programs::measure::{Finished, Measure, Shares};
use prover::{Answer, STACK_POINTER_LIMIT, decide_each};
use rules::{Rule, RuleSet};

use super::{
    compare::{build_name, take_folder},
    optimization::{ROOT, VISIBLE, programs_of, visible_programs},
};

/// The rules with which a run on RV32IM has started.
const START: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../rules/rv32im/stage4-rv32im/rv32im.rules"
);

/// That of the real runs.
const PROOF_LIMIT: Duration = Duration::from_secs(60);

/// Of the 4 threads of a run with 4 agents, one measures.
const PROVERS: usize = 3;

/// Proves each rule on this many threads. Gives the time of each, and whether it has an answer.
fn proved(model: &TargetModel, rules: &[&Rule], threads: usize) -> Vec<(Duration, bool)> {
    let next = AtomicUsize::new(0);
    let results = std::sync::Mutex::new(vec![]);
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                while let index = next.fetch_add(1, Ordering::Relaxed)
                    && let Some(rule) = rules.get(index)
                {
                    let start = Instant::now();
                    let answer = decide_each(model, rule, None, PROOF_LIMIT).unwrap().answer;
                    let has_answer = !matches!(answer, Answer::Unknown(_));
                    let result = (index, (start.elapsed(), has_answer));
                    results.lock().unwrap().push(result);
                }
            });
        }
    });
    let mut results = results.into_inner().unwrap();
    results.sort_by_key(|(index, _)| *index);
    results.into_iter().map(|(_, result)| result).collect()
}

fn show(what: &str, results: &[(Duration, bool)]) {
    let times: Vec<_> = results.iter().map(|(time, _)| time.as_secs_f64()).collect();
    let lost = results.iter().filter(|(_, has_answer)| !has_answer).count();
    let longest = times.iter().copied().fold(0.0, f64::max);
    println!(
        "{what}: {} proofs, {:.1} s together, the longest {longest:.1} s, {lost} without an answer",
        times.len(),
        times.iter().sum::<f64>()
    );
}

/// It measures the time, so it runs on this computer and not on the server.
#[test]
#[ignore = "a measurement that builds LLVM: cargo test -p cli --bin vb -- --ignored --nocapture times_of_the_shares"]
fn times_of_the_shares() {
    let measured = with_model("rv32im", |model, machine_number| {
        let fail = Error::msg::<String>;
        let mut set = RuleSet::parse(model, &fs::read_to_string(START)?).map_err(fail)?;
        prover::mark_all(model, &mut set, STACK_POINTER_LIMIT).map_err(fail)?;

        let folder = Path::new(ROOT).join("target/share-times");
        let (folder, _lock) = take_folder(&folder, &["compiler", "files"])?;
        let visible = visible_programs(Path::new(VISIBLE)).map_err(fail)?;
        let own = programs::programs().map_err(fail)?;
        let (list, _) = programs_of(model, &visible, &own, &folder.join("files")).map_err(fail)?;
        let build = build_name("rv32im", "shares")?;
        let compiler = Compiler::of_run(&folder, &build, machine_number).map_err(fail)?;
        let abi = compiler.abi(model);
        let trials = Trials::new(model, folder.join("compiler"), compiler, true);

        let start = Instant::now();
        let side = built_with(&trials, (&set, 0), &mut vec![]).map_err(fail)?;
        println!("LLVM and the library functions: {:.1?}", start.elapsed());
        let measure = Measure::new(model.machine, &abi).map_err(fail)?;
        let measure = measure.with_syntax(&model.syntax);
        // As `Measurer::shares`, with the times of its parts.
        let shares = |is_shown: bool| -> Result<Duration> {
            let start = Instant::now();
            let sides = trials.for_shares(&side, || false).map_err(fail)?;
            let sides = sides.expect("nobody stops it");
            let library = start.elapsed();
            let (normal, marked) = (&sides.normal, &sides.marked);
            let timed = measure.times(&list, normal, marked, &Finished::default(), || false);
            let timed = timed.map_err(fail)?.expect("nobody stops it");
            let all = start.elapsed();
            let shares = Shares::of(&list, &timed).map_err(|none| fail(format!("{none:?}")))?;
            if !is_shown {
                return Ok(all);
            }
            println!(
                "library functions {library:.1?}, programs {:.1?}",
                all - library
            );

            for time in timed.iter().flat_map(|timed| &timed.time) {
                let of_rules: u64 = time.rules().values().sum();
                assert_eq!(of_rules + time.unmarked, time.cycles);
            }
            let names = shares.rules.keys().chain(shares.rewrites.keys());
            let is_rule = |name: &String| set.rules.iter().any(|rule| rule.name == *name);
            let others: Vec<_> = names.filter(|name| !is_rule(name)).collect();
            assert!(others.is_empty(), "no accepted rules: {others:?}");
            let of_rules: f64 = shares.rules.values().map(|share| share.of_cycles).sum();
            let (no_rule, purpose) = (shares.no_rule.of_cycles, shares.with_purpose.of_cycles);
            println!(
                "{} programs in {} groups; {} rules have {:.2}%, no rule {:.2}%, copies and \
                 spills {:.2}%",
                timed.len(),
                shares.groups,
                shares.rules.len(),
                of_rules * 100.0,
                no_rule * 100.0,
                purpose * 100.0
            );
            assert!((of_rules + no_rule - 1.0).abs() < 1e-9);
            Ok(all)
        };
        for _ in 0..2 {
            println!("the shares: {:.1?}", shares(true)?);
        }

        // The 20 that need the most time.
        let all: Vec<_> = set.rules.iter().collect();
        let times = proved(model, &all, PROVERS);
        show("all rules", &times);
        let mut slowest: Vec<_> = all.iter().zip(&times).collect();
        slowest.sort_by_key(|(_, (time, _))| std::cmp::Reverse(*time));
        let slowest: Vec<_> = slowest.iter().take(20).map(|(rule, _)| **rule).collect();
        for _ in 0..2 {
            show("alone", &proved(model, &slowest, PROVERS));
            let has_ended = AtomicBool::new(false);
            let beside = std::thread::scope(|scope| {
                let measuring = scope.spawn(|| {
                    while !has_ended.load(Ordering::Relaxed) {
                        println!("the shares beside proofs: {:.1?}", shares(false)?);
                    }
                    Ok::<_, Error>(())
                });
                let results = proved(model, &slowest, PROVERS);
                has_ended.store(true, Ordering::Relaxed);
                measuring.join().unwrap().map(|()| results)
            })?;
            show("beside the shares", &beside);
        }
        drop(side);
        let (failed, removed) = trials.remove_build();
        assert_eq!(failed, [""; 0]);
        removed.map_err(fail)
    });
    measured.unwrap();
}
