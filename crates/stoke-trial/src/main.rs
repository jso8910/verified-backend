//! A trial of a stochastic search, for docs/decisions.md, "The search inside a run". It
//! is no part of the tool.
//!
//! `stoke-trial ISA [--entry TEXT]... [--slots N,N] [--seconds S] [--after S] [--seeds N,N]
//! [--threads N] [--cheaper FILE] [--start FILE]`
//!
//! - An entry is a pattern as in a rule, such as `(abs $a)`.
//! - `--cheaper` starts from each rule of a file that has three or more instructions.
//! - `--start` has rules, also wrong ones, to start the entries with the same pattern from.
//!
//! Prints one line of JSON for each entry and seed.
mod machine;
mod walk;

use std::{
    collections::HashMap,
    fs,
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail};
use isa_spec::isa_specification::DecodeIndex;
use model::TargetModel;
use rules::{Action, Rule, RuleSet, Step};
use search::pattern::{CONSTANTS, REGISTERS};
use serde_json::json;

use machine::{Machine, names};
use walk::{Settings, Walk};

struct Job {
    name: String,
    /// Only its pattern and condition count, unless `is_right`.
    rule: Rule,
    is_right: bool,
    starts: Vec<Vec<Step>>,
    seed: u64,
}

fn main() -> Result<()> {
    let mut arguments = std::env::args().skip(1);
    let isa = arguments.next().context("which ISA?")?;
    let mut options: HashMap<String, Vec<String>> = HashMap::new();
    while let Some(name) = arguments.next() {
        let value = arguments.next().context("an option without a value")?;
        options.entry(name).or_default().push(value);
    }
    let last = |name: &str, default: &str| {
        let value = options.get(name).and_then(|all| all.last());
        value.cloned().unwrap_or(default.into())
    };
    let list = |name: &str, default: &str| -> Result<Vec<u64>> {
        last(name, default)
            .split(',')
            .map(|n| Ok(n.parse()?))
            .collect()
    };
    let seconds = |name: &str, default: &str| {
        Ok::<_, anyhow::Error>(Duration::from_secs(list(name, default)?[0]))
    };
    let threads = list("--threads", "4")?[0] as usize;
    let slots: Vec<usize> = list("--slots", "3,4,5,6,8")?
        .into_iter()
        .map(|n| n as usize)
        .collect();
    let (limit, after) = (seconds("--seconds", "60")?, seconds("--after", "20")?);
    let proof_limit = seconds("--proof", "20")?;
    let seeds = list("--seeds", "1,2,3")?;

    cli::with_model(&isa, |model, _| {
        let parse = |text: &str| RuleSet::parse(model, text).map_err(|error| anyhow!(error));
        let read = |name: &str| -> Result<Vec<Rule>> {
            let mut all = vec![];
            for path in options.get(name).into_iter().flatten() {
                all.extend(parse(&fs::read_to_string(path)?)?.rules);
            }
            Ok(all)
        };
        let (starts, cheaper) = (read("--start")?, read("--cheaper")?);
        let written = fs::read_to_string(format!("tests/unproved-rules/{isa}.rules"))?;
        let written = parse(&written)?.rules;
        let mut jobs = vec![];
        for seed in seeds {
            for entry in options.get("--entry").into_iter().flatten() {
                // A rule needs an action. This one is never used.
                let rule = parse(&format!("rewrite entry\n  {entry}\n  $a\n"))?
                    .rules
                    .remove(0);
                let same = starts.iter().filter(|start| start.pattern == rule.pattern);
                let starts = same.map(|start| start.steps().to_vec()).collect();
                jobs.push(Job {
                    name: entry.clone(),
                    rule,
                    is_right: false,
                    starts,
                    seed,
                });
            }
            for rule in cheaper.iter().filter(|rule| rule.steps().len() >= 3) {
                let starts = vec![rule.steps().to_vec()];
                jobs.push(Job {
                    name: rule.name.clone(),
                    rule: rule.clone(),
                    is_right: true,
                    starts,
                    seed,
                });
            }
        }
        let decoder = model.machine.isa.decode_index();
        let next = AtomicUsize::new(0);
        let failed = Mutex::new(None);
        thread::scope(|scope| {
            for _ in 0..threads {
                scope.spawn(|| {
                    while let Some(job) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let settings = Settings {
                            seed: job.seed,
                            limit,
                            after: if job.is_right { limit } else { after },
                            proof_limit,
                            slots: slots.clone(),
                        };
                        let result = run(model, &decoder, job, &written, &settings);
                        let line = result.unwrap_or_else(|error| {
                            let is_mistake = prover::is_contradiction(&error.to_string());
                            if is_mistake {
                                *failed.lock().expect("no crash") = Some(error.to_string());
                            }
                            json!({"entry": job.name, "seed": job.seed, "error": error.to_string()})
                        });
                        println!("{line}");
                    }
                });
            }
        });
        match failed.into_inner()? {
            Some(error) => bail!("CONTRADICTION: {error}"),
            None => Ok(()),
        }
    })
}

fn run(
    model: &TargetModel,
    decoder: &DecodeIndex,
    job: &Job,
    written: &[Rule],
    settings: &Settings,
) -> Result<serde_json::Value> {
    let begin = Instant::now();
    let text = |error: String| anyhow!(error);
    let (registers, constants, is_simple) = names(&job.rule.pattern);
    let is_known = registers.iter().all(|name| REGISTERS.contains(&&**name))
        && constants.iter().all(|name| CONSTANTS.contains(&&**name));
    if !is_simple || !is_known || job.rule.into.is_some() {
        bail!("the trial cannot calculate this pattern");
    }
    let is_load = job.rule.pattern.text(model).contains("(load");
    let wanted: Vec<_> = job.starts.concat();
    let machine =
        Machine::new(model, is_load, registers.len(), &constants, &wanted).map_err(text)?;
    let starts = job
        .starts
        .iter()
        .map(|steps| machine.program(steps, &registers));
    let (starts, bad): (Vec<_>, Vec<_>) = starts.partition(Result::is_ok);
    let starts: Vec<_> = starts.into_iter().flatten().collect();
    let bad: Vec<_> = bad.into_iter().filter_map(Result::err).collect();
    if job.is_right && starts.is_empty() {
        bail!("cannot start from it: {}", bad.join(", "));
    }
    let skipped = machine.skipped.clone();
    let forms = machine.forms.len();
    let mut walk = Walk::new(machine, &job.rule, registers, decoder).map_err(text)?;
    walk.run(&starts, job.is_right, settings).map_err(text)?;
    let describe = |rule: &Rule| -> Result<serde_json::Value> {
        Ok(json!({
            "cycles": rule.cost_with(model, decoder).map_err(text)?,
            "instructions": rule.steps().len(),
            "bytes": rule.bytes(model),
            "rule": rule.text(model),
        }))
    };
    let same = written.iter().filter(|rule| {
        rule.pattern == job.rule.pattern
            && rule.condition == job.rule.condition
            && matches!(rule.action, Action::Select(_))
    });
    let known = same.map(describe).collect::<Result<Vec<_>>>()?;
    // The first one of a cheaper search is what it started from.
    let found = walk.found.iter().map(|found| {
        let mut value = describe(&found.rule)?;
        value["seconds"] = found.after.as_secs_f64().into();
        Ok(value)
    });
    let counts = &walk.counts;
    Ok(json!({
        "entry": job.name, "seed": job.seed, "starts": starts.len(), "bad_starts": bad,
        "found": found.collect::<Result<Vec<_>>>()?, "written": known,
        "undecided": walk.undecided, "forms": forms, "skipped": skipped,
        "steps": counts.steps, "chains": counts.chains, "questions": counts.questions,
        "unknown": counts.unknown, "refused": counts.refused, "examples": counts.examples,
        "seconds": begin.elapsed().as_secs_f64(),
    }))
}
