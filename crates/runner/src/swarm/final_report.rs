//! The agent that writes the final report of a run. Only it may use the reserve of the budget.
use std::{cell::Cell, thread};

use harness::log::RunnerEvent;

use super::{Record, State, Stop, Swarm, Work};
use crate::progress::Place;

impl<R: Record> Swarm<'_, R> {
    /// Lets a new agent write the report, when no round works any more. It gets a place of its
    /// own ([`super::Kind::Report`]) with this text, so another agent takes over after a crash
    /// as everywhere.
    ///
    /// A run whose budget without the reserve is used up can still do this, but not one that
    /// stopped for another reason. A report that was begun goes on, and one that has ended is
    /// not written again, unless agents have worked on something else since then.
    ///
    /// Its place can also end without a report, because its agents used up the reserve or failed
    /// too often. This returns `Ok` then, so the caller must look whether there is a report.
    ///
    /// Tokens of the last answers can go above the budget without the reserve. The report then
    /// has less, so the reserve must be larger than these answers.
    pub fn write_report<W: Work>(&self, work: &W, text: &str) -> Result<(), Stop> {
        let mut state = self.state();
        if state.is_round_working || state.is_report_written {
            drop(state);
            let stop = Stop::Everyone("the final report cannot begin while agents work".into());
            self.stop(stop.clone());
            return Err(stop);
        }
        // Under the same lock, so that nobody else begins in between.
        let begun = self.begin_report(&mut state, text);
        drop(state);
        let (place, limit) = match begun {
            Ok(Some(place)) => place,
            Ok(None) => return Ok(()),
            Err(stop) => return self.end(Err(stop)),
        };
        // An agent ends with the thread that started it, so this needs one of its own.
        thread::scope(|scope| {
            scope.spawn(|| {
                let next = Cell::new(Some((place, limit)));
                self.work_on_places(work, || next.take(), |_| {});
            });
        });
        let stop = self.state().stop.clone();
        // It looks at the whole budget, so the reserve is closed only afterwards.
        let result = self.end(stop.map_or(Ok(()), Err));
        self.state().is_report_written = false;
        result
    }

    /// Opens the reserve. Returns the place with its limit, or nothing if the report has ended
    /// already.
    fn begin_report(&self, state: &mut State, text: &str) -> Result<Option<(Place, f64)>, Stop> {
        // First, so that a report that has ended does not hide it.
        if let Some(stop) = &state.stop
            && *stop != Stop::BudgetUsed
        {
            return Err(stop.clone());
        }
        let refused = |why: &str| Err(Stop::Everyone(why.into()));
        // Never more, also if more of the budget is left (Q408).
        let limit = self.budget.reserve;
        if limit == 0.0 {
            return refused("the run has no reserve for a final report");
        }
        let place = state.progress.report;
        if place.is_some_and(|place| state.progress.group(place).is_ended) {
            return Ok(None);
        }
        let place = match place {
            Some(place) => place,
            None => {
                let Some(round) = state.progress.rounds.len().checked_sub(1) else {
                    return refused("no round has started, so there is nothing to report");
                };
                let group = state.progress.count_added(round);
                let event = RunnerEvent::Place {
                    round,
                    group,
                    limit,
                    text: text.into(),
                    is_outside: false,
                    is_report: true,
                };
                self.record_in(state, event)?;
                (round, group)
            }
        };
        state.stop = None;
        state.is_report_written = true;
        Ok(Some((place, limit)))
    }
}
