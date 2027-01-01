//! Compares two sets of rules on a list of programs.
use std::{
    collections::BTreeSet,
    fmt,
    time::{Duration, Instant},
};

use super::{
    Arithmetic, Failure, Linked, Measure,
    list::{LEVELS, Outcome, Program, Rules},
};

/// Programs that do nearly the same thing. Together they count once in the means.
#[derive(Clone, Debug)]
pub struct Group {
    pub name: String,
    pub arithmetic: Arithmetic,
    pub programs: Vec<Program>,
}

/// What the caller wants to measure. Nothing here knows of any other program.
#[derive(Clone, Debug, Default)]
pub struct List {
    pub groups: Vec<Group>,
    /// Without a group, such as `tests/c`. They are shown, and count in no mean.
    pub others: Vec<Program>,
}

/// New divided by old, so below 1 is better.
///
/// A geometric mean is calculated with logarithms. If it should be exactly 1, it can be
/// slightly more or less.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ratios {
    pub cycles: f64,
    pub size: f64,
}

/// The geometric means over groups at one level. A kind without groups has none.
#[derive(Clone, Debug, PartialEq)]
pub struct Totals {
    pub integer: Option<Ratios>,
    pub floating_point: Option<Ratios>,
    pub all: Option<Ratios>,
}

/// One program with both sets of rules, at each of the [`LEVELS`].
#[derive(Clone, Debug)]
pub struct Compared {
    pub name: String,
    /// The index in [`Comparison::groups`].
    pub group: Option<usize>,
    pub old: [Outcome; 2],
    pub new: [Outcome; 2],
}

#[derive(Clone, Debug)]
pub struct GroupMeans {
    pub name: String,
    pub arithmetic: Arithmetic,
    /// For each level, the mean over its programs. None if one of them failed.
    pub levels: [Option<Ratios>; 2],
}

/// How many linked files are different with the new rules.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Changed {
    pub files: usize,
    /// How many could be compared: both sets of rules made a linked file.
    pub compared: usize,
    /// How many groups have a file that changed.
    pub groups: usize,
}

#[derive(Clone, Debug)]
pub struct Comparison {
    /// What the caller wants to say about the numbers.
    pub notes: Vec<String>,
    /// Each names the program and the level.
    pub failures: Vec<String>,
    pub programs: Vec<Compared>,
    pub groups: Vec<GroupMeans>,
    /// For each level. None if any program failed there, also one without a group.
    pub totals: [Option<Totals>; 2],
    pub changed: [Changed; 2],
    /// Both levels together.
    pub changed_together: Changed,
    /// How often a program ran, and how often a stored result was enough.
    pub ran: usize,
    pub stored: usize,
    pub time: Duration,
}

impl Compared {
    /// None if one of the two failed.
    pub fn ratios(&self, level: usize) -> Option<Ratios> {
        let numbers = |outcome: &Outcome| outcome.as_ref().ok()?.numbers().ok();
        let (old_size, old) = numbers(&self.old[level])?;
        let (new_size, new) = numbers(&self.new[level])?;
        Some(Ratios {
            cycles: new.cycles as f64 / old.cycles as f64,
            size: new_size as f64 / old_size as f64,
        })
    }

    /// None if there are not two linked files.
    fn has_changed(&self, level: usize) -> Option<bool> {
        let [old, new] = [&self.old, &self.new].map(|set| set[level].as_ref().ok());
        Some(old?.hash != new?.hash)
    }
}

/// All programs of a list with one set of rules. Whoever compares it several times has to know
/// that the rules, the compiler, the library functions and the programs are still the same.
#[derive(Clone, Debug)]
pub struct Measured {
    /// Of the list: the group and the name of each program.
    programs: Vec<(Option<usize>, String)>,
    outcomes: Vec<[Outcome; 2]>,
    /// Why the results are not in the file of [`Measure::with_file`], although the numbers are
    /// right.
    problem: Option<String>,
    pub time: Duration,
}

impl Measured {
    /// Fails if there is not one outcome for each program of the list.
    pub fn of(list: &List, outcomes: Vec<[Outcome; 2]>) -> Result<Self, String> {
        let programs = named(&list.programs()?);
        if programs.len() != outcomes.len() {
            return Err("the results are of other programs than the list".into());
        }
        Ok(Self {
            programs,
            outcomes,
            problem: None,
            time: Duration::ZERO,
        })
    }

    /// For each program at `-O2` and `-Os`, in the order of the list.
    pub fn outcomes(&self) -> &[[Outcome; 2]] {
        &self.outcomes
    }

    /// Each with the name of its program and its level. If one is [`Problem::Stopped`], this
    /// is no result.
    pub fn failures(&self) -> impl Iterator<Item = (&str, &'static str, &Failure)> {
        let programs = self.programs.iter().zip(&self.outcomes);
        programs.flat_map(|((_, name), outcomes)| {
            let levels = LEVELS.into_iter().zip(outcomes);
            levels.filter_map(|(level, outcome)| {
                let failure = outcome.as_ref().and_then(Linked::numbers).err()?;
                Some((&**name, level, failure))
            })
        })
    }

    /// The same for another comparison: it needed no more time, and no program ran again.
    pub fn stored(mut self) -> Self {
        for linked in self.outcomes.iter_mut().flatten().flatten() {
            linked.run.was_stored = true;
        }
        self.time = Duration::ZERO;
        self
    }
}

impl List {
    /// All programs, each with the index of its group. Fails if a group has no programs, or
    /// if two groups have the same name.
    pub(super) fn programs(&self) -> Result<Vec<(Option<usize>, &Program)>, String> {
        let mut names = BTreeSet::new();
        for group in &self.groups {
            if group.programs.is_empty() {
                return Err(format!("the group {} has no programs", group.name));
            }
            if !names.insert(&group.name) {
                return Err(format!("there are two groups {}", group.name));
            }
        }
        let grouped = self.groups.iter().enumerate();
        let grouped = grouped.flat_map(|(index, group)| {
            let programs = group.programs.iter();
            programs.map(move |program| (Some(index), program))
        });
        let others = self.others.iter().map(|program| (None, program));
        Ok(grouped.chain(others).collect())
    }

    /// The programs that have a result at both levels in each of the measurements of this list,
    /// and the measurements of only these. A group without such a program disappears.
    ///
    /// Fails if one of them was not measured with this list.
    pub fn only_with_results(&self, all: &[Measured]) -> Result<(Self, Vec<Measured>), String> {
        let has_results = |outcomes: &[Outcome; 2]| {
            let mut outcomes = outcomes.iter();
            outcomes.all(|outcome| outcome.as_ref().is_ok_and(|l| l.numbers().is_ok()))
        };
        self.only(all, |index, _| {
            all.iter().all(|m| has_results(&m.outcomes[index]))
        })
    }

    /// The groups with these names, and the measurements of only their programs. Fails as
    /// [`Self::only_with_results`] does.
    pub fn only_groups(
        &self,
        names: &[String],
        all: &[Measured],
    ) -> Result<(Self, Vec<Measured>), String> {
        let is_named = |group: &Group| names.contains(&group.name);
        self.only(all, |_, group| group.is_some_and(is_named))
    }

    /// The programs for which `stays` is true, by their index and group.
    fn only(
        &self,
        all: &[Measured],
        stays: impl Fn(usize, Option<&Group>) -> bool,
    ) -> Result<(Self, Vec<Measured>), String> {
        let programs = named(&self.programs()?);
        if all.iter().any(|measured| measured.programs != programs) {
            return Err("the measurements have other programs than the list".into());
        }
        let numbered = programs.iter().enumerate();
        let stays = numbered
            .map(|(index, (group, _))| stays(index, group.map(|group| &self.groups[group])));
        let stays: Vec<_> = stays.collect();
        let mut list = self.clone();
        // In the order of `programs`.
        let mut next = stays.iter().copied();
        let mut is_next = |_: &Program| next.next().expect("there is one for each program");
        for group in &mut list.groups {
            group.programs.retain(&mut is_next);
        }
        list.others.retain(&mut is_next);
        list.groups.retain(|group| !group.programs.is_empty());
        let programs = named(&list.programs()?);
        let only = |measured: &Measured| {
            let outcomes = measured.outcomes.iter().zip(&stays);
            let outcomes = outcomes.filter(|(_, stays)| **stays);
            Measured {
                programs: programs.clone(),
                outcomes: outcomes.map(|(outcome, _)| outcome.clone()).collect(),
                ..measured.clone()
            }
        };
        let all = all.iter().map(only).collect();
        Ok((list, all))
    }
}

impl Measure<'_> {
    /// Measures all programs of the list with both sets of rules. `notes` are for the report,
    /// such as that the compiler for trials can differ from the final one. Fails as
    /// [`Self::measure`] does.
    pub fn compare(
        &self,
        list: &List,
        old: &Rules,
        new: &Rules,
        notes: Vec<String>,
    ) -> Result<Comparison, String> {
        // One after the other, so that a file that both sets make runs only once.
        let old = self.measure(list, old)?;
        let new = self.measure(list, new)?;
        Comparison::of(list, &old, &new, notes)
    }

    /// Measures all programs of the list. One that fails does not stop the others.
    ///
    /// Saves the results in the file of [`Self::with_file`], if there is one.
    ///
    /// Fails if a group has no programs, or if two groups have the same name.
    pub fn measure(&self, list: &List, rules: &Rules) -> Result<Measured, String> {
        let start = Instant::now();
        let programs = list.programs()?;
        let only: Vec<_> = programs.iter().map(|(_, program)| *program).collect();
        let measured = Measured::of(list, self.programs(&only, rules))?;
        Ok(Measured {
            problem: self.save().err(),
            time: start.elapsed(),
            ..measured
        })
    }
}

/// The group and the name of each program.
fn named(programs: &[(Option<usize>, &Program)]) -> Vec<(Option<usize>, String)> {
    let programs = programs.iter();
    programs
        .map(|(group, p)| (*group, p.name.clone()))
        .collect()
}

impl Comparison {
    /// Fails if one of the two was not measured with this list.
    pub fn of(
        list: &List,
        old: &Measured,
        new: &Measured,
        mut notes: Vec<String>,
    ) -> Result<Self, String> {
        let programs = named(&list.programs()?);
        if [old, new].iter().any(|set| set.programs != programs) {
            return Err("the two sets of rules were measured with other programs".into());
        }
        let problems = [old, new]
            .into_iter()
            .filter_map(|set| set.problem.as_ref());
        notes.extend(problems.map(|error| format!("the results are not stored: {error}")));
        let outcomes = old.outcomes.iter().zip(&new.outcomes);
        let compared = programs.into_iter().zip(outcomes);
        let compared = compared.map(|((group, name), (old, new))| Compared {
            name,
            group,
            old: old.clone(),
            new: new.clone(),
        });
        let time = old.time + new.time;
        Ok(Self::new(&list.groups, compared.collect(), notes, time))
    }

    fn new(groups: &[Group], programs: Vec<Compared>, notes: Vec<String>, time: Duration) -> Self {
        let mut failures = vec![];
        let (mut ran, mut stored) = (0, 0);
        for program in &programs {
            for (rules, outcomes) in [("old", &program.old), ("new", &program.new)] {
                for outcome in outcomes {
                    let failure = match outcome {
                        Ok(linked) => {
                            match linked.run.was_stored {
                                true => stored += 1,
                                false => ran += 1,
                            }
                            linked.numbers().err()
                        }
                        Err(failure) => Some(failure),
                    };
                    let with = |f: &Failure| format!("with the {rules} rules, {}", f.text);
                    failures.extend(failure.map(with));
                }
            }
        }
        let groups: Vec<_> = groups
            .iter()
            .enumerate()
            .map(|(index, group)| GroupMeans {
                name: group.name.clone(),
                arithmetic: group.arithmetic,
                levels: [0, 1].map(|level| {
                    let own = programs.iter().filter(|p| p.group == Some(index));
                    mean(own.map(|program| program.ratios(level)))
                }),
            })
            .collect();
        let totals = [0, 1].map(|level| {
            let is_complete = programs.iter().all(|p| p.ratios(level).is_some());
            let mean_of = |kind: Option<Arithmetic>| {
                let wanted = groups
                    .iter()
                    .filter(|group| kind.is_none_or(|kind| group.arithmetic == kind));
                mean(wanted.map(|group| group.levels[level]))
            };
            is_complete.then(|| Totals {
                integer: mean_of(Some(Arithmetic::Integer)),
                floating_point: mean_of(Some(Arithmetic::FloatingPoint)),
                all: mean_of(None),
            })
        });
        Self {
            notes,
            failures,
            changed: [0, 1].map(|level| Changed::at(&programs, &[level])),
            changed_together: Changed::at(&programs, &[0, 1]),
            programs,
            groups,
            totals,
            ran,
            stored,
            time,
        }
    }
}

impl Changed {
    fn at(programs: &[Compared], levels: &[usize]) -> Self {
        let mut changed = Self::default();
        let mut groups = BTreeSet::new();
        for program in programs {
            for has_changed in levels.iter().filter_map(|&l| program.has_changed(l)) {
                changed.compared += 1;
                if has_changed {
                    changed.files += 1;
                    groups.extend(program.group);
                }
            }
        }
        changed.groups = groups.len();
        changed
    }
}

/// The geometric mean. None if there is nothing, or if one of them is missing.
fn mean(ratios: impl Iterator<Item = Option<Ratios>>) -> Option<Ratios> {
    let ratios = ratios.collect::<Option<Vec<_>>>()?;
    if ratios.is_empty() {
        return None;
    }
    let mean = |number: fn(&Ratios) -> f64| {
        let sum: f64 = ratios.iter().map(|ratios| number(ratios).ln()).sum();
        (sum / ratios.len() as f64).exp()
    };
    Some(Ratios {
        cycles: mean(|ratios| ratios.cycles),
        size: mean(|ratios| ratios.size),
    })
}

/// The report, with the failures first and then the means that decide.
impl fmt::Display for Comparison {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !self.failures.is_empty() {
            writeln!(f, "FAILED:")?;
            for failure in &self.failures {
                writeln!(f, "- {}", failure.trim_end())?;
            }
            for (level, totals) in LEVELS.iter().zip(&self.totals) {
                if totals.is_none() {
                    writeln!(f, "There is no total at {level}, because a program failed.")?;
                }
            }
            writeln!(f)?;
        }
        for note in &self.notes {
            writeln!(f, "Note: {note}")?;
        }
        writeln!(f, "New divided by old, so below 1 is better:")?;
        let [speed, size] = LEVELS;
        writeln!(
            f,
            "{:>12} {:>12} {:>12} {:>12}",
            format!("cycles {speed}"),
            format!("bytes {size}"),
            format!("cycles {size}"),
            format!("bytes {speed}"),
        )?;
        let kinds: [(&str, fn(&Totals) -> Option<Ratios>); 3] = [
            ("geometric mean, integer groups", |t| t.integer),
            ("geometric mean, floating-point groups", |t| {
                t.floating_point
            }),
            ("geometric mean, all groups", |t| t.all),
        ];
        for (name, total) in kinds {
            let totals = self.totals.each_ref();
            line(
                f,
                name,
                totals.map(|totals| totals.as_ref().and_then(total)),
            )?;
        }
        for (index, group) in self.groups.iter().enumerate() {
            line(f, &format!("group {}", group.name), group.levels)?;
            for program in self.programs.iter().filter(|p| p.group == Some(index)) {
                line(
                    f,
                    &format!("  {}", program.name),
                    [0, 1].map(|l| program.ratios(l)),
                )?;
            }
        }
        let others = self.programs.iter().filter(|p| p.group.is_none());
        for program in others {
            let name = format!("{}, in no mean", program.name);
            line(f, &name, [0, 1].map(|level| program.ratios(level)))?;
        }
        let rows = [
            (LEVELS[0], self.changed[0]),
            (LEVELS[1], self.changed[1]),
            ("both levels", self.changed_together),
        ];
        let groups = self.groups.len();
        for (level, changed) in rows {
            let Changed {
                files,
                compared,
                groups: own,
            } = changed;
            writeln!(
                f,
                "Changed files, {level}: {files} of {compared}, in {own} of {groups} groups"
            )?;
        }
        let (ran, stored) = (self.ran, self.stored);
        let seconds = self.time.as_secs_f64();
        writeln!(f, "{ran} runs, {stored} stored results, {seconds:.1} s")
    }
}

/// The numbers that decide come first: the speed at the first level, and the size at the
/// second.
fn line(f: &mut fmt::Formatter<'_>, name: &str, levels: [Option<Ratios>; 2]) -> fmt::Result {
    let [speed, size] = levels;
    let numbers = [
        speed.map(|ratios| ratios.cycles),
        size.map(|ratios| ratios.size),
        size.map(|ratios| ratios.cycles),
        speed.map(|ratios| ratios.size),
    ];
    for number in numbers {
        let text = number.map_or_else(|| "none".to_owned(), |number| format!("{number:.4}"));
        write!(f, "{text:>12} ")?;
    }
    writeln!(f, " {name}")
}
