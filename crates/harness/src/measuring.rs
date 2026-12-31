//! Measures the submissions of an optimization on its list of programs, against the accepted
//! rules. `programs::measure` compiles and runs, and [`Trials`] has both sets of rules. What
//! comes out goes into the log, and [`shown`] makes the answer for the author of it.
use std::{
    path::Path,
    sync::{Mutex, PoisonError},
    thread,
    time::Duration,
};

use model::TargetModel;
use programs::measure::{
    self, Arithmetic, Changed, Comparison, List, Measure, Measured, Outcome, Problem, Ratios,
};

use crate::{
    compiler::{Compiler, Failed, Side, Trials, Which, unsupported},
    log::{
        ChangedFiles, ComparedGroup, ComparedProgram, ComparedRules, CompilerNote, LevelRatios,
        MeanRatios, MeasuringTimes, ProgramFailure, ProgramProblem, ProgramResult, milliseconds,
    },
    proved::{Rules, set_of},
    texts::{answer as text, fill},
    tools::{ChangedCount, Means, MeasuredChange, MeasuredProgram, OldNew},
};

/// The results of all programs, in the folder of the optimization. It has only hashes and
/// numbers.
const RESULTS: &str = "measured.txt";

/// How often [`Measurer::start`] looks whether LLVM is built.
const PAUSE: Duration = Duration::from_millis(200);

/// What an optimization needs to measure its submissions.
#[derive(Clone)]
pub struct Measuring {
    pub compiler: Compiler,
    /// It never changes. [`crate::Options::versions`] names the version of the programs.
    pub list: List,
}

impl Measuring {
    /// How the log names the programs.
    pub fn names(&self) -> Vec<String> {
        let groups = self.list.groups.iter().flat_map(|group| {
            let programs = group.programs.iter();
            programs.map(|program| format!("{}/{}", group.name, program.name))
        });
        let others = self.list.others.iter().map(|program| program.name.clone());
        groups.chain(others).collect()
    }
}

/// Measures for one optimization, in this program.
pub struct Measurer<'m> {
    measure: Measure<'m>,
    list: List,
    /// The last result of accepted rules, and what it belongs to. The machine, the programs
    /// and the settings are always those of this value.
    accepted: Mutex<Option<((Which, u64), Measured)>>,
    /// Why the stored results of an earlier program could not be used.
    problem: Option<String>,
}

impl<'m> Measurer<'m> {
    /// `folder` is that of the optimization, which nobody else has open.
    pub fn new(
        model: &'m TargetModel<'m>,
        folder: &Path,
        measuring: &Measuring,
    ) -> Result<Self, String> {
        let measure = Measure::new(model.machine, model.abi)?.with_syntax(&model.syntax);
        let (measure, problem) = measure.with_file(&folder.join(RESULTS))?;
        Ok(Self {
            measure,
            list: measuring.list.clone(),
            accepted: Mutex::default(),
            problem,
        })
    }

    /// Before an optimization starts: builds LLVM, and measures these rules. An error if not
    /// every program passes.
    pub fn start(
        &self,
        trials: &Trials,
        rules: &Rules,
        notes: &mut Vec<CompilerNote>,
    ) -> Result<(), String> {
        let set = set_of(&rules.marked());
        let side = loop {
            match trials.accepted((&set, rules.version()), notes) {
                Ok(Some(side)) => break side,
                // The next question starts the build for these rules.
                Ok(None) | Err(Failed::BuildAgain(_)) => thread::sleep(PAUSE),
                Err(
                    Failed::Agent(why)
                    | Failed::Tool(why)
                    | Failed::Build(why)
                    | Failed::WrongResult { why, .. },
                ) => return Err(format!("there is no compiler for the measurements: {why}")),
            }
        };
        let (measured, _) = self.accepted(&side)?;
        let failures: Vec<_> = measured.failures().map(|failure| &*failure.text).collect();
        match failures.is_empty() {
            true => Ok(()),
            false => Err(format!(
                "an optimization needs rules with which all programs pass:\n{}{}",
                failures.join("\n"),
                missing_functions(&side).concat()
            )),
        }
    }

    /// The numbers of the accepted rules, and how long that took now.
    fn accepted(&self, side: &Side) -> Result<(Measured, Duration), String> {
        // It stays locked, so that nobody measures the same twice. After a crash, what is in
        // it is still complete.
        let accepted = self.accepted.lock();
        let mut accepted = accepted.unwrap_or_else(PoisonError::into_inner);
        if let Some((key, measured)) = &*accepted
            && *key == side.key()
        {
            return Ok((measured.clone().stored(), Duration::ZERO));
        }
        *accepted = None;
        let measured = self.measure(side)?;
        *accepted = Some((side.key(), measured.clone()));
        let time = measured.time;
        Ok((measured, time))
    }

    /// An error if real time stopped a part of it, because that is no result.
    fn measure(&self, side: &Side) -> Result<Measured, String> {
        let measured = self.measure.measure(&self.list, &side.rules())?;
        match measured.stopped() {
            Some(why) => Err(format!("a measurement was stopped: {why}")),
            None => Ok(measured),
        }
    }

    /// Measures both sides, which [`Trials::sides`] has prepared in this time.
    pub fn compare(
        &self,
        [old, new]: &[Side; 2],
        version: u64,
        prepare: Duration,
    ) -> Result<ComparedRules, String> {
        let warnings = [old, new].map(Side::warning);
        let mut notes: Vec<_> = warnings.iter().flatten().map(ToString::to_string).collect();
        notes.dedup();
        let has_unneeded_classes = !notes.is_empty();
        if let Some(problem) = &self.problem {
            notes.push(format!("the stored results were not used: {problem}"));
        }
        notes.extend(missing_functions(new));
        // One after the other, so that a file that both sets make runs only once.
        let (before, accepted) = self.accepted(old)?;
        let after = self.measure(new)?;
        let comparison = Comparison::of(&self.list, &before, &after, notes)?;
        let times = MeasuringTimes {
            prepare: milliseconds(prepare),
            accepted: milliseconds(accepted),
            submission: milliseconds(after.time),
        };
        logged(comparison, version, has_unneeded_classes, times)
    }
}

/// The library functions that do not compile. A program that needs one cannot be linked.
fn missing_functions(side: &Side) -> Vec<String> {
    let failed = side.failed().iter();
    failed
        .map(|(name, error)| format!("\nthe library function {name} does not compile: {error}"))
        .collect()
}

fn logged(
    comparison: Comparison,
    version: u64,
    has_unneeded_classes: bool,
    milliseconds: MeasuringTimes,
) -> Result<ComparedRules, String> {
    let programs = comparison.programs.iter().map(|program| {
        let level = |level: usize| -> Result<_, String> {
            Ok([result(&program.old[level])?, result(&program.new[level])?])
        };
        Ok(ComparedProgram {
            name: program.name.clone(),
            group: program.group,
            levels: [level(0)?, level(1)?],
        })
    });
    let groups = comparison.groups.iter().map(|group| ComparedGroup {
        name: group.name.clone(),
        is_floating_point: group.arithmetic == Arithmetic::FloatingPoint,
        levels: group.levels.map(|level| level.map(ratios)),
    });
    let totals = comparison.totals.each_ref().map(|totals| {
        totals.as_ref().map(|totals| MeanRatios {
            integer: totals.integer.map(ratios),
            floating_point: totals.floating_point.map(ratios),
            all: totals.all.map(ratios),
        })
    });
    let [first, second] = comparison.changed;
    let changed = [first, second, comparison.changed_together];
    Ok(ComparedRules {
        version,
        programs: programs.collect::<Result<_, String>>()?,
        groups: groups.collect(),
        totals,
        changed: changed.map(|changed: Changed| ChangedFiles {
            files: changed.files,
            compared: changed.compared,
            groups: changed.groups,
        }),
        has_unneeded_classes,
        notes: comparison.notes,
        ran: comparison.ran,
        stored: comparison.stored,
        milliseconds,
    })
}

fn result(outcome: &Outcome) -> Result<ProgramResult, String> {
    let numbers = outcome.as_ref().and_then(measure::Linked::numbers);
    let failure = match numbers {
        Ok((size, cost)) => {
            return Ok(ProgramResult::Numbers {
                cycles: cost.cycles,
                instructions: cost.steps,
                bytes: size as u64,
            });
        }
        Err(failure) => failure,
    };
    let problem = match failure.problem {
        Problem::NotBuilt => ProgramProblem::NotBuilt,
        Problem::TooLong => ProgramProblem::TooLong,
        Problem::WrongResult => ProgramProblem::WrongResult,
        Problem::NoNumbers => ProgramProblem::NoNumbers,
        Problem::Stopped => return Err(format!("this is no result: {}", failure.text)),
    };
    let why = failure.text.clone();
    Ok(ProgramResult::Failed { problem, why })
}

fn ratios(ratios: Ratios) -> LevelRatios {
    LevelRatios {
        cycles: ratios.cycles,
        bytes: ratios.size,
    }
}

/// What the author sees: first what failed. No path and no time of a computer.
pub fn shown(compared: &ComparedRules) -> MeasuredChange {
    let failures = compared.failures();
    let failed = failures.iter().map(shown_failure).collect();
    let row = |of: String, levels: [Option<LevelRatios>; 2]| {
        let [speed, size] = levels;
        Means {
            of,
            cycles_at_o2: speed.map(|ratios| rounded(ratios.cycles)),
            bytes_at_os: size.map(|ratios| rounded(ratios.bytes)),
            cycles_at_os: size.map(|ratios| rounded(ratios.cycles)),
            bytes_at_o2: speed.map(|ratios| rounded(ratios.bytes)),
        }
    };
    let kinds: [(&str, fn(&MeanRatios) -> Option<LevelRatios>); 3] = [
        ("integer groups", |means| means.integer),
        ("floating-point groups", |means| means.floating_point),
        ("all groups", |means| means.all),
    ];
    let totals = kinds.into_iter().map(|(name, mean)| {
        let levels = compared.totals.map(|totals| totals.as_ref().and_then(mean));
        row(text(name).into(), levels)
    });
    let is_there = |means: &Means| means.cycles_at_o2.is_some() || means.bytes_at_os.is_some();
    let groups = compared.groups.iter();
    let programs = compared.programs.iter().map(|program| {
        let numbers = |level: usize, number: fn(&ProgramResult) -> Option<u64>| {
            let [old, new] = &program.levels[level];
            OldNew(number(old), number(new))
        };
        MeasuredProgram {
            program: program.name.clone(),
            group: program
                .group
                .map(|index| compared.groups[index].name.clone()),
            cycles_at_o2: numbers(0, cycles),
            bytes_at_os: numbers(1, bytes),
            cycles_at_os: numbers(1, cycles),
            bytes_at_o2: numbers(0, bytes),
        }
    });
    let [at_o2, at_os, _] = compared.changed.map(|changed| ChangedCount {
        changed: changed.files,
        of: changed.compared,
        in_groups: changed.groups,
    });
    let has_change = compared.changed.iter().any(|changed| changed.files > 0);
    let notes = [
        (!failures.is_empty()).then(|| text("no total")),
        (compared.groups.is_empty()).then(|| text("no groups")),
        (!has_change && failures.is_empty()).then(|| text("nothing changed")),
        compared
            .has_unneeded_classes
            .then(|| text("other registers")),
    ];
    MeasuredChange {
        failed,
        totals: totals.filter(is_there).collect(),
        groups: groups.map(|g| row(g.name.clone(), g.levels)).collect(),
        programs: programs.collect(),
        changed_files_at_o2: at_o2,
        changed_files_at_os: at_os,
        notes: notes.into_iter().flatten().collect(),
    }
}

fn shown_failure(failure: &ProgramFailure) -> String {
    let rules = match failure.is_new {
        true => "with the submission",
        false => "with the accepted rules",
    };
    let problem = match failure.problem {
        ProgramProblem::NotBuilt => "program not built",
        ProgramProblem::TooLong => "program too long",
        ProgramProblem::WrongResult => "program wrong",
        ProgramProblem::NoNumbers => "program without numbers",
    };
    let mut shown = fill(
        "program failed",
        &[
            ("program", &failure.program),
            ("level", &failure.level),
            ("rules", &text(rules)),
            ("problem", &text(problem)),
        ],
    );
    // Only clear errors about the rules, and without paths.
    if failure.problem == ProgramProblem::NotBuilt
        && let Some(errors) = unsupported(failure.why)
    {
        shown += &format!(": {errors}");
    }
    shown
}

fn cycles(result: &ProgramResult) -> Option<u64> {
    match result {
        ProgramResult::Numbers { cycles, .. } => Some(*cycles),
        ProgramResult::Failed { .. } => None,
    }
}

fn bytes(result: &ProgramResult) -> Option<u64> {
    match result {
        ProgramResult::Numbers { bytes, .. } => Some(*bytes),
        ProgramResult::Failed { .. } => None,
    }
}

/// Enough digits for an LLM. Nothing decides with this.
fn rounded(ratio: f64) -> f64 {
    (ratio * 1e6).round() / 1e6
}
