//! `vb hidden-half`: how much better the rules of some runs are than those of the start, on the
//! hidden half of the benchmark. It calls no LLM. docs/testing.md explains it.
//!
//! The two public lists say which half this is, so this never opens the secret file. **Only the
//! means over all, integer and floating-point groups may leave this program:** no name of a
//! hidden program or group, and nothing about a single one. So its files are in a folder in
//! memory, and every error that can be about a hidden program is a fixed text.
use std::{
    collections::BTreeSet,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    panic,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context, Error, Result, anyhow, bail, ensure};
use cli::{
    benchmark::{self, LIST},
    generate::read_rules,
    rule_files::RuleSource,
    unseen::Scope,
};
use harness::{Compiler, Trials, built_with};
use model::TargetModel;
use programs::{
    PROGRAMS, limit_core_dumps,
    measure::{Arithmetic, Comparison, List, Measure, Measured, Problem, Rules, Totals},
    prevent_core_dumps,
    suites::Suite,
};
use proofs::Allowed;
use rules::RuleSet;
use runner::Commit;

use super::{
    compare::{HEADER, build_name, check_library, failures, rows, sha256, take_folder, versions},
    optimization::{ROOT, VISIBLE, programs_of, same_llvm},
    run::built_from,
};

mod private;

pub const COMMAND: &str = "hidden-half";

/// Without this word, the command does not start with the real lists.
const ONCE: &str = "once";
/// In place of [`ONCE`] if the log has a line for this ISA already.
const ONCE_MORE: &str = "once-more";
const TEST_FOLDER: &str = "--test-folder";

/// Where the compilers are, and the folder in memory.
const FOLDER: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/hidden-half");

/// The public log of all measurements. It is not in `tests`, because then `vb` would count as
/// built from changed files after the first one.
const LOG: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../docs/hidden-half-measurements.txt"
);

/// A program of ours that each compiler has to compile before the hidden ones.
const SMALL: &str = "crc32.c";

/// With fewer groups, a mean says too much about a single one.
const FEWEST_GROUPS: usize = 3;

/// 0.1 % is enough to compare runs.
const DIGITS: usize = 3;

/// How often a set of rules is measured again if the computer stopped a program.
const REPEATS: usize = 2;

// Why a set of rules has no means, after its name. This says nothing about a program.
const FAILED: &str = "a program failed, gave a wrong result or did not end";
const STOPPED: &str = "the computer stopped something each time";
const NOT_MEASURED: &str = "an error that is not about a program";

#[derive(Debug, PartialEq)]
pub struct Options {
    /// Has invented files instead of the real ones.
    test_folder: Option<PathBuf>,
    /// Whether the log may have a line for this ISA already.
    may_repeat: bool,
    /// The name of each set of rules, and its folder. All are compared with the first one.
    sets: Vec<(String, PathBuf)>,
}

/// What this reads and writes.
struct Files {
    /// All groups.
    list: String,
    /// The names of the visible ones.
    visible: PathBuf,
    log: PathBuf,
    /// For the compilers and the folder in memory.
    folder: PathBuf,
    /// Not invented.
    are_real: bool,
}

/// The rules of one run.
struct Set {
    name: String,
    rules: RuleSet,
    /// The SHA-256 of their file.
    hash: String,
}

/// What depends on the real LLVM. Tests have others.
struct Parts<R, H, C, S> {
    /// Gives the rules from a folder.
    read: R,
    /// Gives the list of the hidden programs in these groups, and why others cannot work on the
    /// ISA, as [`programs_of`]. The folder is for files.
    hidden: H,
    /// Gives the compiler for the files in a folder.
    compiler: C,
    /// Gives a list with one public program. The folder is for files.
    small: S,
}

impl Options {
    pub fn parse(arguments: &[&str]) -> Result<Self, String> {
        let (test_folder, may_repeat, sets) = match arguments {
            [ONCE, sets @ ..] => (None, false, sets),
            [ONCE_MORE, sets @ ..] => (None, true, sets),
            [TEST_FOLDER, folder, sets @ ..] => (Some(folder.into()), true, sets),
            _ => {
                return Err(format!(
                    "this measures the hidden half, which only the designer decides. So {ONCE} or \
                     {TEST_FOLDER} comes after the ISA"
                ));
            }
        };
        let sets = versions(sets)?;
        if sets.len() < 2 {
            return Err("there is nothing to compare with the first rules".into());
        }
        // Each name is a word in the log, and a cell in a table.
        let is_word = |name: &str| !name.contains(|c: char| c.is_whitespace() || c == '|');
        match sets.iter().find(|(name, _)| !is_word(name)) {
            Some((name, _)) => Err(format!("{name:?} is not a name in one word")),
            None => Ok(Self {
                test_folder,
                may_repeat,
                sets,
            }),
        }
    }

    /// Prints the means. The process can start again from the beginning, see [`private::enter`].
    pub fn run(&self, scope: &Scope<'_>, model: &TargetModel, machine_number: u16) -> Result<()> {
        let isa = &model.machine.name;
        let files = match &self.test_folder {
            Some(folder) => Files::in_test_folder(folder)?,
            None => Files::real(isa),
        };
        let commit = check_commit(built_from(), files.are_real)?;
        same_llvm(Path::new(ROOT)).map_err(Error::msg)?;
        let parts = Parts {
            read: |source: &RuleSource| Ok(read_rules(scope, model, source, isa)?.0),
            hidden: |groups: &[benchmark::Group], folder: &Path| {
                programs_of(model, groups, &[], folder)
            },
            compiler: |folder: &Path| {
                let build = build_name(isa, COMMAND)?;
                Compiler::of_run(folder, &build, machine_number).map_err(Error::msg)
            },
            small: |folder: &Path| {
                let own = [Path::new(PROGRAMS).join(SMALL)];
                Ok(programs_of(model, &[], &own, folder).map_err(Error::msg)?.0)
            },
        };
        self.measure(scope, model, parts, (&files, &commit.hash))
    }

    fn measure(
        &self,
        scope: &Scope<'_>,
        model: &TargetModel,
        parts: Parts<
            impl Fn(&RuleSource) -> Result<RuleSet>,
            impl FnOnce(&[benchmark::Group], &Path) -> Result<(List, Vec<String>), String>,
            impl FnOnce(&Path) -> Result<Compiler>,
            impl FnOnce(&Path) -> Result<List>,
        >,
        (files, commit): (&Files, &str),
    ) -> Result<()> {
        // First, all that can fail without a hidden program.
        let visible = &files.visible;
        let explain = |error: String| anyhow!("{}: {error}", visible.display());
        let names = fs::read_to_string(visible).map_err(|error| explain(error.to_string()))?;
        let hidden = benchmark::hidden(&files.list, &names).map_err(explain)?;
        let log = OpenOptions::new().append(true).open(&files.log);
        let log = log.with_context(|| files.log.display().to_string())?;
        let memory = files.folder.join("memory");
        private::enter(&memory)?;
        // Linux could write the memory of this process into a file.
        // With the limit 0, the log of the computer could get the name of a program that crashes.
        ensure!(
            limit_core_dumps(1) || (!files.are_real && prevent_core_dumps()),
            "the limit of core dumps must be 1 byte, and could not be set. This happens if it was 0"
        );
        let (folder, _lock) = take_folder(&files.folder, &["compiler"])?;
        // After the lock, so that no other start can still write a line.
        if !self.may_repeat {
            check_log(&fs::read_to_string(&files.log)?, &model.machine.name)
                .with_context(|| files.log.display().to_string())?;
        }
        let sets = self.sets.iter().map(|(name, folder)| {
            let source = RuleSource {
                directory: folder,
                // As for `vb generate` without options.
                allowed: Allowed {
                    hand_written: false,
                    unproved: false,
                },
                only_required: false,
                ask: None,
            };
            Ok(Set {
                name: name.clone(),
                rules: (parts.read)(&source)?,
                hash: sha256(&scope.read(&source.file(model))?),
            })
        });
        let sets = sets.collect::<Result<Vec<_>>>()?;
        check_sources(&files.list).map_err(Error::msg)?;
        // From here on, the message of a panic could have a name or a number.
        panic::set_hook(Box::new(|_| {
            eprintln!(
                "The command ended because of a mistake in itself. Its message is not shown, \
                 because it could be about a hidden program"
            );
        }));
        // Nothing is compiled for the target yet. Neither an error nor the programs that cannot
        // work on this ISA may be shown.
        let Ok((list, _)) = (parts.hidden)(&hidden, &memory.join("host")) else {
            bail!("the programs of the hidden half cannot be prepared");
        };
        ensure!(
            list.groups.len() >= FEWEST_GROUPS,
            "there are too few hidden groups for a mean"
        );
        let compiler = (parts.compiler)(&folder)?;
        let abi = compiler.abi(model);
        // **Never with a file for the results.**
        let measure = Measure::new(model.machine, &abi).map_err(Error::msg)?;
        // `false`: at the limit of combining steps, it goes on, as the compiler of a user does.
        let trials = Trials::new(model, folder.join("compiler"), compiler, false);
        // A build can replace the one before it, so each part builds what it needs.
        let mut numbers = 0..;
        let mut build = |set: &Set| {
            let number = numbers.next().expect("it never ends");
            built_with(&trials, (&set.rules, number), &mut vec![]).map_err(Error::msg)
        };
        let small = (parts.small)(&memory.join("small-host"))?;
        for set in &sets {
            let name = &set.name;
            eprintln!("{name}: builds the compiler and tries it");
            let side = build(set)?;
            if let Some(warning) = side.warning() {
                eprintln!("{name}: {warning}");
            }
            check_library(name, side.failed())?;
            // A hidden program that needs one could not be linked.
            ensure!(
                side.failed().is_empty(),
                "{name}: not all library functions compile, so nothing is measured"
            );
            let measured = results_of(&measure, &small, side.rules(), &memory.join("small"))?;
            let failures = failures(name, &measured);
            ensure!(failures.is_empty(), "{}", failures.join("\n"));
        }

        write_log(&log, commit, &model.machine.name, &sets)
            .with_context(|| files.log.display().to_string())?;
        // From here on, no error may have a name or a number, except those of a build.
        let means = print_means(&list, &sets, &mut io::stdout(), |set| {
            let name = &set.name;
            let side = build(set).map_err(|error| {
                // It compiled only the rules and the library.
                eprintln!("{name}: {error:#}");
                NOT_MEASURED
            })?;
            eprintln!("{name}: compiles and runs the hidden programs");
            until_not_stopped(name, || {
                results_of(&measure, &list, side.rules(), &memory.join("measured"))
            })
        });
        // Also after an error.
        let log = files.log.canonicalize()?;
        let log = log.display();
        eprintln!(
            "{log} has a new line. Commit it with: git add {log} && \
             git commit -m \"Log a measurement of the hidden half\" && git push"
        );
        means
    }
}

/// The commit for the log. A real measurement needs one that has all of the code.
fn check_commit(commit: Option<Commit>, is_real: bool) -> Result<Commit> {
    let commit = commit.context("nobody knows the commit that vb was built from")?;
    ensure!(
        !(is_real && commit.is_changed),
        "vb was built from files that are not committed, so nobody could repeat this"
    );
    Ok(commit)
}

/// Checks that nobody has measured this ISA yet. [`write_log`] writes the lines.
fn check_log(log: &str, isa: &str) -> Result<()> {
    let word = format!("isa={isa}");
    let lines = log.lines().filter(|line| !line.starts_with('#'));
    let mut lines = lines.filter(|line| line.split(' ').any(|found| found == word));
    match lines.next() {
        Some(line) => bail!(
            "{isa} was measured already:\n{line}\nOnly the designer's own message allows another \
             measurement. Then {ONCE_MORE} comes in place of {ONCE}"
        ),
        None => Ok(()),
    }
}

/// Checks that the files of **all** programs in the list are there, and no other programs. This
/// makes no difference between the halves, so its errors may have names.
fn check_sources(list: &str) -> Result<(), String> {
    let groups = benchmark::read(list)?;
    let programs = groups.iter().flat_map(|group| &group.programs);
    let suites: BTreeSet<_> = programs.map(|program| program.suite).collect();
    for name in suites {
        let programs = Suite::named(name)?.programs()?;
        let names: Vec<_> = programs.iter().map(|program| &*program.name).collect();
        benchmark::check_programs(list, name, &names)?;
        let mut files = programs.iter().flat_map(|program| &program.files);
        if let Some(missing) = files.find(|file| !file.is_file()) {
            return Err(format!("{name}: {} is missing", missing.display()));
        }
    }
    Ok(())
}

impl Files {
    fn real(isa: &str) -> Self {
        Self {
            list: LIST.to_owned(),
            visible: VISIBLE.into(),
            log: LOG.into(),
            folder: Path::new(FOLDER).join(isa),
            are_real: true,
        }
    }

    /// Fails if a group is a real one. Those are never only for a test.
    fn in_test_folder(folder: &Path) -> Result<Self> {
        let list = fs::read_to_string(folder.join("benchmark.txt"))?;
        let real = benchmark::read(LIST).map_err(Error::msg)?;
        let invented = benchmark::read(&list).map_err(Error::msg)?;
        let is_real = |group: &benchmark::Group| real.iter().any(|real| real.name == group.name);
        ensure!(
            !invented.iter().any(is_real),
            "a test folder may have only invented groups, and not those of the benchmark"
        );
        Ok(Self {
            list,
            visible: folder.join("visible-half.txt"),
            log: folder.join("measurements.txt"),
            folder: folder.join("files"),
            are_real: false,
        })
    }
}

/// Measures all programs of the list with one set of rules. The folder is new each time, so that
/// no set of rules gets a file from another.
fn results_of(measure: &Measure, list: &List, rules: Rules, folder: &Path) -> Result<Measured> {
    let tools = rules.tools.in_directory(folder.to_owned());
    let tools = tools.map_err(Error::msg)?;
    let measured = measure.measure(list, &Rules { tools, ..rules });
    fs::remove_dir_all(folder)?;
    measured.map_err(Error::msg)
}

/// Writes the line about this measurement, and waits until it is on the disk.
fn write_log(mut log: &File, commit: &str, isa: &str, sets: &[Set]) -> Result<()> {
    let time = Command::new("date").args(["-u", "+%FT%TZ"]).output()?;
    let time = String::from_utf8(time.stdout)?;
    let sets = sets.iter().map(|set| format!(" {}={}", set.name, set.hash));
    let sets: String = sets.collect();
    writeln!(log, "{} commit={commit} isa={isa}{sets}", time.trim_end())?;
    log.sync_all()?;
    Ok(())
}

/// Measures a set of rules again if the computer stopped a program, and nothing else is wrong.
/// The error is one of the fixed texts.
fn until_not_stopped(
    name: &str,
    mut measure: impl FnMut() -> Result<Measured>,
) -> Result<Measured, &'static str> {
    for repeats in (0..=REPEATS).rev() {
        let measured = measure().map_err(|_| NOT_MEASURED)?;
        let problems = measured.failures().map(|(.., failure)| failure.problem);
        let problems: Vec<_> = problems.collect();
        if problems.is_empty() {
            return Ok(measured);
        }
        // A wrong result stays wrong, and so does a program that does not end in the simulator.
        if problems.iter().any(|problem| *problem != Problem::Stopped) {
            return Err(FAILED);
        }
        if repeats > 0 {
            eprintln!("{name}: the computer stopped something, so this is measured again");
        }
    }
    Err(STOPPED)
}

/// Prints the table for the hidden groups in the list, with the rows of each run as soon as they
/// are known. So a kill loses only the others. The first of the sets is the start. `results`
/// says only with fixed texts why there are none.
fn print_means(
    list: &List,
    sets: &[Set],
    out: &mut impl Write,
    mut results: impl FnMut(&Set) -> Result<Measured, &'static str>,
) -> Result<()> {
    let kinds = [Arithmetic::Integer, Arithmetic::FloatingPoint];
    let kinds = kinds.map(|kind| list.groups.iter().filter(|g| g.arithmetic == kind).count());
    // From the mean over all groups and that of one kind, anybody can work out the other.
    let is_short = kinds.iter().any(|count| (1..FEWEST_GROUPS).contains(count));

    let (start, runs) = sets.split_first().expect("there are at least two");
    let name = &start.name;
    let reference = results(start);
    let reference = reference.map_err(|why| anyhow!("{name}: {why}, so no run can have means"))?;
    writeln!(
        out,
        "Geometric means over the hidden groups, divided by {name} (below 1 is better):\n\n{HEADER}"
    )?;
    out.flush()?;
    let mut notes = vec![];
    for run in runs {
        let totals = results(run)
            .and_then(|measured| totals(list, [&reference, &measured]).ok_or(NOT_MEASURED));
        match totals {
            Ok(totals) => {
                let rows = rows(&run.name, totals.each_ref(), DIGITS);
                let shown = if is_short { &rows[..1] } else { &rows[..] };
                writeln!(out, "{}", shown.join("\n"))?;
                out.flush()?;
            }
            Err(why) => notes.push(format!("{}: {why}, so it has no means.", run.name)),
        }
    }
    if is_short {
        notes.push(
            "Integer and floating-point groups have no rows, because there are too few of one kind."
                .into(),
        );
    }
    // Not between the rows, because they are one table.
    if !notes.is_empty() {
        writeln!(out, "\n{}", notes.join("\n"))?;
    }
    Ok(out.flush()?)
}

/// The means at both levels. None if something is wrong: what that is could say too much.
fn totals(list: &List, [start, run]: [&Measured; 2]) -> Option<[Totals; 2]> {
    match Comparison::of(list, start, run, vec![]).ok()?.totals {
        [Some(speed), Some(size)] => Some([speed, size]),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
