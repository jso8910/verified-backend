//! `vb hidden-half`: how much better the rules of some runs are than those of the start, on the
//! hidden half of the benchmark. It calls no LLM. docs/testing.md explains it.
//!
//! **Only the means over all, integer and floating-point groups may leave this program:** no name
//! of a hidden program or group, no number of a single one, and nothing that either could be
//! worked out from. So it measures all programs of the benchmark, before it opens the secret
//! file. Until then, nothing that it does, writes or prints can depend on which ones are hidden.
//! After that, it only calculates, and all errors are fixed texts.
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    panic,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::Duration,
};

use anyhow::{Context, Error, Result, anyhow, bail, ensure};
use cli::{
    benchmark::{self, LIST},
    generate::read_rules,
    rule_files::RuleSource,
    secret::{
        self, HASH, ensure_locked, open_and_lock, pairs_of, permissions, read_halves, sha256,
    },
    unseen::Scope,
};
use harness::{Compiler, Trials, built_with};
use model::TargetModel;
use programs::{
    measure::{Arithmetic, Comparison, List, Measure, Measured, Problem, Rules, Totals},
    prevent_core_dumps,
};
use proofs::Allowed;
use rules::RuleSet;

use super::{
    compare::{HEADER, build_name, check_library, rows, take_folder, versions},
    optimization::{ROOT, VISIBLE, programs_of, same_llvm},
    run::built_from,
};

mod private;

pub const COMMAND: &str = "hidden-half";

const TEST_FOLDER: &str = "--test-folder";

/// Where the compilers are, and the folder in memory.
const FOLDER: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/hidden-half");

/// The public list of all openings. It is not in `tests`, because then `vb` would count as
/// built from changed files after the first one.
const OPENINGS: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../docs/hidden-half-openings.txt"
);

/// How often it looks whether the secret file can be read.
const PAUSE: Duration = Duration::from_millis(200);

/// With fewer groups, a mean says too much about a single one.
const FEWEST_GROUPS: usize = 3;

/// 0.1 % is enough to compare runs, and less to calculate with.
const DIGITS: usize = 3;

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
    secret: PathBuf,
    /// The public hash of the secret file.
    hash: PathBuf,
    visible: PathBuf,
    openings: PathBuf,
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

impl Options {
    pub fn parse(arguments: &[&str]) -> Result<Self, String> {
        let (test_folder, sets) = match arguments {
            [TEST_FOLDER, folder, sets @ ..] => (Some(folder.into()), sets),
            sets => (None, sets),
        };
        let sets = versions(sets)?;
        if sets.len() < 2 {
            return Err("there is nothing to compare with the first rules".into());
        }
        // Each name is a word in the log of openings, and a cell in a table.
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
            None => Files::real(isa)?,
        };
        let commit = built_from().context("nobody knows the commit that vb was built from")?;
        ensure!(
            !commit.is_changed || self.test_folder.is_some(),
            "vb was built from files that are not committed, so nobody could repeat this"
        );
        same_llvm(Path::new(ROOT)).map_err(Error::msg)?;
        let read = |source: &RuleSource| Ok(read_rules(scope, model, source, isa)?.0);
        let compiler = |folder: &Path| {
            let build = build_name(isa, COMMAND)?;
            Compiler::of_run(folder, &build, machine_number).map_err(Error::msg)
        };
        self.measure(scope, model, (read, compiler), (&files, &commit.hash))
    }

    /// `read` gives the rules from a folder, and `compiler` the one for the files in a folder.
    /// Tests have others.
    fn measure(
        &self,
        scope: &Scope<'_>,
        model: &TargetModel,
        (read, compiler): (
            impl Fn(&RuleSource) -> Result<RuleSet>,
            impl FnOnce(&Path) -> Result<Compiler>,
        ),
        (files, commit): (&Files, &str),
    ) -> Result<String> {
        // All that can fail without the secret file comes before it is open.
        let public = Public::read(files)?;
        ensure_locked(&files.secret)?;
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
                rules: read(&source)?,
                hash: sha256(&scope.read(&source.file(model))?),
            })
        });
        let sets = sets.collect::<Result<Vec<_>>>()?;

        let all = benchmark::all(&files.list).map_err(Error::msg)?;
        // Why a program cannot work on this ISA is public, but how many of them would not be.
        let (list, _) = programs_of(model, &all, &[], &memory.join("host")).map_err(Error::msg)?;
        let compiler = compiler(&folder)?;
        let abi = compiler.abi(model);
        // **Never with a file for the results.**
        let measure = Measure::new(model.machine, &abi).map_err(Error::msg)?;
        // `false`: at the limit of combining steps, it goes on, as the compiler of a user does.
        let trials = Trials::new(model, folder.join("compiler"), compiler, false);
        let mut results = vec![];
        for (version, set) in (0..).zip(&sets) {
            let name = &set.name;
            eprintln!("{name}: builds the compiler");
            let side = built_with(&trials, (&set.rules, version), &mut vec![]);
            let side = side.map_err(Error::msg)?;
            if let Some(warning) = side.warning() {
                eprintln!("{name}: {warning}");
            }
            check_library(name, side.failed())?;
            eprintln!("{name}: compiles and runs all programs");
            let result =
                results_of(&measure, &list, side.rules(), &memory).with_context(|| name.clone())?;
            results.push((name, result));
        }
        let (start, runs) = results.split_first().expect("there are at least two");
        let (start, Some(reference)) = start else {
            bail!("{}: {FAILED}. Nothing was opened", start.0);
        };
        ensure!(
            runs.iter().any(|(_, result)| result.is_some()),
            "every run: {FAILED}. Nothing was opened"
        );

        let (secret, log) = (&files.secret, &public.openings);
        eprintln!(
            "All programs are measured. To open the hidden half once, type:\n\
             chmod 400 {}",
            secret.display()
        );
        while permissions(secret)? == 0 {
            thread::sleep(PAUSE);
        }
        // From here on, no error may have a name or a number.
        panic::set_hook(Box::new(|_| {
            eprintln!("The command failed after it had opened the hidden half");
        }));
        // First of all in the log, in case that something kills this program. If that fails, the
        // file gets locked too.
        let logged = log_opening(log, commit, &model.machine.name, &sets);
        let file = open_and_lock(secret)?;
        logged?;
        let hidden = public.hidden(file, secret)?;
        table(&list, &hidden, (start, reference), runs)
    }
}

/// Stands after the name of a run.
const FAILED: &str = "a program of the benchmark failed or gave a wrong result, so there are no \
                      means";

impl Files {
    fn real(isa: &str) -> Result<Self> {
        Ok(Self {
            list: LIST.to_owned(),
            secret: secret::secret_path()?,
            hash: HASH.into(),
            visible: VISIBLE.into(),
            openings: OPENINGS.into(),
            folder: Path::new(FOLDER).join(isa),
        })
    }

    fn in_test_folder(folder: &Path) -> Result<Self> {
        Ok(Self {
            list: fs::read_to_string(folder.join("benchmark.txt"))?,
            secret: folder.join("secret/half.txt"),
            hash: folder.join("half.sha256"),
            visible: folder.join("visible-half.txt"),
            openings: folder.join("openings.txt"),
            folder: folder.join("files"),
        })
    }
}

/// What is known about the two halves without the secret file.
struct Public<'f> {
    pairs: Vec<benchmark::Pair<'f>>,
    hash: String,
    /// The names of the visible groups, sorted.
    visible: Vec<String>,
    /// Gets a line for each opening.
    openings: File,
}

impl<'f> Public<'f> {
    fn read(files: &'f Files) -> Result<Self> {
        let read =
            |path: &Path| fs::read_to_string(path).with_context(|| path.display().to_string());
        let visible = read(&files.visible)?;
        benchmark::visible(&files.list, &visible)
            .map_err(|error| anyhow!("{}: {error}", files.visible.display()))?;
        let names = visible.lines().map(str::trim_end);
        let names = names.filter(|line| !line.is_empty() && !line.starts_with('#'));
        let mut visible: Vec<_> = names.map(str::to_owned).collect();
        visible.sort();
        let openings = OpenOptions::new().append(true).open(&files.openings);
        Ok(Self {
            pairs: pairs_of(&files.list)?,
            hash: read(&files.hash)?,
            visible,
            openings: openings.with_context(|| files.openings.display().to_string())?,
        })
    }

    /// The names of the hidden groups.
    fn hidden(&self, file: File, path: &Path) -> Result<Vec<String>> {
        let [hidden, mut visible] = read_halves(file, path, &self.hash, &self.pairs)?;
        visible.sort();
        ensure!(
            visible == self.visible,
            "the visible half is not the one of the public list"
        );
        Ok(hidden)
    }
}

/// Measures all programs with one set of rules. None if one of them failed.
fn results_of(
    measure: &Measure,
    list: &List,
    rules: Rules,
    memory: &Path,
) -> Result<Option<Measured>> {
    // A new one each time, so that no set of rules gets a file from another.
    let folder = memory.join("measured");
    let tools = rules.tools.in_directory(folder.clone());
    let tools = tools.map_err(Error::msg)?;
    let measured = measure.measure(list, &Rules { tools, ..rules });
    let measured = measured.map_err(Error::msg)?;
    fs::remove_dir_all(folder)?;
    let problems = measured.failures().map(|(_, _, failure)| failure.problem);
    let problems: Vec<_> = problems.collect();
    ensure!(
        !problems.contains(&Problem::Stopped),
        "a time limit or something else stopped a program, which says nothing about the rules. \
         Nothing was opened, so this can start again"
    );
    Ok(problems.is_empty().then_some(measured))
}

/// Writes the line about this opening, and waits until it is on the disk.
fn log_opening(mut log: &File, commit: &str, isa: &str, sets: &[Set]) -> Result<()> {
    let time = Command::new("date").args(["-u", "+%FT%TZ"]).output()?;
    let time = String::from_utf8(time.stdout)?;
    let sets = sets.iter().map(|set| format!(" {}={}", set.name, set.hash));
    let sets: String = sets.collect();
    writeln!(log, "{} commit={commit} isa={isa}{sets}", time.trim_end())?;
    log.sync_all()?;
    Ok(())
}

/// The means over the hidden groups. Its errors say nothing about them.
fn table(
    list: &List,
    hidden: &[String],
    (start, reference): (&str, &Measured),
    runs: &[(&String, Option<Measured>)],
) -> Result<String> {
    let mut text = format!(
        "Geometric means over the hidden groups, divided by {start} (below 1 is better):\n\n\
         {HEADER}\n"
    );
    let mut notes = String::new();
    let mut is_short = false;
    for (name, measured) in runs {
        let Some(measured) = measured else {
            notes.push_str(&format!("{name}: {FAILED}.\n"));
            continue;
        };
        let (kinds, totals) = totals(list, hidden, [reference, measured])
            .context("the hidden groups cannot be compared")?;
        let few = |count: usize| (1..FEWEST_GROUPS).contains(&count);
        ensure!(
            kinds.iter().sum::<usize>() >= FEWEST_GROUPS,
            "there are too few hidden groups for a mean"
        );
        // From the mean over all groups and that of one kind, anybody can work out the other.
        let rows = rows(name, totals.each_ref(), DIGITS);
        let shown = match kinds.into_iter().any(few) {
            true => &rows[..1],
            false => &rows[..],
        };
        is_short |= shown.len() < rows.len();
        shown
            .iter()
            .for_each(|row| text.push_str(&format!("{row}\n")));
    }
    if is_short {
        notes.push_str(
            "Integer and floating-point groups have no rows, because there are too few of one \
             kind.\n",
        );
    }
    if !notes.is_empty() {
        text.push_str(&format!("\n{notes}"));
    }
    Ok(text)
}

/// How many integer and floating-point groups count, and the means at both levels. None if
/// something is wrong: what that is could say too much.
fn totals(
    list: &List,
    hidden: &[String],
    both: [&Measured; 2],
) -> Option<([usize; 2], [Totals; 2])> {
    let (list, both) = list.only_groups(hidden, &both.map(Clone::clone)).ok()?;
    let comparison = Comparison::of(&list, &both[0], &both[1], vec![]).ok()?;
    let [Some(speed), Some(size)] = comparison.totals else {
        return None;
    };
    let count = |kind| list.groups.iter().filter(|g| g.arithmetic == kind).count();
    let kinds = [Arithmetic::Integer, Arithmetic::FloatingPoint].map(count);
    Some((kinds, [speed, size]))
}

#[cfg(test)]
mod tests;
