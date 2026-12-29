//! `vb list` prints the names of the known ISAs.
//! `vb model <isa>` prints what the generators know about a target.
//! `vb check-rules <isa> <file>` tests hand-written rules on random inputs.
//! `vb work-list <isa> <file> [--json]` prints what the rules cover and what they do
//! not.
//! `vb generate <directory> [--rules <directory> --allow-unproved] <isa>...` writes
//! LLVM targets. Only with rules can they compile programs. `--only-required`
//! leaves out rules that programs can do without, to test the work list.
use std::{fs, io::Write, path::Path};

use anyhow::{Context, Result, anyhow, bail};
use cli::{targets, with_model};
use model::TargetModel;
use rules::{
    RuleSet,
    work_list::{Entry, State, WorkList},
};

const USAGE: &str = "usage: vb list\n       \
    vb model <isa>\n       \
    vb check-rules <isa> <file>\n       \
    vb work-list <isa> <file> [--json]\n       \
    vb generate <directory> [--rules <directory> --allow-unproved [--only-required]] <isa>...";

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
            check_rules(model, &read(file)?).map_err(|error| anyhow!("{file}: {error}"))
        }),
        ["work-list", isa, file] => print_work_list(isa, file, |list| Ok(list.to_string())),
        ["work-list", isa, file, "--json"] => print_work_list(isa, file, |list| {
            Ok(serde_json::to_string_pretty(list)? + "\n")
        }),
        [
            "generate",
            directory,
            "--rules",
            rules,
            "--allow-unproved",
            "--only-required",
            ref isas @ ..,
        ] if are_names(isas) => generate(directory, Some((rules, true)), isas),
        [
            "generate",
            directory,
            "--rules",
            rules,
            "--allow-unproved",
            ref isas @ ..,
        ] if are_names(isas) => generate(directory, Some((rules, false)), isas),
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

fn read(file: &str) -> Result<String> {
    fs::read_to_string(file).with_context(|| format!("cannot read {file}"))
}

fn print_work_list(
    isa: &str,
    file: &str,
    print: impl Fn(&WorkList) -> Result<String>,
) -> Result<()> {
    with_model(isa, |model, _| {
        let text = read(file)?;
        let list = RuleSet::parse(model, &text).and_then(|rules| WorkList::new(model, &rules));
        let list = list.map_err(|error| anyhow!("{file}: {error}"))?;
        std::io::stdout().write_all(print(&list)?.as_bytes())?;
        Ok(())
    })
}

/// Writes the targets of ISAs. The rules are a directory, and whether to use only
/// those for required entries.
fn generate(directory: &str, rules: Option<(&str, bool)>, isas: &[&str]) -> Result<()> {
    for isa in isas {
        with_model(isa, |model, machine_number| {
            let rules = rules
                .map(|(directory, only_required)| read_rules(model, directory, isa, only_required));
            let files = emit::emit(model, machine_number, rules.transpose()?.as_ref());
            let files = files.map_err(|error| anyhow!("{isa}: {error}"))?;
            let directory = Path::new(directory).join(&model.names.id);
            emit::write(&directory, &files)
                .with_context(|| format!("cannot write {}", directory.display()))
        })?;
    }
    Ok(())
}

/// Reads an ISA's rules, which must cover every required entry of its work list.
fn read_rules(
    model: &TargetModel,
    directory: &str,
    isa: &str,
    only_required: bool,
) -> Result<RuleSet> {
    let path = Path::new(directory).join(format!("{isa}.rules"));
    let file = path.display().to_string();
    let explain = |error| anyhow!("{file}: {error}");
    let mut rules = RuleSet::parse(model, &read(&file)?).map_err(explain)?;
    let mut list = WorkList::new(model, &rules).map_err(explain)?;
    let missing = missing(&list);
    if !missing.is_empty() {
        bail!("{file}: {}", missing.join("\n"));
    }
    if only_required {
        rules = rules.only_required(model).map_err(explain)?;
        list = WorkList::new(model, &rules).map_err(explain)?;
    }
    let is_open = |entry: &&Entry| entry.state == State::Open;
    let open = list.entries.iter().filter(is_open);
    let open: Vec<_> = open.map(|entry| &*entry.name).collect();
    if !open.is_empty() {
        eprintln!(
            "{isa}: no rule covers these, which is allowed: {}",
            open.join(", ")
        );
    }
    for warning in &list.warnings {
        eprintln!("{isa}: {warning}");
    }
    Ok(rules)
}

/// What the compiler would fail for.
fn missing(list: &WorkList) -> Vec<String> {
    let missing = list.errors().map(|entry| {
        let problem = entry.problem.iter().map(|problem| format!(": {problem}"));
        format!(
            "no rule covers {}{}",
            entry.name,
            problem.collect::<String>()
        )
    });
    missing.collect()
}

/// Tests every rule on random inputs, and lists what the rules do not cover.
fn check_rules(model: &TargetModel, text: &str) -> Result<(), String> {
    let set = RuleSet::parse(model, text)?;
    let mut problems = vec![];
    for rule in &set.rules {
        let result = rules::test::test(model, rule, 1000);
        problems.extend(result.err().map(|error| format!("{}: {error}", rule.name)));
    }
    let list = WorkList::new(model, &set)?;
    problems.extend(missing(&list));
    for warning in &list.warnings {
        eprintln!("{warning}");
    }
    match problems.is_empty() {
        true => println!(
            "{} rules passed random tests. None is proved.",
            set.rules.len()
        ),
        false => return Err(problems.join("\n")),
    }
    Ok(())
}
