//! Measures the submissions of an optimization on its list of programs, against the accepted
//! rules. `programs::measure` compiles and runs, and [`Trials`] has both sets of rules. What
//! comes out goes into the log, and [`shown`] makes the answer for the author of it.
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    thread,
    time::Duration,
};

use model::TargetModel;
use programs::measure::{
    self, Arithmetic, Changed, Comparison, Finished, List, Measure, Measured, NoShares, Outcome,
    Problem, Ratios, Shares, Timed, in_groups,
};
use rules::RuleSet;

use crate::{
    accepting::{bytes, cycles},
    compiler::{
        Compiler, Failed, SharesOf, Side, Trials, limit_of_library, not_linked, step_limit,
        stopped_function, unsupported,
    },
    log::{
        BrokenFunction, ChangedFiles, ChangedShare, ComparedGroup, ComparedProgram, ComparedRules,
        CompilerNote, LevelRatios, MeanRatios, MeasuringTimes, ProgramFailure, ProgramProblem,
        ProgramResult, milliseconds,
    },
    patterns::Patterns,
    proved::{Rules, set_of},
    texts::{answer as text, fill},
    tools::{ChangedCount, ChangedShares, Means, MeasuredChange, MeasuredProgram, OldNew},
};

/// The results of all programs, in the folder of the optimization. It has only hashes and
/// numbers.
const RESULTS: &str = "measured.txt";

/// Whoever starts an optimization sees this, with the errors of the compiler, which name the
/// programs or library functions, and the last rules.
const LIMIT_AT_START: &str = "the optimization does not start, because the \
    compiler reaches its limit of combining steps with its first rules, so some rules undo each \
    other. Those of LLVM count too";

/// How often [`built_with`] looks whether LLVM is built.
const PAUSE: Duration = Duration::from_millis(200);

/// Prepares these rules for a measurement, and waits until LLVM is built.
pub fn built_with(
    trials: &Trials,
    rules: (&RuleSet, u64),
    notes: &mut Vec<CompilerNote>,
) -> Result<Side, String> {
    loop {
        match trials.accepted(rules, notes) {
            Ok(Some(side)) => return Ok(side),
            // The next question starts the build for these rules.
            Ok(None) | Err(Failed::BuildAgain(_)) => thread::sleep(PAUSE),
            Err(
                Failed::Agent(why)
                | Failed::Tool(why)
                | Failed::Build(why)
                | Failed::WrongResult { why, .. },
            ) => return Err(format!("there is no compiler for the measurements: {why}")),
        }
    }
}

/// What an optimization needs to measure its submissions.
#[derive(Clone)]
pub struct Measuring {
    pub compiler: Compiler,
    /// It never changes. [`crate::Options::versions`] names the version of the programs.
    pub list: List,
    /// Why other programs cannot be measured on this ISA. Only for the log.
    pub left_out: Vec<String>,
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

/// Why there is no result, and all programs that failed, whatever the reason.
pub struct NoResult {
    pub why: String,
    pub failures: Vec<ProgramFailure>,
}

impl From<String> for NoResult {
    fn from(why: String) -> Self {
        let failures = vec![];
        Self { why, failures }
    }
}

/// Why there are no shares of the rules. The texts are only for the log: they name programs.
pub enum SharesFailed {
    /// This says nothing about the rules, so another try can work.
    Tool(String),
    /// The same would happen again.
    Rules(String),
}

/// The last value of its kind, and the [`Side::folder`] that it belongs to.
type Last<T> = Mutex<Option<(PathBuf, T)>>;

/// The last value, if it belongs to the same rules, build of LLVM and library functions.
fn same<T: Clone>(last: &Option<(PathBuf, T)>, side: &Side) -> Option<T> {
    let (folder, value) = last.as_ref()?;
    (folder == side.folder()).then(|| value.clone())
}

/// Measures for one optimization, in this program.
pub struct Measurer<'m> {
    measure: Measure<'m>,
    list: List,
    /// The last result of accepted rules, and what it belongs to. The machine, the programs
    /// and the settings are always those of this value.
    accepted: Last<Measured>,
    /// The programs whose shares are measured, and what they belong to.
    finished: Last<Arc<Finished>>,
    /// Whoever measures shares has this, because the background and a submission can need those
    /// of the same rules, and so the same folders.
    shares: Mutex<()>,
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
        let abi = measuring.compiler.abi(model);
        let measure = Measure::new(model.machine, &abi)?.with_syntax(&model.syntax);
        let (measure, problem) = measure.with_file(&folder.join(RESULTS))?;
        Ok(Self {
            measure,
            list: measuring.list.clone(),
            accepted: Mutex::default(),
            finished: Mutex::default(),
            shares: Mutex::default(),
            problem,
        })
    }

    /// Before an optimization starts: builds LLVM, and measures these rules, for each program
    /// at `-O2` and `-Os`, in the order of [`Measuring::names`]. An error if not every program
    /// passes.
    pub fn start(
        &self,
        trials: &Trials,
        rules: &Rules,
        notes: &mut Vec<CompilerNote>,
    ) -> Result<Vec<[ProgramResult; 2]>, String> {
        let set = set_of(&rules.marked());
        let side = built_with(trials, (&set, rules.version()), notes)?;
        let (failures, reason) = match self.accepted(&side) {
            Ok((measured, _)) => {
                let failures = failures(&measured, &side, false);
                if failures.is_empty() && !is_limited(&side) {
                    let levels = measured
                        .outcomes()
                        .iter()
                        .map(|[speed, size]| Ok([result(speed, &side)?, result(size, &side)?]));
                    return levels.collect();
                }
                (failures, None)
            }
            Err(none) => (none.failures, Some(none.why)),
        };
        let is_limit = |failure: &ProgramFailure| failure.problem == ProgramProblem::StepLimit;
        let some_limit = failures.iter().any(is_limit) || is_limited(&side);
        // Without a library function, a program does not link.
        let has_other = failures
            .iter()
            .any(|failure| !is_limit(failure) && failure.problem != ProgramProblem::NotBuilt);
        let usual = match some_limit && !has_other {
            true => LIMIT_AT_START,
            false => "an optimization needs rules with which all programs pass",
        };
        let failures: Vec<_> = failures.iter().map(|failure| &*failure.why).collect();
        let functions = side.failed().iter().map(missing_function);
        Err(format!(
            "{}:\n{}{}",
            reason.as_deref().unwrap_or(usual),
            failures.join("\n"),
            functions
                .map(|text| format!("\n{text}"))
                .collect::<String>()
        ))
    }

    /// The numbers of the accepted rules, and how long that took now.
    fn accepted(&self, side: &Side) -> Result<(Measured, Duration), NoResult> {
        // It stays locked, so that nobody measures the same twice. After a crash, what is in
        // it is still complete.
        let accepted = self.accepted.lock();
        let mut accepted = accepted.unwrap_or_else(PoisonError::into_inner);
        if let Some(measured) = same(&accepted, side) {
            return Ok((measured.stored(), Duration::ZERO));
        }
        *accepted = None;
        let measured = self.measure(side, false)?;
        *accepted = Some((side.folder().into(), measured.clone()));
        let time = measured.time;
        Ok((measured, time))
    }

    /// It is no result if the tool failed for one of the programs, or if real time stopped it.
    fn measure(&self, side: &Side, is_new: bool) -> Result<Measured, NoResult> {
        let measured = self.measure.measure(&self.list, &side.rules())?;
        let failures = failures(&measured, side, is_new);
        let mut tool = failures.iter();
        let tool = tool.find(|failure| failure.problem == ProgramProblem::ToolFailed);
        match tool.map(|failure| format!("a measurement was stopped: {}", failure.why)) {
            Some(why) => Err(NoResult { why, failures }),
            None => Ok(measured),
        }
    }

    /// Measures both sides, which [`Trials::sides`] has prepared in this time.
    pub fn compare(
        &self,
        [old, new]: &[Side; 2],
        version: u64,
        prepare: Duration,
    ) -> Result<ComparedRules, NoResult> {
        let warnings = [old, new].map(Side::warning);
        let mut notes: Vec<_> = warnings.iter().flatten().map(ToString::to_string).collect();
        notes.dedup();
        let has_unneeded_classes = !notes.is_empty();
        if let Some(problem) = &self.problem {
            notes.push(format!("the stored results were not used: {problem}"));
        }
        let is_old = |name: &str| old.failed().iter().any(|(other, _)| other == name);
        // This counts whatever the accepted rules do.
        let (limited, failed): (Vec<_>, Vec<_>) =
            (new.failed().iter()).partition(|(_, why)| step_limit(why).is_some());
        let (missing, broken): (Vec<_>, Vec<_>) =
            failed.into_iter().partition(|(name, _)| is_old(name));
        notes.extend(missing.into_iter().map(missing_function));
        let functions = |failed: Vec<&(String, String)>| -> Vec<_> {
            let failed = failed.into_iter().cloned();
            failed
                .map(|(name, why)| BrokenFunction { name, why })
                .collect()
        };
        let functions = [functions(broken), functions(limited)];
        // One after the other, so that a file that both sets make runs only once.
        let (before, accepted) = self.accepted(old)?;
        let after = self.measure(new, true).map_err(|mut none| {
            none.failures.splice(0..0, failures(&before, old, false));
            none
        })?;
        let comparison = Comparison::of(&self.list, &before, &after, notes)?;
        let times = MeasuringTimes {
            prepare: milliseconds(prepare),
            accepted: milliseconds(accepted),
            submission: milliseconds(after.time),
        };
        let programs = comparison.programs.iter().map(|program| {
            let level = |level: usize| -> Result<_, String> {
                Ok([
                    result(&program.old[level], old)?,
                    result(&program.new[level], new)?,
                ])
            };
            Ok(ComparedProgram {
                name: program.name.clone(),
                group: program.group,
                levels: [level(0)?, level(1)?],
            })
        });
        let programs = programs.collect::<Result<_, String>>()?;
        Ok(logged(
            comparison,
            version,
            programs,
            has_unneeded_classes,
            functions,
            times,
        ))
    }

    /// Of an earlier call with the same rules and the same build of LLVM. Another build can have
    /// more register classes, which could change which registers LLVM chooses (see
    /// docs/trust.md), so the times would come from two compilers (Q662).
    fn finished(&self, side: &Side) -> Arc<Finished> {
        if !side.is_accepted() {
            // Nobody asks for those of a submission again, and the accepted rules keep theirs.
            return Arc::default();
        }
        let last = self.finished.lock();
        let mut last = last.unwrap_or_else(PoisonError::into_inner);
        same(&last, side).unwrap_or_else(|| {
            let finished = Arc::default();
            *last = Some((side.folder().into(), Arc::clone(&finished)));
            finished
        })
    }

    /// The shares of the rules of this side, or None if `is_stopped` said so before the end, see
    /// [`Self::timed`].
    pub fn shares(
        &self,
        trials: &Trials,
        side: &Side,
        is_stopped: impl Fn() -> bool + Sync,
    ) -> Result<Option<Shares>, SharesFailed> {
        let timed = self.timed(trials, side, is_stopped)?;
        let shares = timed.map(|timed| Shares::of(&self.list, &timed));
        shares.transpose().map_err(|none| no_shares(none, side))
    }

    /// The same, and the operations of the programs, for the cycles of a pattern.
    pub fn shares_and_patterns(
        &self,
        model: &TargetModel,
        trials: &Trials,
        side: &Side,
        is_stopped: impl Fn() -> bool + Sync,
    ) -> Result<Option<(Shares, Patterns)>, SharesFailed> {
        let Some(timed) = self.timed(trials, side, is_stopped)? else {
            return Ok(None);
        };
        let failed = |none| no_shares(none, side);
        let shares = Shares::of(&self.list, &timed).map_err(failed)?;
        let groups = in_groups(&self.list, &timed).map_err(failed)?;
        let patterns = Patterns::new(model, &groups).map_err(SharesFailed::Rules)?;
        Ok(Some((shares, patterns)))
    }

    /// The times of all programs of the list, or None if `is_stopped` said so before the end.
    /// After a stop, the next call with the same accepted rules and the same build of LLVM goes
    /// on with the programs that are missing. They are only in memory. What waits for the end of
    /// this waits at most for the files and programs that are being compiled or run when
    /// `is_stopped` changes.
    fn timed(
        &self,
        trials: &Trials,
        side: &Side,
        is_stopped: impl Fn() -> bool + Sync,
    ) -> Result<Option<Vec<Timed>>, SharesFailed> {
        let _only = self.shares.lock().unwrap_or_else(PoisonError::into_inner);
        if is_stopped() {
            return Ok(None);
        }
        let sides = trials.for_shares(side, &is_stopped);
        let Some(SharesOf { normal, marked }) = sides.map_err(SharesFailed::Tool)? else {
            return Ok(None);
        };
        let finished = self.finished(side);
        let timed = (self.measure).times(&self.list, &normal, &marked, &finished, is_stopped);
        timed.map_err(SharesFailed::Rules)
    }
}

/// `side` has the compiler of the programs.
fn no_shares(none: NoShares, side: &Side) -> SharesFailed {
    let failures = match none {
        NoShares::Failed(failures) => failures,
        NoShares::NoGroups => return SharesFailed::Rules("no program is in a group".into()),
        NoShares::Wrong(why) => return SharesFailed::Rules(why),
    };
    let is_tool = |failure| problem(failure, side) == ProgramProblem::ToolFailed;
    let is_tool = failures.iter().any(is_tool);
    let why: Vec<_> = failures.into_iter().map(|failure| failure.text).collect();
    let why = why.join("\n");
    match is_tool {
        true => SharesFailed::Tool(why),
        false => SharesFailed::Rules(why),
    }
}

/// Whether a library function reaches the limit of combining steps, also if no program needs
/// it. Then no submission could be accepted.
fn is_limited(side: &Side) -> bool {
    side.failed()
        .iter()
        .any(|(_, why)| step_limit(why).is_some())
}

/// A function that does not compile. A program that needs it cannot be linked.
fn missing_function((name, error): &(String, String)) -> String {
    format!("the library function {name} does not compile: {error}")
}

/// Why there is no result although every program has one: a library function failed, and the rules
/// are not the reason. With the accepted rules too: otherwise, nobody would notice if the others
/// really break this function.
pub fn stopped([old, new]: &[Side; 2]) -> Option<String> {
    let stopped = |side: &Side| stopped_function(side.failed()).map(missing_function);
    let of_accepted = stopped(old).map(|why| format!("with the accepted rules, {why}"));
    of_accepted.or_else(|| stopped(new))
}

fn logged(
    comparison: Comparison,
    version: u64,
    programs: Vec<ComparedProgram>,
    has_unneeded_classes: bool,
    [broken_functions, limited_functions]: [Vec<BrokenFunction>; 2],
    milliseconds: MeasuringTimes,
) -> ComparedRules {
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
    ComparedRules {
        version,
        programs,
        groups: groups.collect(),
        totals,
        changed: changed.map(|changed: Changed| ChangedFiles {
            files: changed.files,
            compared: changed.compared,
            groups: changed.groups,
        }),
        has_unneeded_classes,
        broken_functions,
        limited_functions,
        changed_shares: None,
        notes: comparison.notes,
        ran: comparison.ran,
        stored: comparison.stored,
        milliseconds,
    }
}

/// Every program that failed with the rules of this side.
fn failures(measured: &Measured, side: &Side, is_new: bool) -> Vec<ProgramFailure> {
    let failures = measured.failures();
    let failures = failures.map(|(program, level, failure)| ProgramFailure {
        program: program.to_owned(),
        level: level.to_owned(),
        is_new,
        problem: problem(failure, side),
        why: failure.text.clone(),
    });
    failures.collect()
}

/// As for `compile`: only what the compiler clearly does not support is about the rules.
fn problem(failure: &measure::Failure, side: &Side) -> ProgramProblem {
    let is_clear = match failure.problem {
        Problem::NotBuilt if step_limit(&failure.text).is_some() => {
            return ProgramProblem::StepLimit;
        }
        Problem::NotLinked if limit_of_library(side.failed()) => {
            return ProgramProblem::StepLimit;
        }
        Problem::NotBuilt => unsupported(&failure.text).is_some(),
        Problem::NotLinked => {
            matches!(not_linked(&failure.text, side.failed()), Failed::Agent(_))
        }
        Problem::Stopped => false,
        Problem::TooLong => return ProgramProblem::TooLong,
        Problem::WrongResult => return ProgramProblem::WrongResult,
        Problem::NoNumbers => return ProgramProblem::NoNumbers,
    };
    match is_clear {
        true => ProgramProblem::NotBuilt,
        false => ProgramProblem::ToolFailed,
    }
}

fn result(outcome: &Outcome, side: &Side) -> Result<ProgramResult, String> {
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
    let why = failure.text.clone();
    match problem(failure, side) {
        ProgramProblem::ToolFailed => Err(format!("this is no result: {why}")),
        problem => Ok(ProgramResult::Failed { problem, why }),
    }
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
    let limited = compared.limited_functions.iter().map(limited_function);
    let failed = failures.iter().map(shown_failure).chain(limited).collect();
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
    let has_failed = |name: &str| failures.iter().any(|failure| failure.program == name);
    let (unchanged, programs): (Vec<_>, Vec<_>) =
        programs.partition(|one| one.is_unchanged() && !has_failed(&one.program));
    let mut unchanged_programs = BTreeMap::<_, Vec<_>>::new();
    for MeasuredProgram { program, group, .. } in unchanged {
        let group = group.unwrap_or_else(|| text("without a group").into());
        unchanged_programs.entry(group).or_default().push(program);
    }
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
        programs,
        unchanged_programs,
        changed_files_at_o2: at_o2,
        changed_files_at_os: at_os,
        changed_shares: compared.changed_shares.as_deref().map(changed_shares),
        notes: notes.into_iter().flatten().collect(),
    }
}

fn changed_shares(changes: &[ChangedShare]) -> ChangedShares {
    let rules = changes.iter().map(|change| {
        let name = match change.is_replaced {
            true => "changed share, replaced",
            false => "changed share",
        };
        let values: [(&str, &dyn std::fmt::Display); 3] = [
            ("rule", &change.rule),
            ("accepted", &percent(change.accepted)),
            ("submission", &percent(change.submission)),
        ];
        fill(name, &values)
    });
    let note = match changes.is_empty() {
        true => "changed shares, none",
        false => "changed shares",
    };
    ChangedShares {
        note: text(note),
        rules: rules.collect(),
    }
}

/// How agents see a share of the cycles.
pub fn percent(share: f64) -> String {
    match share * 100.0 {
        0.0 => "0%".into(),
        percent if percent < 0.1 => text("share, small").into(),
        percent => format!("{percent:.1}%"),
    }
}

/// Each program and library function for which the compiler reached its limit of combining
/// steps with the submission.
pub fn at_the_limit(compared: &ComparedRules) -> Vec<String> {
    let failures = compared.failures().into_iter();
    let is_limit =
        |failure: &ProgramFailure| failure.is_new && failure.problem == ProgramProblem::StepLimit;
    let programs = failures.filter(is_limit);
    let programs = programs.map(|failure| shown_failure(&failure));
    let functions = compared.limited_functions.iter().map(limited_function);
    programs.chain(functions).collect()
}

fn limited_function(function: &BrokenFunction) -> String {
    let limit = step_limit(&function.why).unwrap_or_default();
    let values: [(&str, &dyn std::fmt::Display); 2] =
        [("function", &function.name), ("limit", &limit)];
    fill("library function at the limit", &values)
}

pub fn shown_failure(failure: &ProgramFailure) -> String {
    let rules = match failure.is_new {
        true => "with the submission",
        false => "with the accepted rules",
    };
    let problem = match failure.problem {
        ProgramProblem::NotBuilt => "program not built",
        ProgramProblem::TooLong => "program too long",
        ProgramProblem::WrongResult => "program wrong",
        ProgramProblem::NoNumbers => "program without numbers",
        ProgramProblem::StepLimit => "program at the limit",
        ProgramProblem::ToolFailed => "not measured",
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
    let errors = match failure.problem {
        ProgramProblem::NotBuilt => unsupported(&failure.why),
        ProgramProblem::StepLimit => step_limit(&failure.why),
        _ => None,
    };
    if let Some(errors) = errors {
        shown += &format!(": {errors}");
    }
    shown
}

/// The two means that decide, of all groups: cycles at `-O2`, and bytes at `-Os`.
pub fn deciding(compared: &ComparedRules) -> [Option<f64>; 2] {
    let levels = compared.totals.map(|totals| totals?.all);
    let all = row(String::new(), levels);
    [all.cycles_at_o2, all.bytes_at_os]
}

fn row(of: String, [speed, size]: [Option<LevelRatios>; 2]) -> Means {
    Means {
        of,
        cycles_at_o2: speed.map(|ratios| rounded(ratios.cycles)),
        bytes_at_os: size.map(|ratios| rounded(ratios.bytes)),
        cycles_at_os: size.map(|ratios| rounded(ratios.cycles)),
        bytes_at_o2: speed.map(|ratios| rounded(ratios.bytes)),
    }
}

/// Enough digits for an LLM. Nothing decides with this.
fn rounded(ratio: f64) -> f64 {
    (ratio * 1e6).round() / 1e6
}
