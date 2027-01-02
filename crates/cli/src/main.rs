//! `vb list` prints the names of the public ISAs.
//! `vb model <isa>` prints what the generators know about a target.
//! `vb check-rules <isa> <file>` tests hand-written rules on random inputs.
//! `vb find-operations <isa> [--seconds <limit>] [--log]` compares every instruction with
//! every operation, and prints the matches as proved rules. The limit is for one proof.
//! With `--log`, the error output says what the search does while it runs.
//! `vb work-list <isa> <file> [--seconds <limit>] [--json]` prints what the rules
//! cover and what they do not. With a limit, it first does the same search.
//! `vb prove <isa> <file> --seconds <limit> [--again]` decides for each rule whether it
//! is correct for all inputs, and writes the answers into a file beside the rules, which
//! ends in `.proofs`. The limit is for the solver and one rule. After bits have used it
//! up for a `rewrite` or `combine` rule, whole numbers get it again, so that can take
//! twice as long. A proof from that file counts if nothing has changed. With `--again`, all
//! proofs are repeated. For an unseen ISA, it only prints them, and stores nothing.
//! `vb prompt <isa> <entry>...` prints everything that an agent gets for these entries of
//! the work list at the start of a run.
//! `vb prompt optimization <isa> [--without-search] [--with-shares]` prints everything that the
//! agents of the optimization harness get, with an example of an area. The first option is for a
//! run whose first rules do not come from the search. The second one is for an optimization that
//! started with `--with-shares`.
//! `vb mcp selection <isa> <run> --seconds <limit>` starts a run without agents, and
//! answers the tools for a client. It ends when its input ends.
//! `vb run selection <isa> <run> ...` starts or continues a run with agents, which calls a
//! real LLM. It first searches like `vb run search`, except with
//! `--without-search`. It prints the report. The name of this command is only a proposal.
//! `vb run search <isa> <run> [--continue] [--seconds <limit>]` starts or continues a run with
//! only the search, without an LLM. It ends the run, and prints and saves its report. If the
//! search finds very many rules for larger patterns, the run waits until `--larger-rules`
//! says what to do with them.
//! `vb better-rules <run>/<part> <search> [--seconds <limit>]` gives a finished run the better
//! rules of a new `vb run search`, as a later part of the run with this name. It proves all rules
//! again first. Without an LLM. `--search-again <rule>` also replaces a rule that the prover
//! refuses now. Try it on a copy of the run first: a refused rule ends the run for good.
//! `vb breakdown <run> [--hand-written <file>] [--rules <folder>]` prints what a run did, from
//! its log. Fails if the files of the run in this folder, or in `rules`, do not match the log.
//! `vb generate <directory> [--rules <directory>] <isa>...` writes LLVM targets. Only
//! with rules can they compile programs. Each rule must have a valid proof beside the
//! rule file, and come from a run. `--allow-hand-written` and `--allow-unproved` are for
//! tests. `--only-required` leaves out rules that programs can do without, to test the
//! work list. `--for-trials` writes a compiler that loads its rules, to try others without
//! building LLVM again.
//! `vb hidden-half <isa> <once | once-more | --test-folder <directory>> <start>=<directory> <name>=<directory>...`
//! compares the rules of runs with those of the start on the hidden half of the benchmark, and
//! prints only means. **Nobody starts it with `once` without the designer's order.**
//! docs/testing.md explains it.
//! `vb trial-rules <directory> <build> <library> --rules <directory> <isa>` writes the
//! library with the rules for such a compiler: `<directory>` has its target, and `<build>`
//! is where LLVM was built with it. Fails if LLVM must be built again first.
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
    breakdown::{self, breakdown},
    find_public,
    generate::{generate, generate_for_trials, trial_rules},
    rule_files::{self, RuleSource, proofs_of, read_proofs, split_combines},
    targets,
    unseen::{self, Scope},
    versions, with_model_within,
};
use emit::trial::{self, Outcome};
use harness::{Compiler, Run, Settings, default_folder, missing, work_list};
use model::{QUESTION_LIMIT, TargetModel};
use proofs::{Allowed, Lock, Origin, ProofFile, Proved, Task, contradiction_in};
use prover::{Answer, Decision, STACK_POINTER_LIMIT};
use rules::{
    Rule, RuleSet,
    stack_pointer::{StackPointer, is_open},
    test::{Failure, Inputs, test},
};
use search::Progress;
use server::optimization::{StartingRules, all_prompts};

mod compare;
mod hidden;
mod optimization;
mod run;
#[cfg(test)]
mod share_times;
use run::Options;

const USAGE: &str = "usage: vb list\n       \
    vb model <isa>\n       \
    vb check-rules <isa> <file>\n       \
    vb find-operations <isa> [--seconds <limit>] [--log]\n       \
    vb work-list <isa> <file> [--seconds <limit>] [--json]\n       \
    vb prove <isa> <file> --seconds <limit> [--again]\n       \
    vb prompt <isa> <entry>...\n       \
    vb prompt optimization <isa> [--without-search] [--with-shares]\n       \
    vb mcp selection <isa> <run> --seconds <limit>\n       \
    vb generate <directory> [--rules <directory> [--allow-hand-written] [--allow-unproved] \
    [--only-required] [--for-trials]] <isa>...\n       \
    vb trial-rules <directory> <build> <library> --rules <directory> [--allow-hand-written] \
    [--allow-unproved] [--only-required] <isa>\n       \
    vb compare-compilers <isa> <name>=<directory with rules>...\n       \
    vb hidden-half <isa> <once | once-more | --test-folder <directory>> <name>=<directory with rules>...\n\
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
    // Only these forms can open an unseen target. They write no files, except `generate`,
    // which checks its folder. Keep new commands in the public dispatcher until their file
    // and output effects are checked.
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
        ["find-operations", isa, ref options @ ..] => {
            let (options, has_log) = match options {
                [options @ .., "--log"] => (options, true),
                _ => (options, false),
            };
            let limit = match options {
                [] => search::LIMIT,
                ["--seconds", limit] => seconds(limit)?,
                _ => bail!("{}", usage()),
            };
            let write = |line: &str| eprintln!("{line}");
            let progress = match has_log {
                true => Progress::new(&write),
                false => Progress::quiet(),
            };
            scope.with_model(isa, question_limit, |model, _| {
                let found = search::find(model, limit, &progress)
                    .map_err(|error| anyhow!("{isa}: {error}"))?;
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
        ["prove", isa, file, "--seconds", limit, ref options @ ..] => {
            let limit = seconds(limit)?;
            let again = match options {
                [] => false,
                ["--again"] => true,
                _ => bail!("{}", usage()),
            };
            scope.with_model(isa, question_limit, |model, _| {
                // Outside of `explain`, which would hide that a file is protected.
                let mut text = scope.read(file)?;
                let mut lock = None;
                if scope.is_public() {
                    // Before anybody reads the proofs, and until this program ends.
                    lock = Some(Lock::of(Path::new(file)).map_err(Error::msg)?);
                    // Again, because the lock can be on a newer file than the text above.
                    text = scope.read(file)?;
                }
                let explain = |error| anyhow!("{file}: {error:#}");
                let set = RuleSet::parse(model, &text).map_err(Error::msg);
                let set = set.map_err(explain)?;
                if let Some(lock) = &lock {
                    let file = Path::new(file);
                    let old = read_proofs(scope, file).context(
                        "if the file with the proofs is damaged, remove it. All rules then count \
                         as hand-written",
                    )?;
                    prove(model, &set, file, lock, old.as_ref(), limit, again).map_err(explain)
                } else {
                    prove_without_file(model, &set, limit).map_err(explain)
                }
            })
        }
        // For scripts/e2e.sh: whether the target is unseen, and makes the folder for it.
        ["unseen-folder", folder, _isa] if !scope.is_public() => {
            scope.prepare_folder(Path::new(folder))
        }
        // With rules, it refuses: where those of an unseen ISA and their proofs are is open.
        ["generate", directory, ref isas @ ..] if are_names(isas) => {
            generate(scope, directory, None, isas, question_limit)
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
        ["prompt", "optimization", isa, options @ ..] => {
            let options = run::named(options, &["--without-search", optimization::SHARES]);
            let mut options = options.map_err(Error::msg)?;
            let rules = match options.remove("--without-search") {
                None => StartingRules::WithSearch,
                Some(_) => StartingRules::WithoutSearch,
            };
            let shows_shares = options.remove(optimization::SHARES).is_some();
            run::no_more(&options).map_err(Error::msg)?;
            with_model_within(isa, question_limit, |model, _| {
                let text = all_prompts(model, (rules, shows_shares)).map_err(Error::msg)?;
                write!(std::io::stdout(), "{text}")?;
                Ok(())
            })
        }
        ["prompt", isa, entries @ ..] if !entries.is_empty() => {
            with_model_within(isa, question_limit, |model, _| {
                let list =
                    RuleSet::parse(model, "").and_then(|rules| work_list(model, &rules, &[]));
                let list = list.map_err(Error::msg)?;
                let entries: Vec<_> = entries.iter().map(|&entry| entry.to_owned()).collect();
                let prompt = server::prompt_for(model, &list, &entries, None, &Default::default())
                    .map_err(Error::msg)?;
                write!(std::io::stdout(), "{prompt}")?;
                Ok(())
            })
        }
        [run::COMMAND, "selection", isa, name, options @ ..] => {
            // Before the model, which takes a while, and before anything starts.
            let options =
                Options::parse(options).map_err(|error| anyhow!("{error}\n{}", usage()))?;
            with_model_within(isa, question_limit, |model, number| {
                let report = options.run(model, number, name).map_err(Error::msg)?;
                write!(std::io::stdout(), "{report}")?;
                Ok(())
            })
        }
        [run::COMMAND, "search", isa, name, options @ ..] => {
            let options =
                run::search_options(options).map_err(|error| anyhow!("{error}\n{}", usage()))?;
            with_model_within(isa, question_limit, |model, _| {
                let report = run::search(model, name, options).map_err(Error::msg)?;
                write!(std::io::stdout(), "{report}")?;
                Ok(())
            })
        }
        [run::COMMAND, "optimization", isa, name, options @ ..] => {
            let options = optimization::Options::parse(name, options)
                .map_err(|error| anyhow!("{error}\n{}", usage()))?;
            let visible = || optimization::visible_programs(Path::new(optimization::VISIBLE));
            with_model_within(isa, question_limit, |model, number| {
                optimization::with_calculations(model, |model, calculations| {
                    let model = (model, calculations);
                    let report = options.run(model, number, visible).map_err(Error::msg)?;
                    write!(std::io::stdout(), "{report}")?;
                    Ok(())
                })
            })
        }
        [optimization::FINAL_RULES, name, options @ ..] => {
            let logs = harness::default_folder().map_err(Error::msg)?;
            let mut rules = optimization::FinalRules::parse(name, options)
                .map_err(|error| anyhow!("{error}\n{}", usage()))?;
            let isa = rules.read_log(scope, &logs)?;
            with_model_within(&isa, question_limit, |model, _| {
                let report = rules.write(model, (&logs, Path::new(run::RULES)));
                write!(std::io::stdout(), "{}", report.map_err(Error::msg)?)?;
                Ok(())
            })
        }
        [optimization::BETTER_RULES, name, search, options @ ..] => {
            let logs = harness::default_folder().map_err(Error::msg)?;
            let mut rules = optimization::BetterRules::parse(name, search, options)
                .map_err(|error| anyhow!("{error}\n{}", usage()))?;
            let isa = rules.read_log(scope, &logs)?;
            with_model_within(&isa, question_limit, |model, _| {
                let text = rules.take(model, (&logs, Path::new(run::RULES)));
                write!(std::io::stdout(), "{}", text.map_err(Error::msg)?)?;
                Ok(())
            })
        }
        [compare::COMMAND, isa, options @ ..] => {
            let options = compare::Options::parse(options)
                .map_err(|error| anyhow!("{error}\n{}", usage()))?;
            with_model_within(isa, question_limit, |model, number| {
                let report = options.run(scope, model, number)?;
                write!(std::io::stdout(), "{report}")?;
                Ok(())
            })
        }
        [hidden::COMMAND, isa, options @ ..] => {
            let options =
                hidden::Options::parse(options).map_err(|error| anyhow!("{error}\n{}", usage()))?;
            with_model_within(isa, question_limit, |model, number| {
                options.run(scope, model, number)
            })
        }
        ["breakdown", run, options @ ..] => {
            let (hand_written, rules) = match options {
                [] => (None, None),
                ["--hand-written", file] => (Some(*file), None),
                ["--rules", folder] => (None, Some(*folder)),
                ["--hand-written", file, "--rules", folder]
                | ["--rules", folder, "--hand-written", file] => (Some(*file), Some(*folder)),
                _ => bail!("{}", usage()),
            };
            let finished = Path::new(rules.unwrap_or(run::RULES));
            let (text, problem) = breakdown(scope, run, hand_written, finished)?;
            write!(std::io::stdout(), "{text}")?;
            writeln!(
                std::io::stderr(),
                "It quotes agents. Look through it before it goes into git."
            )?;
            match problem {
                Some(problem) => bail!(problem),
                None => Ok(()),
            }
        }
        ["mcp", "selection", isa, run, "--seconds", limit] => {
            let limit = seconds(limit)?;
            with_model_within(isa, question_limit, |model, number| {
                serve(model, number, run, limit).map_err(Error::msg)
            })
        }
        ["generate", directory, "--rules", rules, rest @ ..] => {
            let (source, others, isas) = rule_source(rules, rest)?;
            match others[..] {
                [] => generate(scope, directory, Some(source), isas, question_limit),
                ["--for-trials"] => {
                    generate_for_trials(scope, directory, &source, isas, question_limit)
                }
                _ => bail!("{}", usage()),
            }
        }
        [
            "trial-rules",
            directory,
            build,
            library,
            "--rules",
            rules,
            rest @ ..,
        ] => {
            // The library's folder may not exist yet, below a link into a protected one.
            let path = std::path::absolute(library)?;
            scope.prepare_folder(path.parent().unwrap_or(&path))?;
            // Before anything about the rules can fail.
            trial::remove_old(Path::new(library)).map_err(Error::msg)?;
            let (source, others, isas) = rule_source(rules, rest)?;
            let ([], &[isa]) = (&others[..], isas) else {
                bail!("{}", usage());
            };
            let places = [*directory, *build, *library];
            match trial_rules(scope, places, &source, isa, question_limit)? {
                Outcome::Library(library) => {
                    writeln!(std::io::stdout(), "{}", library.path().display())?;
                    Ok(())
                }
                Outcome::BuildAgain(why) => bail!(
                    "the compiler for trials cannot use these rules: {why}. Run `vb generate \
                     {directory} --rules ... --for-trials {isa}`, and build LLVM again"
                ),
            }
        }
        _ => bail!("{}", usage()),
    }
}

/// The rules that a command shall use, the options that say nothing about them, and the
/// names of the ISAs, of which there is at least one.
fn rule_source<'a>(
    rules: &'a str,
    rest: &'a [&'a str],
) -> Result<(RuleSource<'a>, Vec<&'a str>, &'a [&'a str])> {
    let is_option = |argument: &&&str| argument.starts_with("--");
    let (options, isas) = rest.split_at(rest.iter().take_while(is_option).count());
    if !are_names(isas) {
        bail!("{}", usage());
    }
    let known = [
        "--allow-hand-written",
        "--allow-unproved",
        "--only-required",
    ];
    let [hand_written, unproved, only_required] = known.map(|o| options.contains(&o));
    let source = RuleSource {
        directory: Path::new(rules),
        allowed: Allowed {
            hand_written,
            unproved,
        },
        only_required,
        ask: None,
    };
    let others = options.iter().filter(|option| !known.contains(option));
    Ok((source, others.copied().collect(), isas))
}

fn usage() -> String {
    format!(
        "{USAGE}\n{}\n{}\n{}",
        run::usage(),
        optimization::usage(),
        breakdown::usage()
    )
}

fn seconds(limit: &str) -> Result<Duration> {
    let limit = limit.parse().context("the limit must be whole seconds")?;
    Ok(Duration::from_secs(limit))
}

/// Whether there is at least one argument and none is an option.
fn are_names(arguments: &[&str]) -> bool {
    !arguments.is_empty() && arguments.iter().all(|a| !a.starts_with('-'))
}

/// Searches for instructions first if there is a limit for each proof.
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
        let explain = |error| anyhow!("{file}: {error}");
        let mut rules = RuleSet::parse(model, &text).map_err(explain)?;
        let marked = rule_files::mark(scope, model, Path::new(file), &mut rules);
        marked.map_err(|error| anyhow!("{file}: {error}"))?;
        let (rules, combines) = split_combines(rules);
        let mut list = work_list(model, &rules, &combines).map_err(explain)?;
        if let Some(limit) = limit {
            let found = search::find(model, limit, &Progress::quiet());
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
fn serve(
    model: &TargetModel,
    machine_number: u16,
    name: &str,
    limit: Duration,
) -> Result<(), String> {
    const AGENT: &str = "client";
    let folder = default_folder()?;
    let compiler = Compiler::of_run(&folder, name, machine_number)?;
    let run = Run::start(model, &folder, name, Settings::new(limit))?.with_compiler(compiler);
    run.prepare_compiler()?;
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
    // No command continues this run.
    run.remove_compiler()?;
    served?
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
    let (rules, combines) = split_combines(set.clone());
    let list = work_list(model, &rules, &combines)?;
    problems.extend(list.refused.clone());
    problems.extend(missing(&list));
    problems.extend(rules.check_combines(&combines).err());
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
    let open = set.rules.iter().zip(open).filter(|(_, is_open)| *is_open);
    let open: Vec<_> = open.map(|(rule, _)| rule).collect();
    for (answer, what) in [
        (
            StackPointer::MustNot,
            "The compiler never puts these results in the stack pointer",
        ),
        (
            StackPointer::Unknown,
            "The solver had no answer in time whether these results may be in the stack \
             pointer, so the compiler never puts them there",
        ),
    ] {
        let rules = open.iter().filter(|rule| rule.moves_sp == Some(answer));
        let names: Vec<_> = rules.map(|rule| &*rule.name).collect();
        if !names.is_empty() {
            println!("{what}: {}", names.join(", "));
        }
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

/// Prints an answer for every rule, and stores all of them. It is an error if one is not
/// proved. Without `again`, a stored proof counts if nothing has changed.
fn prove(
    model: &TargetModel,
    set: &RuleSet,
    rules: &Path,
    lock: &Lock,
    old: Option<&ProofFile>,
    limit: Duration,
    again: bool,
) -> Result<()> {
    let task = Task {
        set,
        old,
        again,
        // A run stores the origin of its rules itself.
        origin: &Origin::HandWritten,
        limit,
    };
    let mut counts = Counts::default();
    let mut start = Instant::now();
    let report = |proved: Proved| {
        let Proved {
            rule,
            decision,
            entry,
            contradicts,
        } = proved;
        counts.add(rule, decision.as_ref(), start.elapsed());
        if let Some(stored) = contradicts {
            println!("  this contradicts the stored answer: {stored:?}");
        }
        if entry.contradicted {
            counts.contradictions.push(rule.name.clone());
        }
        start = Instant::now();
    };
    let versions = versions(model)?;
    let path = proofs_of(rules);
    let mut saver = lock.saver(&path, old);
    let mut save = |proofs: &ProofFile| saver.save(proofs);
    // Before the proofs, which can stop with an error.
    for (entry, steps) in old.iter().flat_map(|old| old.lost_steps(set)) {
        println!(
            "{}: the rule file has no rule with this name any more, so its proof in steps will not \
             be in {}. If the rule has another name now, it is proved without them. The steps \
             were:\n{steps}",
            entry.name,
            path.display()
        );
    }
    let proofs = proofs::prove(model, versions, task, &mut save, report);
    save(&proofs.map_err(Error::msg)?).map_err(Error::msg)?;
    // Only now: scripts/prove-all.sh takes the summary as a sign that everything is stored.
    counts.finish(limit)
}

/// For an unseen ISA. Prints the answers, and stores nothing: nobody has decided where a
/// file with proofs about it may be, and how it gets its warning.
fn prove_without_file(model: &TargetModel, set: &RuleSet, limit: Duration) -> Result<()> {
    let mut counts = Counts::default();
    for rule in &set.rules {
        let start = Instant::now();
        let decision = prover::decide_each(model, rule, None, limit);
        counts.add(rule, Some(&decision), start.elapsed());
        if contradiction_in(&decision).is_some() {
            counts.contradictions.push(rule.name.clone());
        }
    }
    counts.finish(limit)
}

/// What `vb prove` has seen so far.
#[derive(Default)]
struct Counts {
    /// Proved, wrong, unknown, unsupported, errors.
    answers: [usize; 5],
    /// Of the proved ones, those with a stored proof.
    stored: usize,
    /// Rules without an answer about the stack pointer.
    undecided: usize,
    /// Rules with a contradiction, now or in an earlier run.
    contradictions: Vec<String>,
    /// Of the rules that ran now.
    times: Vec<(Duration, String)>,
}

impl Counts {
    /// Counts a rule and prints its answer. There is no decision if a stored proof counts.
    fn add(&mut self, rule: &Rule, decision: Option<&Result<Decision, String>>, time: Duration) {
        let name = &rule.name;
        let Some(answer) = decision else {
            self.answers[0] += 1;
            self.stored += 1;
            println!("{name}: proved, and nothing has changed since");
            return;
        };
        // The solver may know that a rule is right that random inputs hardly tested.
        let untested = answer.as_ref().ok();
        let untested = untested.map_or_else(String::new, |decision| not_shown(&decision.tested));
        let stack_pointer = answer.as_ref().ok();
        let stack_pointer = stack_pointer.and_then(|decision| decision.stack_pointer.as_ref());
        let stack_pointer = match stack_pointer {
            None => String::new(),
            Some(Err(error)) => {
                format!("\n  its result is never put in the stack pointer: {error}")
            }
            Some(Ok((Answer::Proved, times))) => {
                format!("\n  its result may be in the stack pointer, proved{times}")
            }
            Some(Ok((Answer::Wrong(reason) | Answer::Unsupported(reason), times))) => {
                format!("\n  its result is never put in the stack pointer{times}: {reason}")
            }
            Some(Ok((Answer::Unknown(reason), times))) => {
                self.undecided += 1;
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
        self.answers[kind] += 1;
        let seconds = time.as_secs_f64();
        println!("{name} ({seconds:.2} s): {answer}{untested}{stack_pointer}");
        self.times.push((time, name.clone()));
    }

    /// Prints the summary, which is an error if a rule cannot be used.
    fn finish(mut self, limit: Duration) -> Result<()> {
        self.times.sort_by(|a, b| b.cmp(a));
        if let Some((median, _)) = self.times.get(self.times.len() / 2) {
            let show = |time: Duration| format!("{:.2} s", time.as_secs_f64());
            let total = self.times.iter().map(|(time, _)| *time).sum();
            let slowest = self.times.iter().take(10);
            let slowest = slowest.map(|(time, name)| format!("{name} ({})", show(*time)));
            println!(
                "{} rules took {}. The median is {}. The slowest: {}",
                self.times.len(),
                show(total),
                show(*median),
                slowest.collect::<Vec<_>>().join(", ")
            );
        }
        let [proved, wrong, unknown, unsupported, errors] = self.answers;
        let summary = format!(
            "{proved} proved, {wrong} wrong, {unknown} unknown, {unsupported} unsupported, \
             {errors} errors, with a limit of {limit:?} for the solver and each rule. {} of the \
             proofs were stored before",
            self.stored
        );
        if !self.contradictions.is_empty() {
            bail!(
                "{summary}. The prover has a mistake, or somebody has changed the file with the \
                 proofs by hand, because two answers contradict each other: {}. The file keeps \
                 `contradicted`, with `wrong` or `not-sp`, until the rule, the prover, the \
                 specification or Z3 changes",
                self.contradictions.join(", ")
            );
        }
        if proved < self.answers.iter().sum() {
            bail!("{summary}");
        }
        println!("{summary}");
        if self.undecided > 0 {
            println!(
                "For {} of them, it is not known whether the result may be in the stack pointer, \
                 so the compiler never puts it there. More time can change that.",
                self.undecided
            );
        }
        Ok(())
    }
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
