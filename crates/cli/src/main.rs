//! `vb list` prints the names of the public ISAs.
//! `vb model <isa>` prints what the generators know about a target.
//! `vb check-rules <isa> <file>` tests hand-written rules on random inputs.
//! `vb find-operations <isa> [--seconds <limit>]` compares every instruction with every
//! operation, and prints the matches as proved rules. The limit is for one proof.
//! `vb work-list <isa> <file> [--seconds <limit>] [--json]` prints what the rules
//! cover and what they do not. With a limit, it first does the same search.
//! `vb prove <isa> <file> --seconds <limit>` decides for each rule whether it is
//! correct for all inputs. The limit is for the solver and one rule. After bits have
//! used it up, whole numbers get it again, so a rule can take twice as long.
//! `vb prompt <isa> <entry>...` prints everything that an agent gets for these entries of
//! the work list at the start of a run.
//! `vb mcp selection <isa> <run> --seconds <limit>` starts a run without agents, and
//! answers the tools for a client. It ends when its input ends.
//! `vb run selection <isa> <run> ...` starts or continues a run with agents, which calls a
//! real LLM. It prints the report. The name of this command is only a proposal.
//! `vb generate <directory> [--rules <directory> --allow-unproved] <isa>...` writes
//! LLVM targets. Only with rules can they compile programs. `--only-required`
//! leaves out rules that programs can do without, to test the work list.
//!
//! `--question-seconds <limit>` works with every command. It bounds each question to
//! the solver about a target or a work list, and has nothing to do with proofs.
use std::{
    fs,
    io::Write,
    path::Path,
    time::{Duration, Instant},
};

use anyhow::{Context, Error, Result, anyhow, bail};
use cli::{
    find_public, targets,
    unseen::{self, Scope},
    with_model_within,
};
use harness::{Run, Settings, default_folder, missing, work_list};
use model::{QUESTION_LIMIT, TargetModel};
use prover::{Answer, Decision, STACK_POINTER_LIMIT};
use rules::{
    RuleSet,
    stack_pointer::is_open,
    test::{Failure, Inputs, test},
    work_list::{Entry, State, WorkList},
};

mod run;
use run::Options;

const USAGE: &str = "usage: vb list\n       \
    vb model <isa>\n       \
    vb check-rules <isa> <file>\n       \
    vb find-operations <isa> [--seconds <limit>]\n       \
    vb work-list <isa> <file> [--seconds <limit>] [--json]\n       \
    vb prove <isa> <file> --seconds <limit>\n       \
    vb prompt <isa> <entry>...\n       \
    vb mcp selection <isa> <run> --seconds <limit>\n       \
    vb generate <directory> [--rules <directory> --allow-unproved [--only-required]] <isa>...\n\
    all of them, and the next one, also with --question-seconds <limit>";

pub fn main() -> std::process::ExitCode {
    unseen::run(unseen::TARGETS, dispatch)
}

pub fn dispatch(scope: &Scope<'_>, arguments: &[&str]) -> Result<()> {
    let mut arguments = arguments.to_vec();
    let mut question_limit = QUESTION_LIMIT;
    if let Some(index) = arguments.iter().position(|a| *a == "--question-seconds") {
        let end = arguments.len().min(index + 2);
        let limit = arguments.drain(index..end).nth(1);
        question_limit = seconds(limit.unwrap_or_default())?;
    }
    // Only these read-only forms can open an unseen target. Keep new commands
    // in the public dispatcher until their file and output effects are checked.
    match arguments[..] {
        ["model", isa] => scope.with_model(isa, question_limit, |model, _| {
            write!(std::io::stdout(), "{model}")?;
            Ok(())
        }),
        ["check-rules", isa, file] => scope.with_model(isa, question_limit, |model, _| {
            check_rules(model, &scope.read(file)?).map_err(|error| anyhow!("{file}: {error}"))
        }),
        ["work-list", isa, file] => print_work_list(scope, isa, file, question_limit, None, false),
        ["work-list", isa, file, "--json"] => {
            print_work_list(scope, isa, file, question_limit, None, true)
        }
        ["prove", isa, file, "--seconds", limit] => {
            let limit = seconds(limit)?;
            scope.with_model(isa, question_limit, |model, _| {
                prove(model, &scope.read(file)?, limit).map_err(|error| anyhow!("{file}: {error}"))
            })
        }
        _ => {
            scope
                .require_public_arguments()
                .context("this command has no protected output workflow")?;
            dispatch_public(scope, &arguments, question_limit)
        }
    }
}

fn dispatch_public(scope: &Scope<'_>, arguments: &[&str], question_limit: Duration) -> Result<()> {
    match arguments {
        // The script checks all of its arguments before constructing paths.
        ["public-target", isa, ..] => {
            find_public(isa)?;
            Ok(())
        }
        ["list"] => {
            for (machine, _) in targets() {
                writeln!(std::io::stdout(), "{}", machine.name)?;
            }
            Ok(())
        }
        ["find-operations", isa, options @ ..] => {
            let limit = match options {
                [] => search::LIMIT,
                ["--seconds", limit] => seconds(limit)?,
                _ => bail!("{}", usage()),
            };
            with_model_within(isa, question_limit, |model, _| {
                let found =
                    search::find(model, limit).map_err(|error| anyhow!("{isa}: {error}"))?;
                write!(std::io::stdout(), "{found}")?;
                Ok(())
            })
        }
        ["work-list", isa, file, "--seconds", limit] => {
            let limit = Some(seconds(limit)?);
            print_work_list(scope, isa, file, question_limit, limit, false)
        }
        ["work-list", isa, file, "--seconds", limit, "--json"] => {
            let limit = Some(seconds(limit)?);
            print_work_list(scope, isa, file, question_limit, limit, true)
        }
        ["prompt", isa, entries @ ..] if !entries.is_empty() => {
            with_model_within(isa, question_limit, |model, _| {
                let list = RuleSet::parse(model, "").and_then(|rules| work_list(model, &rules));
                let list = list.map_err(Error::msg)?;
                let entries: Vec<_> = entries.iter().map(|&entry| entry.to_owned()).collect();
                let prompt =
                    server::prompt_for(model, &list, &entries, None).map_err(Error::msg)?;
                write!(std::io::stdout(), "{prompt}")?;
                Ok(())
            })
        }
        [run::COMMAND, "selection", isa, name, options @ ..] => {
            // Before the model, which takes a while, and before anything starts.
            let options =
                Options::parse(options).map_err(|error| anyhow!("{error}\n{}", usage()))?;
            with_model_within(isa, question_limit, |model, _| {
                let report = options.run(model, name).map_err(Error::msg)?;
                write!(std::io::stdout(), "{report}")?;
                Ok(())
            })
        }
        ["mcp", "selection", isa, run, "--seconds", limit] => {
            let limit = seconds(limit)?;
            with_model_within(isa, question_limit, |model, _| {
                serve(model, run, limit).map_err(Error::msg)
            })
        }
        [
            "generate",
            directory,
            "--rules",
            rules,
            "--allow-unproved",
            "--only-required",
            isas @ ..,
        ] if are_names(isas) => {
            generate(scope, directory, Some((rules, true)), isas, question_limit)
        }
        [
            "generate",
            directory,
            "--rules",
            rules,
            "--allow-unproved",
            isas @ ..,
        ] if are_names(isas) => {
            generate(scope, directory, Some((rules, false)), isas, question_limit)
        }
        ["generate", _, "--rules", _, isas @ ..] if are_names(isas) => {
            bail!("nothing has proved these rules, so using them needs --allow-unproved")
        }
        ["generate", directory, isas @ ..] if are_names(isas) => {
            generate(scope, directory, None, isas, question_limit)
        }
        _ => bail!("{}", usage()),
    }
}

fn usage() -> String {
    format!("{USAGE}\n{}", run::usage())
}

fn seconds(limit: &str) -> Result<Duration> {
    let limit = limit.parse().context("the limit must be whole seconds")?;
    Ok(Duration::from_secs(limit))
}

/// Whether there is at least one argument and none is an option.
fn are_names(arguments: &[&str]) -> bool {
    !arguments.is_empty() && arguments.iter().all(|a| !a.starts_with('-'))
}

/// Searches for single instructions first if there is a limit for each proof.
fn print_work_list(
    scope: &Scope<'_>,
    isa: &str,
    file: &str,
    question_limit: Duration,
    limit: Option<Duration>,
    is_json: bool,
) -> Result<()> {
    scope.with_model(isa, question_limit, |model, _| {
        let text = scope.read(file)?;
        let list = RuleSet::parse(model, &text).and_then(|mut rules| {
            prover::mark(model, &mut rules, STACK_POINTER_LIMIT)?;
            work_list(model, &rules)
        });
        let mut list = list.map_err(|error| anyhow!("{file}: {error}"))?;
        if let Some(limit) = limit {
            let found = search::find(model, limit);
            let added = found.and_then(|found| found.add_to(model, &mut list));
            added.map_err(|error| anyhow!("{isa}: {error}"))?;
        }
        let text = match is_json {
            true => serde_json::to_string_pretty(&list)? + "\n",
            false => list.to_string(),
        };
        std::io::stdout().write_all(text.as_bytes())?;
        Ok(())
    })
}

/// Answers the tools of a new run until the input ends. One agent has all entries.
fn serve(model: &TargetModel, name: &str, limit: Duration) -> Result<(), String> {
    const AGENT: &str = "client";
    let folder = default_folder()?;
    let run = Run::start(model, &folder, name, Settings::new(limit))?;
    let list = run.work_list()?;
    let entries: Vec<_> = list.entries.iter().map(|e| e.name.clone()).collect();
    run.assign(AGENT, &entries)?;
    // It has the key, so it is deleted at the end.
    let file = folder.join(name).join("client.json");
    let served = server::serve(&run, |server| {
        server.register(AGENT)?;
        server.write_configuration(AGENT, &file)?;
        println!("{}", file.display());
        let ended = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
        ended.map(|_| ()).map_err(|error| error.to_string())
    });
    let _ = fs::remove_file(&file);
    served?
}

/// Writes the targets of ISAs. The rules are a directory, and whether to use only
/// those for required entries.
fn generate(
    scope: &Scope<'_>,
    directory: &str,
    rules: Option<(&str, bool)>,
    isas: &[&str],
    question_limit: Duration,
) -> Result<()> {
    for isa in isas {
        with_model_within(isa, question_limit, |model, machine_number| {
            let rules = rules.map(|(directory, only_required)| {
                read_rules(scope, model, directory, isa, only_required)
            });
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
    scope: &Scope<'_>,
    model: &TargetModel,
    directory: &str,
    isa: &str,
    only_required: bool,
) -> Result<RuleSet> {
    let path = Path::new(directory).join(format!("{isa}.rules"));
    let file = path.display().to_string();
    let explain = |error| anyhow!("{file}: {error}");
    let mut rules = RuleSet::parse(model, &scope.read(&file)?).map_err(explain)?;
    prover::mark(model, &mut rules, STACK_POINTER_LIMIT).map_err(explain)?;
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
    let list = work_list(model, &set)?;
    problems.extend(list.refused.clone());
    problems.extend(missing(&list));
    for warning in &list.warnings {
        eprintln!("{warning}");
    }
    for (inputs, name) in &passed {
        for notice in &inputs.notices {
            println!("Notice, no error: {name}: {notice}");
        }
    }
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

/// What random inputs could not show, one line for each. The solver may know that a rule
/// is right that they hardly tested.
fn not_shown(tested: &Result<Inputs, Failure>) -> String {
    let mut lines = String::new();
    if let Err(failure) = tested
        && !matches!(failure, Failure::Example(_))
    {
        lines += &format!("\n  random inputs: {failure}");
    }
    let inputs = tested.as_ref().map_or_else(Failure::inputs, Some);
    for notice in inputs.iter().flat_map(|inputs| &inputs.notices) {
        lines += &format!("\n  random inputs, no error: {notice}");
    }
    lines
}

/// Prints an answer for every rule. It is an error if one is not proved.
fn prove(model: &TargetModel, text: &str, limit: Duration) -> Result<(), String> {
    let set = RuleSet::parse(model, text)?;
    let mut counts = [0; 5];
    let mut undecided = 0;
    for rule in &set.rules {
        let start = Instant::now();
        let answer = prover::decide(model, rule, None, limit);
        let untested = answer.as_ref().ok();
        let untested = untested.map_or_else(String::new, |decision| not_shown(&decision.tested));
        let stack_pointer = answer.as_ref().ok();
        let stack_pointer = stack_pointer.and_then(|decision| decision.stack_pointer.as_ref());
        let stack_pointer = match stack_pointer {
            None => String::new(),
            Some((Answer::Proved, times)) => {
                format!("\n  its result may be in the stack pointer, proved{times}")
            }
            Some((Answer::Wrong(reason) | Answer::Unsupported(reason), times)) => {
                format!("\n  its result is never put in the stack pointer{times}: {reason}")
            }
            Some((Answer::Unknown(reason), times)) => {
                undecided += 1;
                format!(
                    "\n  not known{times} whether its result may be in the stack pointer: {reason}"
                )
            }
        };
        let (kind, answer) = match answer {
            Ok(Decision { answer, times, .. }) => match answer {
                Answer::Proved => (0, format!("proved{times}")),
                Answer::Wrong(example) => (1, format!("wrong{times}: {example}")),
                Answer::Unknown(reason) => (2, format!("unknown{times}: {reason}")),
                Answer::Unsupported(reason) => (3, format!("unsupported: {reason}")),
            },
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

#[cfg(test)]
mod tests {
    use rules::test::{Notice, Part};

    use super::*;

    #[test]
    fn says_what_random_inputs_did_not_show() {
        let late = |part| Notice::NotFinished {
            part,
            passed: 3,
            skipped: 4,
        };
        let only_near = Notice::OnlyNearItsNumbers {
            near: 1000,
            others: 2,
            skipped: 9000,
        };
        let inputs = |notices| Inputs {
            notices,
            ..Default::default()
        };
        assert_eq!(not_shown(&Ok(inputs(vec![]))), "");
        assert_eq!(not_shown(&Err(Failure::Example("wrong".into()))), "");
        assert_eq!(
            not_shown(&Ok(inputs(vec![late(Part::Others), only_near]))),
            "\n  random inputs, no error: the test with other inputs was not finished in time: \
             3 passed, 4 skipped\
             \n  random inputs, no error: it passed only near its own numbers: 1000 inputs \
             passed there, and with other inputs, 2 passed and 9000 were skipped"
        );
        assert_eq!(
            not_shown(&Err(Failure::Timeout(inputs(vec![late(
                Part::NearItsNumbers
            )])))),
            "\n  random inputs: the random tests took too long: 0 passed, 0 skipped\
             \n  random inputs, no error: the test near its own numbers was not finished in \
             time: 3 passed, 4 skipped"
        );
    }
}
