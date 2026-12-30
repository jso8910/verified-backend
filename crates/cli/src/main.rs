//! `vb list` prints the names of the known ISAs.
//! `vb model <isa>` prints what the generators know about a target.
//! `vb check-rules <isa> <file>` tests hand-written rules on random inputs.
//! `vb find-operations <isa> [--seconds <limit>]` compares every instruction with every
//! operation, and prints the matches as proved rules. The limit is for one proof.
//! `vb work-list <isa> <file> [--seconds <limit>] [--json]` prints what the rules
//! cover and what they do not. With a limit, it first does the same search.
//! `vb prove <isa> <file> --seconds <limit> [--again]` decides for each rule whether it
//! is correct for all inputs, and writes the answers into a file beside the rules, which
//! ends in `.proofs`. The limit is for one rule. A proof from that file counts if nothing
//! has changed. With `--again`, all proofs are repeated.
//! `vb generate <directory> [--rules <directory>] <isa>...` writes LLVM targets. Only
//! with rules can they compile programs. Each rule must have a valid proof beside the
//! rule file, and come from a run. `--allow-hand-written` and `--allow-unproved` are for
//! tests. `--only-required` leaves out rules that programs can do without, to test the
//! work list.
//!
//! `--question-seconds <limit>` works with every command. It bounds each question to
//! the solver about a target or a work list, and has nothing to do with proofs.
use std::{
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use anyhow::{Context, Error, Result, anyhow, bail};
use cli::{targets, versions, with_model_within};
use model::{QUESTION_LIMIT, TargetModel};
use proofs::{Allowed, Origin, ProofFile, Proved, Task};
use prover::{Answer, Decision};
use rules::{
    RuleSet,
    stack_pointer::is_open,
    test::{Failure, test},
    work_list::{Entry, State, WorkList},
};

const USAGE: &str = "usage: vb list\n       \
    vb model <isa>\n       \
    vb check-rules <isa> <file>\n       \
    vb find-operations <isa> [--seconds <limit>]\n       \
    vb work-list <isa> <file> [--seconds <limit>] [--json]\n       \
    vb prove <isa> <file> --seconds <limit> [--again]\n       \
    vb generate <directory> [--rules <directory> [--allow-hand-written] [--allow-unproved] \
    [--only-required]] <isa>...\n\
    all of them also with --question-seconds <limit>";

/// For each rule, to find out whether its result may be in the stack pointer.
const STACK_POINTER_LIMIT: Duration = Duration::from_secs(60);

fn main() -> Result<()> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let mut arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let mut question_limit = QUESTION_LIMIT;
    if let Some(index) = arguments.iter().position(|a| *a == "--question-seconds") {
        let end = arguments.len().min(index + 2);
        let limit = arguments.drain(index..end).nth(1);
        question_limit = seconds(limit.unwrap_or_default())?;
    }
    match arguments[..] {
        ["list"] => {
            for (machine, _) in targets() {
                writeln!(std::io::stdout(), "{}", machine.name)?;
            }
            Ok(())
        }
        ["model", isa] => with_model_within(isa, question_limit, |model, _| {
            write!(std::io::stdout(), "{model}")?;
            Ok(())
        }),
        ["check-rules", isa, file] => with_model_within(isa, question_limit, |model, _| {
            check_rules(model, &read(file)?).map_err(|error| anyhow!("{file}: {error}"))
        }),
        ["find-operations", isa, ref options @ ..] => {
            let limit = match options {
                [] => search::LIMIT,
                ["--seconds", limit] => seconds(limit)?,
                _ => bail!("{USAGE}"),
            };
            with_model_within(isa, question_limit, |model, _| {
                let found =
                    search::find(model, limit).map_err(|error| anyhow!("{isa}: {error}"))?;
                write!(std::io::stdout(), "{found}")?;
                Ok(())
            })
        }
        ["work-list", isa, file, ref options @ ..] => {
            let (options, is_json) = match options {
                [options @ .., "--json"] => (options, true),
                _ => (options, false),
            };
            let limit = match options {
                [] => None,
                ["--seconds", limit] => Some(seconds(limit)?),
                _ => bail!("{USAGE}"),
            };
            print_work_list(isa, file, question_limit, limit, is_json)
        }
        ["prove", isa, file, "--seconds", limit, ref options @ ..] => {
            let limit = seconds(limit)?;
            let again = match options {
                [] => false,
                ["--again"] => true,
                _ => bail!("{USAGE}"),
            };
            with_model_within(isa, question_limit, |model, _| {
                prove(model, Path::new(file), limit, again)
                    .map_err(|error| anyhow!("{file}: {error:#}"))
            })
        }
        ["generate", directory, "--rules", rules, ref rest @ ..] => {
            let is_option = |argument: &&&str| argument.starts_with("--");
            let (options, isas) = rest.split_at(rest.iter().take_while(is_option).count());
            let known = [
                "--allow-hand-written",
                "--allow-unproved",
                "--only-required",
            ];
            if !are_names(isas) || options.iter().any(|option| !known.contains(option)) {
                bail!("{USAGE}");
            }
            let [hand_written, unproved, only_required] = known.map(|o| options.contains(&o));
            let source = RuleSource {
                directory: Path::new(rules),
                allowed: Allowed {
                    // Until the rule files say in their place which of the two they need.
                    hand_written: hand_written || unproved,
                    unproved,
                },
                only_required,
            };
            generate(directory, Some(source), isas, question_limit)
        }
        ["generate", directory, ref isas @ ..] if are_names(isas) => {
            generate(directory, None, isas, question_limit)
        }
        _ => bail!("{USAGE}"),
    }
}

fn seconds(limit: &str) -> Result<Duration> {
    let limit = limit.parse().context("the limit must be whole seconds")?;
    Ok(Duration::from_secs(limit))
}

/// Whether there is at least one argument and none is an option.
fn are_names(arguments: &[&str]) -> bool {
    !arguments.is_empty() && arguments.iter().all(|a| !a.starts_with('-'))
}

fn read(file: &str) -> Result<String> {
    fs::read_to_string(file).with_context(|| format!("cannot read {file}"))
}

/// Searches for single instructions first if there is a limit for each proof.
fn print_work_list(
    isa: &str,
    file: &str,
    question_limit: Duration,
    limit: Option<Duration>,
    is_json: bool,
) -> Result<()> {
    with_model_within(isa, question_limit, |model, _| {
        let text = read(file)?;
        let list = RuleSet::parse(model, &text).and_then(|mut rules| {
            prover::mark(model, &mut rules, STACK_POINTER_LIMIT)?;
            let mut list = WorkList::new(model, &rules)?;
            list.refused = emit::check_rules(model, &rules).err();
            Ok(list)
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

/// Where `vb generate` gets its rules, and which.
struct RuleSource<'r> {
    directory: &'r Path,
    allowed: Allowed,
    /// Only those for required entries of the work list.
    only_required: bool,
}

/// Writes the targets of ISAs.
fn generate(
    directory: &str,
    rules: Option<RuleSource>,
    isas: &[&str],
    question_limit: Duration,
) -> Result<()> {
    for isa in isas {
        with_model_within(isa, question_limit, |model, machine_number| {
            let rules = rules.as_ref().map(|source| read_rules(model, source, isa));
            let rules = rules.transpose()?;
            let (rules, note) = match &rules {
                Some((rules, note)) => (Some(rules), note.as_str()),
                None => (None, ""),
            };
            let files = emit::emit(model, machine_number, rules, note);
            let files = files.map_err(|error| anyhow!("{isa}: {error}"))?;
            let directory = Path::new(directory).join(&model.names.id);
            emit::write(&directory, &files)
                .with_context(|| format!("cannot write {}", directory.display()))
        })?;
    }
    Ok(())
}

/// Reads an ISA's rules, which must cover every required entry of its work list. Each
/// needs a proof, unless the options allow others. Also gives what the generated code
/// must say about them.
fn read_rules(model: &TargetModel, source: &RuleSource, isa: &str) -> Result<(RuleSet, String)> {
    let path = source.directory.join(format!("{isa}.rules"));
    let file = path.display().to_string();
    let explain = |error| anyhow!("{file}: {error}");
    let mut rules = RuleSet::parse(model, &read(&file)?).map_err(explain)?;
    let versions = versions(model)?;
    let proofs = match read_proofs(&path)? {
        Some(proofs) => proofs,
        None if source.allowed.unproved => ProofFile {
            versions: versions.clone(),
            entries: vec![],
        },
        None => {
            bail!("{file}: nothing has proved these rules, so using them needs --allow-unproved")
        }
    };
    let note = proofs.allow(model, &versions, &mut rules, source.allowed);
    let note = note.map_err(|error| anyhow!("{file}: these rules cannot be used:\n{error}"))?;
    let mut list = WorkList::new(model, &rules).map_err(explain)?;
    let missing = missing(&list);
    if !missing.is_empty() {
        bail!("{file}: {}", missing.join("\n"));
    }
    if source.only_required {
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
    Ok((rules, note))
}

/// Where the proofs of a rule file are.
fn proofs_of(rules: &Path) -> PathBuf {
    rules.with_extension("proofs")
}

/// The proofs beside a rule file, if there are any.
fn read_proofs(rules: &Path) -> Result<Option<ProofFile>> {
    let path = proofs_of(rules);
    let explain = || format!("cannot read {}", path.display());
    match fs::read_to_string(&path) {
        Ok(text) => {
            let file = ProofFile::read(&text).map_err(|error| anyhow!("{error}"));
            file.map(Some).with_context(explain)
        }
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(explain),
    }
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
    let list = WorkList::new(model, &set)?;
    problems.extend(missing(&list));
    for warning in &list.warnings {
        eprintln!("{warning}");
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

/// Prints an answer for every rule, and stores all of them. It is an error if one is not
/// proved. Without `again`, a stored proof counts if nothing has changed.
fn prove(model: &TargetModel, rules: &Path, limit: Duration, again: bool) -> Result<()> {
    let set = RuleSet::parse(model, &read(&rules.display().to_string())?);
    let set = set.map_err(Error::msg)?;
    let old = read_proofs(rules).context(
        "if the file with the proofs is damaged, remove it. All rules then count as hand-written",
    )?;
    let task = Task {
        set: &set,
        old: old.as_ref(),
        again,
        // A run stores the origin of its rules itself.
        origin: &Origin::HandWritten,
        limit,
    };
    let mut counts = Counts::default();
    let mut start = Instant::now();
    let report = |proved: Proved| {
        counts.add(&proved, start.elapsed());
        start = Instant::now();
    };
    let versions = versions(model)?;
    let proofs = proofs::prove(model, versions, task, report);
    let path = proofs_of(rules);
    let saved = proofs.map_err(Error::msg)?.save(&path);
    saved.with_context(|| format!("cannot write {}", path.display()))?;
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
    contradictions: Vec<String>,
    /// Of the rules that ran now.
    times: Vec<(Duration, String)>,
}

impl Counts {
    /// Counts a rule and prints its answer.
    fn add(&mut self, proved: &Proved, time: Duration) {
        let name = &proved.rule.name;
        let Some(answer) = &proved.decision else {
            self.answers[0] += 1;
            self.stored += 1;
            println!("{name}: proved, and nothing has changed since");
            return;
        };
        // The solver may know that a rule is right that random inputs hardly tested.
        let untested = match answer {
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
                self.undecided += 1;
                format!("\n  not known whether its result may be in the stack pointer: {reason}")
            }
        };
        let (kind, answer) = match answer.as_ref().map(|decision| &decision.answer) {
            Ok(Answer::Proved) => (0, "proved".into()),
            Ok(Answer::Wrong(example)) => (1, format!("wrong: {example}")),
            Ok(Answer::Unknown(reason)) => (2, format!("unknown: {reason}")),
            Ok(Answer::Unsupported(reason)) => (3, format!("unsupported: {reason}")),
            Err(error) => (4, format!("error: {error}")),
        };
        self.answers[kind] += 1;
        let seconds = time.as_secs_f64();
        println!("{name} ({seconds:.2} s): {answer}{untested}{stack_pointer}");
        if let Some(stored) = proved.contradicts {
            println!("  this contradicts the stored answer: {stored:?}");
            self.contradictions.push(name.clone());
        }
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
                 proofs by hand, because these answers contradict the stored ones: {}",
                self.contradictions.join(", ")
            );
        }
        if self.undecided > 0 {
            bail!(
                "{summary}. For {} of them, it is not known whether the result may be in the \
                 stack pointer, so the compiler never puts it there",
                self.undecided
            );
        }
        if proved < self.answers.iter().sum() {
            bail!("{summary}");
        }
        println!("{summary}");
        Ok(())
    }
}
