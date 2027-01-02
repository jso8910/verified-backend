//! Which share of the cycles belongs to each rule, over all programs of a list.
use std::collections::{BTreeMap, BTreeSet};

use super::{Failure, List, Time, Timed};

/// A part of all cycles, from 0 to 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Share {
    pub of_cycles: f64,
    /// In how many groups at least one of the instructions ran.
    pub groups: usize,
}

/// In how many places of the compiled programs a rule was used, which says nothing about how
/// often they ran. Programs without a group do not count here either.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Uses {
    /// In all programs together. A library function counts in each program that has it.
    pub places: u64,
    /// In how many groups at least one of the places is.
    pub groups: usize,
}

/// The shares of all cycles at `-O2`. Each is the mean over the groups, and for each group the
/// mean over its programs (Q430). So every group counts the same, however long its programs run
/// and however many it has. A program without a group does not count.
///
/// The shares of `rules` and `no_rule` together are 1, apart from rounding. The others are
/// parts of these, and must not be added to them.
#[derive(Clone, Debug, PartialEq)]
pub struct Shares {
    /// Of the instructions that each rule wrote, for each rule that a mark names. It is 0 if
    /// none of them ran.
    pub rules: BTreeMap<String, Share>,
    /// Of the instructions without a mark.
    pub no_rule: Share,
    /// Of the instructions that came from each rewrite. They overlap with each other too.
    pub rewrites: BTreeMap<String, Share>,
    /// Of the instructions with any [`super::Purpose`]: what the program did not ask for, such
    /// as copies and spills (Q586).
    pub with_purpose: Share,
    /// For each rule with at least one place.
    pub uses: BTreeMap<String, Uses>,
    /// How many groups there are.
    pub groups: usize,
}

/// Why there are no shares.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoShares {
    /// These programs failed, also those without a group (Q380). Each error names its program.
    Failed(Vec<Failure>),
    /// No program is in a group.
    NoGroups,
    /// The numbers contradict each other. That is a mistake in the tool.
    Wrong(String),
}

impl Shares {
    /// `timed` is from [`super::Measure::times`] with this list.
    pub fn of(list: &List, timed: &[Timed]) -> Result<Self, NoShares> {
        let groups = in_groups(list, timed)?.into_iter().map(|times| {
            let parts = times.into_iter().map(Parts::of);
            parts.collect::<Result<Vec<_>, _>>()
        });
        let groups = groups.collect::<Result<Vec<_>, _>>();
        let groups = groups.map_err(NoShares::Wrong)?;
        let named = |parts_of: fn(&Parts) -> &BTreeMap<String, f64>| {
            let programs = groups.iter().flatten();
            let names: BTreeSet<_> = programs.flat_map(|parts| parts_of(parts).keys()).collect();
            let shares = names.into_iter().map(|name| {
                let share = share(&groups, |parts| {
                    parts_of(parts).get(name).copied().unwrap_or_default()
                });
                (name.clone(), share)
            });
            shares.collect()
        };
        let mut uses: BTreeMap<String, Uses> = BTreeMap::new();
        for group in &groups {
            let mut places: BTreeMap<&String, u64> = BTreeMap::new();
            for (name, count) in group.iter().flat_map(|parts| &parts.uses) {
                *places.entry(name).or_default() += count;
            }
            for (name, places) in places {
                let uses = uses.entry(name.clone()).or_default();
                uses.places += places;
                uses.groups += 1;
            }
        }
        Ok(Self {
            rules: named(|parts| &parts.rules),
            no_rule: share(&groups, |parts| parts.no_rule),
            rewrites: named(|parts| &parts.rewrites),
            with_purpose: share(&groups, |parts| parts.with_purpose),
            uses,
            groups: groups.len(),
        })
    }

    /// Every rule that has a number here. Some come several times.
    pub fn names(&self) -> impl Iterator<Item = &String> {
        let marked = self.rules.keys().chain(self.rewrites.keys());
        marked.chain(self.uses.keys())
    }
}

/// The times of the programs of each group of the list. There is at least one group, and none is
/// empty. `timed` is from [`super::Measure::times`] with this list.
///
/// Fails if any program failed, also one without a group.
pub fn in_groups<'t>(list: &List, timed: &'t [Timed]) -> Result<Vec<Vec<&'t Time>>, NoShares> {
    let failures = timed.iter().filter_map(|timed| timed.time.as_ref().err());
    let failures: Vec<_> = failures.cloned().collect();
    if !failures.is_empty() {
        return Err(NoShares::Failed(failures));
    }
    let mut groups: Vec<Vec<&Time>> = list.groups.iter().map(|_| vec![]).collect();
    for Timed { group, time } in timed {
        let (Some(group), Ok(time)) = (group, time) else {
            continue;
        };
        let group = groups.get_mut(*group);
        let group = group.ok_or_else(|| NoShares::Wrong("a group is unknown".into()))?;
        group.push(time);
    }
    if groups.is_empty() {
        return Err(NoShares::NoGroups);
    }
    let is_right = (groups.iter().zip(&list.groups))
        .all(|(times, group)| !times.is_empty() && times.len() == group.programs.len());
    if !is_right {
        let why = "the times are of other programs than the list";
        return Err(NoShares::Wrong(why.into()));
    }
    Ok(groups)
}

/// The parts of the cycles of one program, and its uses of rules.
struct Parts {
    rules: BTreeMap<String, f64>,
    no_rule: f64,
    rewrites: BTreeMap<String, f64>,
    with_purpose: f64,
    uses: BTreeMap<String, u64>,
}

impl Parts {
    fn of(time: &Time) -> Result<Self, String> {
        let rules = time.rules();
        if rules.values().sum::<u64>() + time.unmarked != time.cycles {
            return Err("the cycles of the rules and those without a rule are not all".into());
        }
        if time.cycles == 0 {
            return Err("a program has no cycles".into());
        }
        let part = |cycles: u64| cycles as f64 / time.cycles as f64;
        let named = |cycles: BTreeMap<&str, u64>| {
            let parts = cycles.into_iter();
            parts.map(|(name, c)| (name.to_owned(), part(c))).collect()
        };
        Ok(Self {
            rules: named(rules),
            no_rule: part(time.unmarked),
            rewrites: named(time.rewrites()),
            with_purpose: part(time.with_purpose()),
            uses: time.uses.clone(),
        })
    }
}

/// The mean over the groups, and for each group the mean over its programs. `part` gives the part
/// of the cycles of one program, from 0 to 1. There is at least one group, and none is empty.
pub fn share<P>(groups: &[Vec<P>], part: impl Fn(&P) -> f64) -> Share {
    let means = groups.iter().map(|programs| {
        let sum: f64 = programs.iter().map(&part).sum();
        sum / programs.len() as f64
    });
    let means: Vec<_> = means.collect();
    Share {
        of_cycles: means.iter().sum::<f64>() / groups.len() as f64,
        // A mark at code that never ran has 0 cycles.
        groups: means.iter().filter(|mean| **mean > 0.0).count(),
    }
}
