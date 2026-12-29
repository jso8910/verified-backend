//! `vb list` prints the names of the known ISAs.
//! `vb model <isa>` prints what the generators know about a target.
//! `vb check-rules <isa> <file>` tests hand-written rules on random inputs.
//! `vb prove <isa> <file> --seconds <limit>` decides for each rule whether it is
//! correct for all inputs. The limit is for one rule.
//! `vb generate <directory> [--rules <directory> --allow-unproved] <isa>...` writes
//! LLVM targets. Only with rules can they compile programs.
use std::{
    fs,
    io::Write,
    path::Path,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail};
use cli::{targets, with_model};
use model::TargetModel;
use prover::{Answer, Decision};
use rules::{
    RuleSet,
    stack_pointer::is_open,
    test::{Failure, test},
};

const USAGE: &str = "usage: vb list\n       \
    vb model <isa>\n       \
    vb check-rules <isa> <file>\n       \
    vb prove <isa> <file> --seconds <limit>\n       \
    vb generate <directory> [--rules <directory> --allow-unproved] <isa>...";

/// For each rule, to find out whether its result may be in the stack pointer.
const STACK_POINTER_LIMIT: Duration = Duration::from_secs(60);

fn main() -> Result<()> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match arguments[..] {
        ["list"] => {
            for (machine, _) in targets() {
                writeln!(std::io::stdout(), "{}", machine.name)?;
            }
            Ok(())
        }
        ["model", isa] => with_model(isa, |model, _| {
            write!(std::io::stdout(), "{model}")?;
            Ok(())
        }),
        ["check-rules", isa, file] => with_model(isa, |model, _| {
            let text = fs::read_to_string(file).with_context(|| format!("cannot read {file}"))?;
            check_rules(model, &text).map_err(|error| anyhow!("{file}: {error}"))
        }),
        ["prove", isa, file, "--seconds", limit] => {
            let limit = limit.parse().context("the limit must be whole seconds")?;
            with_model(isa, |model, _| {
                let text =
                    fs::read_to_string(file).with_context(|| format!("cannot read {file}"))?;
                prove(model, &text, Duration::from_secs(limit))
                    .map_err(|error| anyhow!("{file}: {error}"))
            })
        }
        [
            "generate",
            directory,
            "--rules",
            rules,
            "--allow-unproved",
            ref isas @ ..,
        ] if are_names(isas) => generate(directory, Some(rules), isas),
        ["generate", _, "--rules", _, ref isas @ ..] if are_names(isas) => {
            bail!("nothing has proved these rules, so using them needs --allow-unproved")
        }
        ["generate", directory, ref isas @ ..] if are_names(isas) => {
            generate(directory, None, isas)
        }
        _ => bail!("{USAGE}"),
    }
}

/// Whether there is at least one argument and none is an option.
fn are_names(arguments: &[&str]) -> bool {
    !arguments.is_empty() && arguments.iter().all(|a| !a.starts_with('-'))
}

fn generate(directory: &str, rules: Option<&str>, isas: &[&str]) -> Result<()> {
    for isa in isas {
        with_model(isa, |model, machine_number| {
            let rules = rules.map(|directory| read_rules(model, directory, isa));
            let files = emit::emit(model, machine_number, rules.transpose()?.as_ref());
            let files = files.map_err(|error| anyhow!("{isa}: {error}"))?;
            let directory = Path::new(directory).join(&model.names.id);
            emit::write(&directory, &files)
                .with_context(|| format!("cannot write {}", directory.display()))
        })?;
    }
    Ok(())
}

/// Reads an ISA's rules, which must cover every operation.
fn read_rules(model: &TargetModel, directory: &str, isa: &str) -> Result<RuleSet> {
    let path = Path::new(directory).join(format!("{isa}.rules"));
    let file = path.display();
    let text = fs::read_to_string(&path).with_context(|| format!("cannot read {file}"))?;
    let mut rules = RuleSet::parse(model, &text).map_err(|error| anyhow!("{file}: {error}"))?;
    let marked = prover::mark(model, &mut rules, STACK_POINTER_LIMIT);
    marked.map_err(|error| anyhow!("{file}: {error}"))?;
    let missing = rules.missing(model);
    let missing = missing.map_err(|error| anyhow!("{file}: {error}"))?;
    match missing.is_empty() {
        true => Ok(rules),
        false => bail!("{file}: no rule covers {}", missing.join(", ")),
    }
}

/// Tests every rule on random inputs, and lists what the rules do not cover. Also
/// names the rule that skipped the most inputs, so that nobody mistakes a rule that
/// was hardly tested for one that passed easily.
fn check_rules(model: &TargetModel, text: &str) -> Result<(), String> {
    let mut set = RuleSet::parse(model, text)?;
    let open = set.rules.iter().map(|rule| is_open(model, rule));
    let open: Vec<_> = open.collect::<Result<_, _>>()?;
    prover::mark(model, &mut set, STACK_POINTER_LIMIT)?;
    let mut problems = vec![];
    let mut passed = vec![];
    for rule in &set.rules {
        match test(model, rule, 1000) {
            Ok(inputs) => passed.push((inputs, &rule.name)),
            Err(failure) => problems.push(format!("{}: {failure}", rule.name)),
        }
    }
    problems.extend(emit::check_rules(model, &set).err());
    let missing = set.missing(model)?;
    problems.extend(missing.iter().map(|need| format!("no rule covers {need}")));
    if !problems.is_empty() {
        return Err(problems.join("\n"));
    }
    println!(
        "{} rules passed random tests. None is proved.",
        set.rules.len()
    );
    if let Some((inputs, name)) = passed.iter().max_by_key(|(inputs, _)| inputs.skipped()) {
        println!("Most inputs skipped: {name}, {inputs}");
    }
    let marked = set.rules.iter().zip(open);
    let never = marked.filter(|(rule, is_open)| *is_open && rule.moves_sp == Some(false));
    let never: Vec<_> = never.map(|(rule, _)| &*rule.name).collect();
    if !never.is_empty() {
        println!(
            "The compiler never puts these results in the stack pointer: {}",
            never.join(", ")
        );
    }
    Ok(())
}

/// Prints an answer for every rule. It is an error if one is not proved.
fn prove(model: &TargetModel, text: &str, limit: Duration) -> Result<(), String> {
    let set = RuleSet::parse(model, text)?;
    let mut counts = [0; 5];
    let mut undecided = 0;
    for rule in &set.rules {
        let start = Instant::now();
        let answer = prover::decide(model, rule, limit);
        // The solver may know that a rule is right that random inputs hardly tested.
        let untested = match &answer {
            Ok(Decision {
                tested: Err(failure),
                ..
            }) if !matches!(failure, Failure::Example(_)) => {
                format!("\n  random inputs: {failure}")
            }
            _ => String::new(),
        };
        let stack_pointer = answer.as_ref().ok();
        let stack_pointer = stack_pointer.and_then(|decision| decision.stack_pointer.as_ref());
        let stack_pointer = match stack_pointer {
            None => String::new(),
            Some(Answer::Proved) => "\n  its result may be in the stack pointer".into(),
            Some(Answer::Wrong(reason) | Answer::Unsupported(reason)) => {
                format!("\n  its result is never put in the stack pointer: {reason}")
            }
            Some(Answer::Unknown(reason)) => {
                undecided += 1;
                format!("\n  not known whether its result may be in the stack pointer: {reason}")
            }
        };
        let (kind, answer) = match answer.map(|decision| decision.answer) {
            Ok(Answer::Proved) => (0, "proved".into()),
            Ok(Answer::Wrong(example)) => (1, format!("wrong: {example}")),
            Ok(Answer::Unknown(reason)) => (2, format!("unknown: {reason}")),
            Ok(Answer::Unsupported(reason)) => (3, format!("unsupported: {reason}")),
            Err(error) => (4, format!("error: {error}")),
        };
        counts[kind] += 1;
        let time = start.elapsed().as_secs_f64();
        println!(
            "{} ({time:.2} s): {answer}{untested}{stack_pointer}",
            rule.name
        );
    }
    let [proved, wrong, unknown, unsupported, errors] = counts;
    let summary = format!(
        "{proved} proved, {wrong} wrong, {unknown} unknown, {unsupported} unsupported, \
         {errors} errors, with a limit of {limit:?} for the solver and each rule"
    );
    if undecided > 0 {
        // `vb generate` would stop at these rules.
        return Err(format!(
            "{summary}. For {undecided} of them, it is not known whether the result may be in the \
             stack pointer"
        ));
    }
    if proved < set.rules.len() {
        return Err(summary);
    }
    println!("{summary}");
    Ok(())
}
