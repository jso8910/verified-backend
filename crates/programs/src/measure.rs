//! Measures linked programs, and keeps the results: a program whose file did not change does
//! not run again.
use std::{
    collections::BTreeMap,
    fmt::Debug,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant},
};

use isa_abi::Abi;
use isa_spec::machine::Machine;
use isa_spec::syntax::ResolvedSyntax;
use sim::{Exit, Options, Reason, Simulator};
use source_hash::Hash;

use source_hash::files::folder_of;

use crate::{at, check, unseen};

mod compare;
mod list;
mod mark;
mod named;
mod operations;
mod shares;
mod stored;
mod time;

pub use compare::{
    Changed, Compared, Comparison, Group, GroupMeans, List, Measured, Ratios, Totals,
};
pub use list::{
    LEVELS, Library, Linked, OMIT_FRAME_POINTER, Outcome, Program, Rules, library, library_until,
};
pub use mark::{Mark, Purpose};
pub use named::{Named, named};
pub use operations::{Function, Operation, Ran, operations};
pub use shares::{NoShares, Share, Shares, Uses, in_groups, share};
pub use time::{Finished, Time, Timed, loads_the_same, marks, uses};

/// What most of the time of a group of programs goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arithmetic {
    Integer,
    FloatingPoint,
}

/// What a program needed in the simulator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cost {
    /// Executed instructions.
    pub steps: u64,
    pub cycles: u64,
}

/// Why a program has no numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// Clang failed, or the simulator cannot load the linked file. The text says whether it is
    /// something that the rules do not support, or a crash.
    NotBuilt,
    /// The linker failed. If functions of the library are missing, only the caller knows why.
    NotLinked,
    /// It reached its limit of instructions, so nobody compared its output.
    TooLong,
    /// It ended with an error, or printed something else than it should.
    WrongResult,
    /// Nobody knows what it should print, or its size or its cycles are 0.
    NoNumbers,
    /// The compiler or the linker used up its time, or something else killed it. This says
    /// nothing about the program, so it must not become a result.
    Stopped,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub problem: Problem,
    /// It can have paths of this computer.
    pub text: String,
}

impl Failure {
    fn new(problem: Problem, text: impl Into<String>) -> Self {
        let text = text.into();
        Self { problem, text }
    }
}

/// The answer about one linked file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    /// Whether the cost comes from an earlier run of exactly this file.
    pub was_stored: bool,
    pub cost: Result<Cost, Failure>,
}

/// A run that passed its check.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Stored {
    /// The hash of what the program printed.
    output: String,
    cost: Cost,
}

/// Runs that passed their check, by [`key`], for any number of machines.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Results(BTreeMap<String, Stored>);

/// After this time, the next new result also saves the file. So a crash loses only the results
/// since the last save, and the programs that were running. A result that comes earlier than
/// this waits for the next one, which can take as long as the longest program.
pub const SAVE_EVERY: Duration = Duration::from_secs(30);

/// The file of [`Measure::with_file`].
struct SavedFile {
    path: PathBuf,
    /// When it was written, or when that failed.
    last: Instant,
}

/// Runs linked programs of one machine and ABI.
///
/// The simulator and the keys of the results come from the same machine and ABI, so a result
/// is never used for another machine.
pub struct Measure<'a> {
    simulator: Simulator<'a>,
    /// The part of each key that does not depend on the program.
    fixed: String,
    /// Never locked while a program runs.
    results: Mutex<Results>,
    /// Locked while it is written, so that an older version never replaces a newer one.
    file: Option<Mutex<SavedFile>>,
    save_every: Duration,
}

impl<'a> Measure<'a> {
    /// Keeps the results in memory. Fails if the machine or the ABI is not valid.
    pub fn new(machine: &'a Machine, abi: &Abi) -> Result<Self, String> {
        Ok(Self {
            simulator: Simulator::new(machine, abi)?,
            fixed: fixed(env!("VB_SIMULATOR"), cfg!(debug_assertions), machine, abi),
            results: Mutex::default(),
            file: None,
            save_every: SAVE_EVERY,
        })
    }

    /// Like [`Simulator::with_syntax`].
    pub fn with_syntax(self, syntax: &'a ResolvedSyntax<'a>) -> Self {
        Self {
            simulator: self.simulator.with_syntax(syntax),
            ..self
        }
    }

    /// With results of earlier runs. Those for another machine stay, but do not count.
    pub fn with_results(self, results: Results) -> Self {
        Self {
            results: Mutex::new(results),
            ..self
        }
    }

    /// Also keeps the results in a file, one for each run of the harness (Q379), and starts
    /// with those that are in it. If it cannot be read completely, nothing in it is used, and
    /// the second value says why. The next [`Self::save`] replaces it. Fails if its folder
    /// does not exist.
    ///
    /// **Only one `Measure` may have the file at a time,** also in other processes. The file
    /// is always complete, but the last one that saves it wins, and results of the others are
    /// lost. That gives no wrong number, and costs time.
    ///
    /// **Never call this for the hidden half of the benchmark.** The file has the cycles of
    /// single programs, and these must not exist anywhere before the last run (Q284). **Not
    /// calling it is not enough,** so `vb hidden-half` does more:
    /// - The folders of [`Rules::tools`] keep object files and linked files, and their names
    ///   have those of the programs. So does the folder that [`named`] gets, with the programs
    ///   that it runs on this machine. They must be deleted, also after an error or a panic.
    /// - [`Comparison`], also with `{:?}`, has the names, the ratios and the errors of single
    ///   programs, the numbers of changed files and groups, the counts of runs, and the time.
    ///   Only the means over all, integer and floating-point groups may be shown.
    pub fn with_file(self, path: &Path) -> Result<(Self, Option<String>), String> {
        // Otherwise nothing could be written into a protected folder.
        unseen::comment(path)?;
        if !folder_of(path).is_dir() {
            return Err(at(path, "its folder does not exist"));
        }
        let (results, problem) = match Results::read(path) {
            Ok(results) => (results, None),
            Err(error) => (Results::default(), Some(error)),
        };
        let file = Some(Mutex::new(SavedFile {
            path: path.to_owned(),
            last: Instant::now(),
        }));
        let measure = Self { file, ..self }.with_results(results);
        Ok((measure, problem))
    }

    /// Saves the file after another time than [`SAVE_EVERY`].
    pub fn saving_every(self, save_every: Duration) -> Self {
        Self { save_every, ..self }
    }

    /// Writes the file of [`Self::with_file`], if there is one. [`Self::compare`] does it.
    pub fn save(&self) -> Result<(), String> {
        let Some(file) = &self.file else {
            return Ok(());
        };
        self.save_to(&mut file.lock().unwrap())
    }

    fn save_to(&self, file: &mut SavedFile) -> Result<(), String> {
        let written = self.results().write(&file.path);
        file.last = Instant::now();
        written
    }

    /// Saves the file if that was long ago, and if no other thread is doing it.
    fn save_sometimes(&self) {
        if let Some(Ok(mut file)) = self.file.as_ref().map(Mutex::try_lock)
            && file.last.elapsed() >= self.save_every
        {
            // Whoever calls `save` at the end gets the error.
            let _ = self.save_to(&mut file);
        }
    }

    pub fn results(&self) -> Results {
        self.results.lock().unwrap().clone()
    }

    /// Runs a linked program, unless the result is known. `expected` is as for [`check`].
    /// Only a run that passes this check is stored, so also none that a limit stopped. A new
    /// result also saves the file of [`Self::with_file`], if that was long ago.
    pub fn run(
        &self,
        file: &[u8],
        options: Options,
        expected: Option<&Result<Vec<u8>, String>>,
    ) -> Run {
        let key = key(&self.fixed, file, options);
        let known = self.results.lock().unwrap().0.get(&key).cloned();
        // With another expected output, the program runs again, so that the check itself
        // says what is wrong.
        let is_expected = |stored: &Stored| match expected {
            None => true,
            Some(Ok(output)) => hash_of(&[output]) == stored.output,
            Some(Err(_)) => false,
        };
        if let Some(stored) = known.filter(is_expected) {
            return Run {
                was_stored: true,
                cost: Ok(stored.cost),
            };
        }
        let cost = self.run_now(file, options, expected).map(|stored| {
            let cost = stored.cost;
            self.results.lock().unwrap().0.insert(key, stored);
            self.save_sometimes();
            cost
        });
        Run {
            was_stored: false,
            cost,
        }
    }

    fn run_now(
        &self,
        file: &[u8],
        options: Options,
        expected: Option<&Result<Vec<u8>, String>>,
    ) -> Result<Stored, Failure> {
        let (_, exit) = self.checked(file, options, expected)?;
        Ok(Stored {
            output: hash_of(&[&exit.output]),
            cost: Cost {
                steps: exit.steps,
                cycles: exit.cycles,
            },
        })
    }

    /// Runs a linked program, whether its result is known or not, and checks how it ended.
    fn checked(
        &self,
        file: &[u8],
        options: Options,
        expected: Option<&Result<Vec<u8>, String>>,
    ) -> Result<(sim::Program<'_>, Exit), Failure> {
        let program = self.simulator.load(file);
        let program = program.map_err(|error| Failure::new(Problem::NotBuilt, error))?;
        let exit = program.run_with(options).map_err(|failure| {
            let problem = match failure.reason {
                Reason::StepLimit => Problem::TooLong,
                _ => Problem::WrongResult,
            };
            Failure::new(problem, failure.to_string())
        })?;
        check(&exit, expected).map_err(|error| {
            let is_unknown = exit.status == 0 && matches!(expected, Some(Err(_)));
            let problem = match is_unknown {
                true => Problem::NoNumbers,
                false => Problem::WrongResult,
            };
            Failure::new(problem, error)
        })?;
        Ok((program, exit))
    }
}

/// `simulator` is the hash of its source code and of all that it uses, such as `isa-spec`.
/// The machine has the costs of its instructions.
fn fixed(simulator: &str, has_debug_assertions: bool, machine: &Machine, abi: &Abi) -> String {
    // Without them, an overflow in the simulator itself could go unnoticed.
    let checks = match has_debug_assertions {
        true => "with debug assertions",
        false => "without debug assertions",
    };
    hash_of(&[simulator, checks, &text_of(machine), &text_of(abi)])
}

/// The key of a result: all that it depends on. `file` is the whole linked file and not the
/// program's own object file, because a function of the library can change too.
fn key(fixed: &str, file: &[u8], options: Options) -> String {
    hash_of(&[fixed.as_bytes(), text_of(&options).as_bytes(), file])
}

/// Everything in a value, because its type derives `Debug`. The crate `proofs` does the same
/// in versions.rs. It is not shared: a change of `proofs` or of a crate that it uses makes all
/// stored proofs invalid.
fn text_of(value: &impl Debug) -> String {
    format!("{value:?}")
}

fn hash_of(parts: &[impl AsRef<[u8]>]) -> String {
    let mut hash = Hash::default();
    for part in parts {
        hash.add(part.as_ref());
    }
    hash.text()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_version_of_the_simulator_counts() {
        let (machine, abi) = (isa_riscv::machine(), isa_riscv::abi::ilp32());
        let now = Measure::new(&machine, &abi).unwrap().fixed;
        let version = env!("VB_SIMULATOR");
        let checks = cfg!(debug_assertions);
        assert_eq!(now, fixed(version, checks, &machine, &abi));
        assert_ne!(now, fixed("another version", checks, &machine, &abi));
        assert_ne!(now, fixed(version, !checks, &machine, &abi));
        let crates: Vec<_> = env!("VB_SIMULATOR_CRATES").split(' ').collect();
        for name in ["sim", "isa-spec", "isa-abi"] {
            assert!(crates.contains(&name), "{name}");
        }
    }
}
