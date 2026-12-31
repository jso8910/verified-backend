//! The rounds of the selection harness: groups of entries of the work list, which are all
//! known when a round starts.
use std::{
    collections::BTreeSet,
    sync::{Mutex, PoisonError},
    thread,
};

use harness::{Run, is_general_access, is_in_frame, log::RunnerEvent};
use rules::work_list::{self, Entry, WorkList};
use server::{Prompt, ask_for_note, go_on, prompt};

use super::{Left, Stop, Swarm, TICK, Work};
use crate::{covered, progress::Place};

/// The first one, and a second one for the entries that it did not solve.
const ROUNDS: usize = 2;

impl Swarm<'_, Run<'_>> {
    /// Works on all groups that are not ended, in both rounds. `entries` are for the first
    /// round, if it has not started yet. Returns why it stopped before the end, if it did.
    pub(crate) fn work(&self, entries: &[String]) -> Result<(), Stop> {
        self.end(self.rounds(entries))
    }

    fn rounds(&self, entries: &[String]) -> Result<(), Stop> {
        loop {
            self.check()?;
            let rounds = self.state().progress.rounds.clone();
            let next = match rounds.first() {
                None => entries.to_vec(),
                Some(first) => {
                    self.work_on_groups()?;
                    self.open(&first.concat())?
                }
            };
            if rounds.len() == ROUNDS || next.is_empty() {
                return Ok(());
            }
            self.check()?;
            self.start_round(&next)?;
        }
    }

    /// Divides these entries among agents. No group has both required and optional ones.
    fn start_round(&self, names: &[String]) -> Result<(), Stop> {
        let list = self.run.work_list().map_err(Stop::Run)?;
        let entries = list.entries.iter();
        let entries = entries.filter(|entry| names.contains(&entry.name));
        let (required, optional): (Vec<_>, Vec<_>) = entries.partition(|entry| entry.is_required);
        let mut groups = harness::groups(required, self.settings.open.group_size);
        groups.extend(harness::groups(optional, self.settings.open.group_size));
        let round = self.state().progress.rounds.len();
        let optional = self.settings.optional(self.run).map_err(Stop::Run)?;
        let optional = optional.into_iter().filter(|name| names.contains(name));
        self.record(RunnerEvent::Round {
            round,
            groups,
            optional: optional.collect(),
        })
    }

    /// Works on the open groups of the last round. Those with optional entries only start
    /// when nobody works on required ones any more, so they get what is left of the budget.
    fn work_on_groups(&self) -> Result<(), Stop> {
        let list = self.run.work_list().map_err(Stop::Run)?;
        let is_required = |(round, group): &Place| {
            let group = self.state().progress.rounds[*round][*group].clone();
            let mut entries = list.entries.iter();
            entries.any(|entry| entry.is_required && group.contains(&entry.name))
        };
        let open = self.state().progress.open_groups();
        let (required, optional): (Vec<_>, Vec<_>) = open.into_iter().partition(is_required);
        self.work_on(required, &list)?;
        self.work_on(optional, &list)
    }

    /// Loads and stores of stack frames start when no group here has general ones any more,
    /// however these ended. Until then, a free agent takes another group, or waits.
    fn work_on(&self, groups: Vec<Place>, list: &WorkList) -> Result<(), Stop> {
        let count = self.settings.agents.min(groups.len());
        let has = |(round, group): Place, is_it: fn(&Entry) -> bool| {
            let names = self.state().progress.rounds[round][group].clone();
            let mut entries = list.entries.iter().filter(|entry| is_it(entry));
            entries.any(|entry| names.contains(&entry.name))
        };
        // A group of an old log can have both.
        let general = groups.iter().copied();
        let general: BTreeSet<_> = general.filter(|g| has(*g, is_general_access)).collect();
        let in_frame = groups.iter().copied();
        let in_frame = in_frame.filter(|g| !general.contains(g) && has(*g, is_in_frame));
        let in_frame: BTreeSet<_> = in_frame.collect();
        // The groups without an agent, and the general ones that have not ended.
        let groups = Mutex::new((groups, general));
        let lock = || groups.lock().unwrap_or_else(PoisonError::into_inner);
        let next = || {
            loop {
                let mut groups = lock();
                let (waiting, general) = &mut *groups;
                if waiting.is_empty() {
                    return None;
                }
                let is_ready = |place: &Place| general.is_empty() || !in_frame.contains(place);
                if let Some(index) = waiting.iter().position(is_ready) {
                    let place = waiting.remove(index);
                    return Some((place, self.limit(place)));
                }
                drop(groups);
                // If a general one never ends, this says so.
                if self.check().is_err() {
                    return None;
                }
                thread::sleep(TICK);
            }
        };
        thread::scope(|scope| {
            for _ in 0..count {
                scope.spawn(|| {
                    self.work_on_places(self, next, |place| {
                        lock().1.remove(&place);
                    });
                });
            }
        });
        self.state().stop.clone().map_or(Ok(()), Err)
    }

    fn limit(&self, (round, group): Place) -> f64 {
        let entries = self.state().progress.rounds[round][group].len();
        self.settings.entry_limit * entries as f64
    }

    /// The entries that still need an agent. An optional one can be an error only because
    /// required rules are missing, such as a comparison that becomes a branch. When that is
    /// over, it needs none, unless somebody asked for it by name or the run gave it out because
    /// of the search.
    fn open(&self, entries: &[String]) -> Result<Vec<String>, Stop> {
        let list = self.run.work_list().map_err(Stop::Run)?;
        let wanted = {
            let progress = &self.state().progress;
            &progress.named | &progress.optional
        };
        let open = list.entries.iter().filter(|entry| {
            entry.is_error()
                || wanted.contains(&entry.name) && entry.state != work_list::State::Covered
        });
        let open: BTreeSet<_> = open.map(|entry| &*entry.name).collect();
        let open = entries.iter().filter(|name| open.contains(&***name));
        Ok(open.cloned().collect())
    }
}

impl Work for Swarm<'_, Run<'_>> {
    /// The open entries.
    type Left = Vec<String>;

    const LIMIT_USED: &'static str = "the token limit of the entries is used up";

    fn left(&self, (round, group): Place) -> Result<Left<Vec<String>>, Stop> {
        let entries = self.state().progress.rounds[round][group].clone();
        let open = self.open(&entries)?;
        if !open.is_empty() {
            return Ok(Left::Something(open));
        }
        let list = self.run.work_list().map_err(Stop::Run)?;
        let covered = covered(&list);
        let reason = match entries.iter().all(|name| covered.contains(&**name)) {
            true => "all entries are covered",
            false => "all entries are covered, or optional and no error any more",
        };
        Ok(Left::Nothing(reason.into()))
    }

    fn assign(
        &self,
        agent: &str,
        place: Place,
        entries: &Vec<String>,
        note: Option<&str>,
    ) -> Result<Prompt, Stop> {
        self.run.assign(agent, entries).map_err(Stop::Run)?;
        let before = self.state().progress.agents_of(place);
        prompt(self.run, entries, note, &before).map_err(Stop::Everyone)
    }

    fn go_on(&self) -> &str {
        go_on()
    }

    fn ask_for_note(&self) -> &str {
        ask_for_note()
    }
}
