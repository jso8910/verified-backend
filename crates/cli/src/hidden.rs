//! `vb hidden-half`: how much better the rules of some runs are than those of the start, on the
//! hidden half of the benchmark. It calls no LLM. docs/testing.md explains it.
//!
//! The two public lists say which half this is, so this never opens the secret file. **Only the
//! means over all, integer and floating-point groups may leave this program:** no name of a
//! hidden program or group, and nothing about a single one. So its files are in a folder in
//! memory, and as soon as it works with hidden programs, all errors are fixed texts.
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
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
use harness::{Compiler, Side, Trials, built_with};
use model::TargetModel;
use programs::{
    PROGRAMS,
    measure::{Arithmetic, Comparison, List, Measure, Measured, Rules, Totals},
    prevent_core_dumps,
};
use proofs::Allowed;
use rules::RuleSet;

use super::{
    compare::{HEADER, build_name, check_library, failures, rows, sha256, take_folder, versions},
    optimization::{ROOT, VISIBLE, programs_of, same_llvm},
    run::built_from,
};

mod private;

pub const COMMAND: &str = "hidden-half";

/// Without this word, the command does not start with the real lists.
const ONCE: &str = "once";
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

/// Stands after the name of a run, and says nothing about the program.
const FAILED: &str = "a program failed, gave a wrong result or was stopped";

#[derive(Debug, PartialEq)]
pub struct Options {
    /// Has invented files instead of the real ones.
    test_folder: Option<PathBuf>,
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
}

/// The rules of one run.
struct Set {
    name: String,
    rules: RuleSet,
    /// The SHA-256 of their file.
    hash: String,
}

/// What depends on the real LLVM. Tests have others.
struct Parts<R, C, S> {
    /// Gives the rules from a folder.
    read: R,
    /// Gives the compiler for the files in a folder.
    compiler: C,
    /// Gives a list with one public program. The folder is for files.
    small: S,
}

impl Options {
    pub fn parse(arguments: &[&str]) -> Result<Self, String> {
        let (test_folder, sets) = match arguments {
            [ONCE, sets @ ..] => (None, sets),
            [TEST_FOLDER, folder, sets @ ..] => (Some(folder.into()), sets),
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
            None => Ok(Self { test_folder, sets }),
        }
    }

    /// Gives the means. The process can start again from the beginning, see [`private::enter`].
    pub fn run(
        &self,
        scope: &Scope<'_>,
        model: &TargetModel,
        machine_number: u16,
    ) -> Result<String> {
        let isa = &model.machine.name;
        let files = match &self.test_folder {
            Some(folder) => Files::in_test_folder(folder)?,
            None => Files::real(isa),
        };
        let commit = built_from().context("nobody knows the commit that vb was built from")?;
        ensure!(
            !commit.is_changed || self.test_folder.is_some(),
            "vb was built from files that are not committed, so nobody could repeat this"
        );
        same_llvm(Path::new(ROOT)).map_err(Error::msg)?;
        let parts = Parts {
            read: |source: &RuleSource| Ok(read_rules(scope, model, source, isa)?.0),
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
            impl FnOnce(&Path) -> Result<Compiler>,
            impl FnOnce(&Path) -> Result<List>,
        >,
        (files, commit): (&Files, &str),
    ) -> Result<String> {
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
        ensure!(
            prevent_core_dumps(),
            "the limit of core dumps could not be changed"
        );
        let (folder, _lock) = take_folder(&files.folder, &["compiler"])?;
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
            let measured = results_of(&measure, &small, side.rules(), &memory.join("small"))?;
            let failures = failures(name, &measured);
            ensure!(failures.is_empty(), "{}", failures.join("\n"));
        }

        write_log(&log, commit, &model.machine.name, &sets)
            .with_context(|| files.log.display().to_string())?;
        // From here on, no error may have a name or a number.
        panic::set_hook(Box::new(|_| {
            eprintln!("The command failed while it measured the hidden half");
        }));
        // Why some of them cannot work on this ISA is not said either.
        let list = programs_of(model, &hidden, &[], &memory.join("host"));
        let Ok((list, _)) = list else {
            bail!("the programs of the hidden half cannot be read");
        };
        means(&list, &sets, |set| {
            let side: Side = build(set)?;
            eprintln!("{}: compiles and runs the hidden programs", set.name);
            results_of(&measure, &list, side.rules(), &memory.join("measured"))
        })
    }
}

impl Files {
    fn real(isa: &str) -> Self {
        Self {
            list: LIST.to_owned(),
            visible: VISIBLE.into(),
            log: LOG.into(),
            folder: Path::new(FOLDER).join(isa),
        }
    }

    fn in_test_folder(folder: &Path) -> Result<Self> {
        Ok(Self {
            list: fs::read_to_string(folder.join("benchmark.txt"))?,
            visible: folder.join("visible-half.txt"),
            log: folder.join("measurements.txt"),
            folder: folder.join("files"),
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

/// The table for the hidden groups in the list. The first of the sets is the start. Its errors
/// say nothing about a program, and not why `results` failed.
fn means(
    list: &List,
    sets: &[Set],
    mut results: impl FnMut(&Set) -> Result<Measured>,
) -> Result<String> {
    let kinds = [Arithmetic::Integer, Arithmetic::FloatingPoint];
    let kinds = kinds.map(|kind| list.groups.iter().filter(|g| g.arithmetic == kind).count());
    ensure!(
        kinds.iter().sum::<usize>() >= FEWEST_GROUPS,
        "there are too few hidden groups for a mean"
    );
    // From the mean over all groups and that of one kind, anybody can work out the other.
    let is_short = kinds.iter().any(|count| (1..FEWEST_GROUPS).contains(count));

    let (start, runs) = sets.split_first().expect("there are at least two");
    let mut results = |set: &Set| {
        let measured = results(set).map_err(|_| anyhow!("{}: cannot be measured", set.name))?;
        let has_failed = measured.failures().next().is_some();
        Ok::<_, Error>((!has_failed).then_some(measured))
    };
    let Some(reference) = results(start)? else {
        bail!("{}: {FAILED}, so no run can have means", start.name);
    };
    let (mut table, mut notes) = (String::new(), String::new());
    for run in runs {
        let Some(measured) = results(run)? else {
            notes.push_str(&format!("{}: {FAILED}, so it has no means.\n", run.name));
            continue;
        };
        let totals = totals(list, [&reference, &measured]);
        let totals = totals.context("the hidden groups cannot be compared")?;
        let rows = rows(&run.name, totals.each_ref(), DIGITS);
        let shown = if is_short { &rows[..1] } else { &rows[..] };
        shown
            .iter()
            .for_each(|row| table.push_str(&format!("{row}\n")));
    }
    if is_short {
        notes.push_str(
            "Integer and floating-point groups have no rows, because there are too few of one \
             kind.\n",
        );
    }
    let title = format!(
        "Geometric means over the hidden groups, divided by {} (below 1 is better):",
        start.name
    );
    let parts = [title, format!("{HEADER}\n{table}"), notes];
    let parts = parts.iter().map(|part| part.trim_end());
    let parts: Vec<_> = parts.filter(|part| !part.is_empty()).collect();
    Ok(parts.join("\n\n") + "\n")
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
