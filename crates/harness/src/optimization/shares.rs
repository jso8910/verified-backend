//! Which share of the cycles belongs to each accepted rule, and in how many places it is used:
//! measured in the background, while no submission waits. `time_shares` shows the shares, and
//! `list_rules` both. `pattern_cycles` takes the cycles of a pattern from the same measurement.
//! Nobody decides anything with them, and they say nothing about whether a
//! rule is right.
//!
//! The names of programs and groups never leave [`Measurer::shares`], except for the log.
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Display,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Instant,
};

use programs::measure::{Share, Shares};
use rules::{Rule, RuleSet, outline::Outline};

use super::{MEASURE_AGAIN, Optimization};
use crate::{
    compiler::{Failed, Side, Trials},
    log::ChangedShare,
    measuring::{Measurer, SharesFailed, percent},
    patterns::{MOST_LEVELS, PatternTime, Patterns},
    proved::{View, set_of},
    shared::{first_part, seen},
    texts::{answer as text, fill},
    tools::{self, Answer, PatternCyclesArguments, TimeSharesArguments},
    worthwhile::{is_combine, is_rewrite},
};

/// So many rules are in the answer about a slower submission (Q646).
const MOST_CHANGES: usize = 10;

/// The newest shares. Under a lock of its own, and nobody who holds it takes another one.
#[derive(Default)]
pub(super) struct Newest(Mutex<Inner>);

#[derive(Default)]
struct Inner {
    /// A thread measures them.
    is_running: bool,
    /// While LLVM is being built, nobody tries before this.
    not_before: Option<Instant>,
    /// The version of the rules for which nobody has to measure again, whatever came out.
    done: Option<u64>,
    /// The version for which the tool failed once.
    failed_once: Option<u64>,
    shown: Shown,
}

#[derive(Clone, Default)]
enum Shown {
    #[default]
    Unknown,
    /// Then there are no numbers at all, also no older ones.
    Failed,
    Known(Arc<Known>),
}

pub(super) struct Known {
    /// Of the accepted rules that were measured.
    version: u64,
    shares: Shares,
    /// Only to answer about a pattern.
    patterns: Patterns,
}

/// Why a measurement gave no shares.
enum End {
    /// A submission waits, the accepted rules have changed, or the run stops. This is no failure.
    Stopped,
    /// LLVM is being built.
    Later,
    Failed(SharesFailed),
}

impl Newest {
    fn inner(&self) -> MutexGuard<'_, Inner> {
        // Every change is one assignment, so nothing is half done after a crash.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The newest shares, or the text that says why there are none. Lock the state first: then
    /// they are never newer than its rules.
    pub fn look(&self) -> Result<Arc<Known>, &'static str> {
        match &self.inner().shown {
            Shown::Unknown => Err(text("shares, unknown")),
            Shown::Failed => Err(text("shares, failed")),
            Shown::Known(known) => Ok(Arc::clone(known)),
        }
    }

    /// Only one measurement runs at a time. It ends when the result is dropped.
    fn start(&self, version: u64) -> Option<Running<'_>> {
        let mut inner = self.inner();
        let is_early = inner.not_before.is_some_and(|time| Instant::now() < time);
        if inner.is_running || is_early || inner.done == Some(version) {
            return None;
        }
        inner.is_running = true;
        Some(Running(self))
    }

    fn end(&self, version: u64, result: Result<(Shares, Patterns), End>) {
        let mut inner = self.inner();
        inner.not_before = None;
        let shown = match result {
            Ok((shares, patterns)) => Shown::Known(Arc::new(Known {
                version,
                shares,
                patterns,
            })),
            Err(End::Stopped) => return,
            Err(End::Later) => {
                inner.not_before = Some(Instant::now() + MEASURE_AGAIN);
                return;
            }
            Err(End::Failed(SharesFailed::Tool(_))) if inner.failed_once != Some(version) => {
                inner.failed_once = Some(version);
                // After a failure with earlier rules, agents still read that it failed.
                if !matches!(inner.shown, Shown::Failed) {
                    inner.shown = Shown::Unknown;
                }
                return;
            }
            Err(End::Failed(_)) => Shown::Failed,
        };
        inner.done = Some(version);
        inner.shown = shown;
    }
}

struct Running<'s>(&'s Newest);

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.inner().is_running = false;
    }
}

impl Known {
    /// None if this rule is newer than the measurement. Another rule can have had the same name
    /// then.
    fn share_of(&self, view: &View) -> Option<Share> {
        // A rule without any instruction in the programs has no mark.
        self.number_of(view, &self.shares.rules)
    }

    /// As [`Self::share_of`]. A rule that is missing in `all` has 0.
    fn number_of<T: Copy + Default>(&self, view: &View, all: &BTreeMap<String, T>) -> Option<T> {
        let was_there = view.number <= self.version;
        was_there.then(|| all.get(&view.rule.name).copied().unwrap_or_default())
    }

    /// What an agent reads about this rule.
    pub fn of(&self, view: &View) -> String {
        if let Some(why) = never_writes(view.rule) {
            return why.into();
        }
        match self.share_of(view) {
            None => text("share, new").into(),
            Some(share) if share.groups == 0 => text("share, none").into(),
            Some(share) => self.in_groups(share),
        }
    }

    fn in_groups(&self, share: Share) -> String {
        fill(
            "share",
            &[
                ("share", &percent(share.of_cycles)),
                ("groups", &share.groups),
                ("all", &self.shares.groups),
            ],
        )
    }

    /// In how many places the compiler uses this rule. Unlike the share, rules of all kinds
    /// have this number.
    pub fn uses_of(&self, view: &View) -> String {
        let Some(uses) = self.number_of(view, &self.shares.uses) else {
            return text("share, new").into();
        };
        let name = match uses.places {
            1 => "uses, one place",
            _ => "uses",
        };
        fill(
            name,
            &[
                ("places", &uses.places),
                ("groups", &uses.groups),
                ("all", &self.shares.groups),
            ],
        )
    }

    fn age(&self, version: u64) -> String {
        match version - self.version {
            0 => text("shares, current").into(),
            1 => text("shares, one change newer").into(),
            count => fill("shares, changes newer", &[("count", &count)]),
        }
    }

    /// What belongs to none of the rules `current`, and what overlaps with them.
    fn others(&self, current: &[View]) -> Vec<String> {
        let current = current.iter().filter(|view| view.number <= self.version);
        let current: BTreeSet<_> = current.map(|view| &view.rule.name).collect();
        let all = self.shares.rules.iter();
        let old = all.filter(|(name, _)| !current.contains(name));
        let old: f64 = old.map(|(_, share)| share.of_cycles).sum();
        let line = |name, share| fill(name, &[("share", &percent(share))]);
        let old = (old > 0.0).then(|| line("shares, old rules", old));
        let always = [
            line("shares, no rule", self.shares.no_rule.of_cycles),
            line("shares, copies", self.shares.with_purpose.of_cycles),
        ];
        old.into_iter().chain(always).collect()
    }
}

/// The note of `list_rules`. It names `time_shares` only for those who have that tool.
pub(super) fn in_a_list(
    shares: &Result<Arc<Known>, &'static str>,
    version: u64,
    is_reporter: bool,
) -> String {
    match shares {
        Ok(known) => {
            let mut note = known.age(version);
            if !is_reporter {
                note = format!("{note}. {}", text("shares, in a list"));
            }
            format!("{note}. {}", text("uses, in a list"))
        }
        Err(why) => (*why).into(),
    }
}

/// Rules of these kinds write no instruction, so there is no number for them.
fn never_writes(rule: &Rule) -> Option<&'static str> {
    match rule {
        rule if is_rewrite(rule) => Some(text("share, rewrite")),
        rule if is_combine(rule) => Some(text("share, combine")),
        _ => None,
    }
}

/// Otherwise the shares would be those of other rules than the ones that are shown.
fn names_only(shares: &Shares, rules: &RuleSet) -> Result<(), String> {
    let known: BTreeSet<_> = rules.rules.iter().map(|rule| &rule.name).collect();
    match shares.names().find(|name| !known.contains(name)) {
        Some(name) => Err(format!(
            "a mark names `{name}`, which is none of the measured rules"
        )),
        None => Ok(()),
    }
}

/// The rules with the largest change, which comes first, and then by name. Those whose numbers
/// look the same to an agent are left out.
fn largest_changes(sides: [(&RuleSet, &Shares); 2]) -> Vec<ChangedShare> {
    let [accepted, submission] = sides.map(|(rules, shares)| {
        let share = |rule: &Rule| shares.rules.get(&rule.name).map(|share| share.of_cycles);
        let rules = rules.rules.iter();
        let rules = rules.map(move |rule| (&rule.name, (rule, share(rule).unwrap_or_default())));
        rules.collect::<BTreeMap<_, _>>()
    });
    let names: BTreeSet<_> = accepted.keys().chain(submission.keys()).collect();
    let changes = names.into_iter().map(|name| {
        let [old, new] = [accepted.get(name), submission.get(name)];
        let share = |found: Option<&(&Rule, f64)>| found.map_or(0.0, |(_, share)| *share);
        ChangedShare {
            rule: name.to_string(),
            is_replaced: old.zip(new).is_some_and(|((old, _), (new, _))| old != new),
            accepted: share(old),
            submission: share(new),
        }
    });
    let is_visible = |change: &ChangedShare| percent(change.accepted) != percent(change.submission);
    let mut changes: Vec<_> = changes.filter(is_visible).collect();
    let size = |change: &ChangedShare| (change.submission - change.accepted).abs();
    // The names are in order already, and this keeps the order of equal ones.
    changes.sort_by(|a, b| size(b).total_cmp(&size(a)));
    changes.truncate(MOST_CHANGES);
    changes
}

impl<'m> Optimization<'m> {
    /// Measures the shares of the accepted rules, if they are wanted and nobody has done it for
    /// these rules. Stops as soon as a submission waits or other rules are accepted. Says whether
    /// it has done anything. An error only if the run cannot go on.
    pub(super) fn measure_shares(
        &self,
        is_stopped: &(impl Fn() -> bool + Sync),
    ) -> Result<bool, String> {
        let parts = self.trials.as_ref().zip(self.harness.measurer.as_ref());
        let Some(parts) = parts.filter(|_| self.shows_shares()) else {
            return Ok(false);
        };
        let newest = &self.harness.shares;
        let (_running, rules, version) = {
            let state = self.state()?;
            let version = state.rules.version();
            if state.why_ended().is_some() || state.own.is_any_waiting(version) {
                return Ok(false);
            }
            let Some(running) = newest.start(version) else {
                return Ok(false);
            };
            (running, set_of(&state.rules.marked()), version)
        };
        let work = || self.try_shares(parts, (&rules, version), is_stopped);
        let result = catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|_| {
            let why = "the measurement crashed".into();
            Ok(Err(End::Failed(SharesFailed::Tool(why))))
        })?;
        if let Err(End::Failed(SharesFailed::Tool(why) | SharesFailed::Rules(why))) = &result {
            let why = format!("the shares of the rules are not known: {why}");
            self.compiler_failed(None, why, None)?;
        }
        let is_later = matches!(result, Err(End::Later));
        newest.end(version, result);
        Ok(!is_later)
    }

    /// The outer error is for the whole run.
    fn try_shares(
        &self,
        (trials, measurer): (&Trials<'m>, &Measurer<'m>),
        (rules, version): (&RuleSet, u64),
        is_stopped: &(impl Fn() -> bool + Sync),
    ) -> Result<Result<(Shares, Patterns), End>, String> {
        let mut notes = vec![];
        let side = trials.accepted((rules, version), &mut notes);
        self.note_compiler(None, notes)?;
        let side = match side {
            Ok(Some(side)) => side,
            Ok(None) => return Ok(Err(End::Later)),
            // This was an earlier build, and the one for these rules goes on.
            Err(Failed::BuildAgain(why)) => {
                self.compiler_failed(None, why, None)?;
                return Ok(Err(End::Later));
            }
            Err(Failed::Tool(why)) => return Ok(Err(End::Failed(SharesFailed::Tool(why)))),
            Err(Failed::Agent(why) | Failed::Build(why) | Failed::WrongResult { why, .. }) => {
                return Ok(Err(End::Failed(SharesFailed::Rules(why))));
            }
        };
        // While the side exists, no build of LLVM can start, so nobody may wait for it.
        let waits = || {
            self.state().map_or(true, |state| {
                let now = state.rules.version();
                // The shares of older rules would be measured again at once.
                now != version || state.why_ended().is_some() || state.own.is_any_waiting(now)
            })
        };
        let must_stop = || is_stopped() || waits();
        let found = measurer.shares_and_patterns(self.model, trials, &side, must_stop);
        let found = match found {
            Ok(Some(found)) => found,
            Ok(None) => return Ok(Err(End::Stopped)),
            Err(failed) => return Ok(Err(End::Failed(failed))),
        };
        let named = names_only(&found.0, rules).map(|()| found);
        Ok(named.map_err(|why| End::Failed(SharesFailed::Rules(why))))
    }

    /// The rules whose share changed most with a submission, which was just measured with these
    /// two sides (Q646). The author waits for this, so nothing stops it, and nobody tries it
    /// again. An error is only for the log.
    pub(super) fn changed_shares(
        &self,
        (trials, measurer): (&Trials<'m>, &Measurer<'m>),
        sides: [(&RuleSet, &Side); 2],
    ) -> Result<Vec<ChangedShare>, String> {
        let shares = |(rules, side): (&RuleSet, &Side)| {
            let shares = match measurer.shares(trials, side, || false) {
                Ok(shares) => shares.ok_or("the measurement was stopped")?,
                Err(SharesFailed::Tool(why) | SharesFailed::Rules(why)) => return Err(why),
            };
            names_only(&shares, rules).map(|()| shares)
        };
        let work = || -> Result<_, String> {
            let [accepted, submission] = sides;
            let measured = [shares(accepted)?, shares(submission)?];
            Ok(largest_changes([
                (accepted.0, &measured[0]),
                (submission.0, &measured[1]),
            ]))
        };
        let result = catch_unwind(AssertUnwindSafe(work));
        result.unwrap_or_else(|_| Err("the measurement crashed".into()))
    }

    pub(super) fn time_shares(
        &self,
        TimeSharesArguments { after }: &TimeSharesArguments,
    ) -> Result<Answer, String> {
        let state = self.state()?;
        let known = match self.harness.shares.look() {
            Ok(known) => known,
            Err(why) => {
                return Ok(Answer::TimeShares(tools::TimeShares {
                    measured: why.into(),
                    rules: vec![],
                    left_out: 0,
                    others: vec![],
                    note: None,
                }));
            }
        };
        let mut all: Vec<_> = state.rules.views().collect();
        // Those without a number come last.
        let size = |view: &View| {
            let share = known.share_of(view);
            let share = share.filter(|_| never_writes(view.rule).is_none());
            share.map_or(-1.0, |share| share.of_cycles)
        };
        all.sort_by(|a, b| {
            let order = size(b).total_cmp(&size(a));
            order.then_with(|| a.rule.name.cmp(&b.rule.name))
        });
        let names = all.iter().map(|view| &*view.rule.name);
        let seen = seen(after.as_deref(), names)
            .map_err(|name| fill("no rule to go on", &[("name", &name)]))?;
        let lines = all[seen..]
            .iter()
            .map(|view| format!("{}: {}", view.rule.name, known.of(view)));
        let rules = first_part(lines, self.settings.listed_characters);
        let shown = seen + rules.len();
        let left_out = all.len() - shown;
        let note = (left_out > 0).then(|| {
            let last = &all[shown - 1].rule.name;
            fill("more shares", &[("name", last)])
        });
        Ok(Answer::TimeShares(tools::TimeShares {
            measured: known.age(state.rules.version()),
            rules,
            left_out,
            others: known.others(&all),
            note,
        }))
    }

    pub(super) fn pattern_cycles(
        &self,
        PatternCyclesArguments { pattern }: &PatternCyclesArguments,
    ) -> Result<Answer, String> {
        let outline = Outline::parse(self.model, pattern)?;
        let levels = outline.depth();
        if levels > MOST_LEVELS {
            let values: [(&str, &dyn Display); _] = [("levels", &levels), ("most", &MOST_LEVELS)];
            return Err(fill("pattern, too deep", &values));
        }
        let (known, version) = {
            let state = self.state()?;
            (self.harness.shares.look(), state.rules.version())
        };
        // Nobody waits for the state while this looks at all programs.
        let answer = match known {
            Err(why) => tools::PatternCycles {
                measured: why.into(),
                share: None,
                needed_elsewhere: None,
                note: None,
            },
            Ok(known) => {
                let PatternTime { all, elsewhere } = known.patterns.time(&outline);
                let (share, note) = match all.groups {
                    0 => (percent(0.0), "pattern, none"),
                    _ => (known.in_groups(all), "pattern, most"),
                };
                tools::PatternCycles {
                    measured: known.age(version),
                    share: Some(share),
                    needed_elsewhere: (elsewhere.groups > 0).then(|| known.in_groups(elsewhere)),
                    note: Some(text(note)),
                }
            }
        };
        Ok(Answer::PatternCycles(answer))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::model;

    #[test]
    fn small_shares_are_not_0() {
        let shown = [0.0, 0.0005, 0.001, 0.0412, 1.0].map(percent);
        assert_eq!(shown, ["0%", "less than 0.1%", "0.1%", "4.1%", "100.0%"]);
    }

    #[test]
    fn says_how_old_the_shares_are() {
        let shares = Shares {
            rules: Default::default(),
            no_rule: Share::default(),
            rewrites: Default::default(),
            with_purpose: Share::default(),
            uses: Default::default(),
            groups: 1,
        };
        let patterns = Patterns::new(model("toymin"), &[]).unwrap();
        let known = Known {
            version: 3,
            shares,
            patterns,
        };
        assert!(known.age(3).contains("accepted now"));
        assert!(known.age(4).ends_with("before the last accepted change"));
        assert!(known.age(5).contains("the last 2 accepted changes"));
    }
}
