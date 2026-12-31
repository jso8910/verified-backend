//! A round whose places are not all known when it starts: somebody adds them while agents
//! work on others.
use std::thread;

use harness::log::RunnerEvent;

use super::{Record, Stop, StopOnPanic, Swarm, TICK, Work};
use crate::{Budget, progress::Place};

/// Everything about it follows from the log, so a round that was stopped or killed goes on
/// with the same places.
pub struct Round<'s, 'a, R: Record, W: Work> {
    swarm: &'s Swarm<'a, R>,
    work: &'s W,
    number: usize,
    most: Limits,
}

/// The highest limit of each kind of place, in weighted tokens. These are settings of the run,
/// so whoever uses this writes them into the log. They have no default.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    /// For places that count in [`crate::Settings::agents`].
    pub inside: f64,
    /// For the place beside them.
    pub outside: f64,
}

/// Why there is no new place. Nothing is in the log then.
#[derive(Clone, Debug, PartialEq)]
pub enum NotAdded {
    /// `most` is the highest one of this kind. The limit is never reduced silently.
    LimitTooLarge {
        most: f64,
    },
    /// The limit is not a number above 0.
    NoLimit,
    /// Another place outside of the number of agents has not ended.
    OutsideTaken,
    /// Somebody said that no more places come.
    Closed,
    /// An agent writes the final report, so the round does not work any more.
    ReportIsWritten,
    Stopped(Stop),
}

impl<'s, 'a, R: Record, W: Work> Round<'s, 'a, R, W> {
    /// Starts the round with this number, which begins at 0, or continues it. The one before
    /// must have ended.
    pub fn new(
        swarm: &'s Swarm<'a, R>,
        work: &'s W,
        number: usize,
        most: Limits,
    ) -> Result<Self, Stop> {
        // The log says why, if it cannot begin.
        swarm.end(Self::begin(swarm, number, most))?;
        Ok(Self {
            swarm,
            work,
            number,
            most,
        })
    }

    fn begin(swarm: &Swarm<'a, R>, number: usize, most: Limits) -> Result<(), Stop> {
        swarm.check()?;
        let refused = |why: String| Err(Stop::Everyone(why));
        if swarm.settings.agents == 0 {
            return refused("no agent may work, so the round would never end".into());
        }
        for most in [most.inside, most.outside] {
            if !(most.is_finite() && most > 0.0) {
                return refused(format!("{most} is no limit for a place"));
            }
        }
        let mut state = swarm.state();
        let left = swarm.allowed(&state) - swarm.spent_by_all(&state);
        let progress = &state.progress;
        let started = progress.rounds.len();
        let has_ended =
            |round| progress.closed.contains(&round) && progress.open_added(round).next().is_none();
        if number == started && number.checked_sub(1).is_none_or(has_ended) {
            let Budget {
                reserve,
                for_a_round,
                ..
            } = swarm.budget;
            if left < for_a_round {
                return Err(Stop::TooLittleLeft(format!(
                    "round {} does not start: {left} weighted tokens are left without the reserve \
                     of {reserve}, and a round needs {for_a_round}",
                    number + 1
                )));
            }
            swarm.record_in(
                &mut state,
                RunnerEvent::Round {
                    round: number,
                    groups: vec![],
                    optional: Default::default(),
                },
            )?;
        } else if number + 1 != started {
            return refused(format!(
                "round {} cannot start or continue: {started} have started",
                number + 1
            ));
        }
        Ok(())
    }

    /// Lets agents work until all places have ended, and `add` has returned, which means that
    /// no more come. Then it is not called again when the run continues. If the run stops
    /// before, it is, and [`Self::added`] says what it added already.
    ///
    /// The round waits for `add`. So it must return when the run stops, which
    /// [`Self::wait_until`] and [`Self::add`] tell it.
    pub fn work(&self, add: impl FnOnce(&Self) -> Result<(), Stop>) -> Result<(), Stop> {
        let is_free = {
            let mut state = self.swarm.state();
            let is_free = !state.is_round_working && !state.is_report_written;
            state.is_round_working |= is_free;
            is_free
        };
        if !is_free {
            let error = "a round cannot work while another one or the final report does";
            let stop = Stop::Everyone(error.into());
            self.swarm.stop(stop.clone());
            return Err(stop);
        }
        let worker = |is_outside| {
            let next = || self.next(is_outside);
            self.swarm.work_on_places(self.work, next, |_| {});
        };
        thread::scope(|scope| {
            // Otherwise, a panic here would wait for the others, and they for more work.
            let _guard = StopOnPanic(self.swarm);
            // They start before there is work, and live as long as the round.
            for _ in 0..self.swarm.settings.agents {
                scope.spawn(|| worker(false));
            }
            scope.spawn(|| worker(true));
            if !self.is_closed()
                && let Err(stop) = add(self).and_then(|()| self.close())
            {
                self.swarm.stop(stop);
            }
        });
        let stop = {
            let mut state = self.swarm.state();
            state.is_round_working = false;
            state.stop.clone()
        };
        self.swarm.end(stop.map_or(Ok(()), Err))
    }

    /// Adds a place, which is in the log afterwards. The next free worker takes it, in the
    /// order of the log. `text` is for whoever makes the prompt.
    ///
    /// With `is_outside`, it does not count in [`crate::Settings::agents`]. Only one place of
    /// this kind can be open.
    pub fn add(&self, limit: f64, text: &str, is_outside: bool) -> Result<Place, NotAdded> {
        if limit.is_nan() || limit <= 0.0 {
            return Err(NotAdded::NoLimit);
        }
        let most = match is_outside {
            true => self.most.outside,
            false => self.most.inside,
        };
        if limit > most {
            return Err(NotAdded::LimitTooLarge { most });
        }
        // All under one lock, so that no report begins in between.
        let mut state = self.swarm.state();
        if state.is_report_written {
            return Err(NotAdded::ReportIsWritten);
        }
        let checked = self.swarm.check_in(&mut state);
        checked.map_err(NotAdded::Stopped)?;
        let progress = &state.progress;
        if progress.closed.contains(&self.number) {
            return Err(NotAdded::Closed);
        }
        let is_taken = |round| {
            let mut open = progress.open_added(round);
            open.any(|(_, added)| added.is_outside)
        };
        if is_outside && is_taken(self.number) {
            return Err(NotAdded::OutsideTaken);
        }
        let place = (self.number, progress.count_added(self.number));
        let written = self.swarm.record_in(
            &mut state,
            RunnerEvent::Place {
                round: place.0,
                group: place.1,
                limit,
                text: text.into(),
                is_outside,
                is_report: false,
            },
        );
        drop(state);
        if let Err(stop) = written {
            // Nobody can work without the log, also if the caller forgets the error.
            self.swarm.stop(stop.clone());
            return Err(NotAdded::Stopped(stop));
        }
        self.swarm.changed.notify_all();
        Ok(place)
    }

    /// The places of this round with their texts, in the order in which they were added.
    pub fn added(&self) -> Vec<(Place, String)> {
        let state = self.swarm.state();
        let added = state.progress.added_to(self.number);
        added
            .map(|(place, added)| (place, added.text.clone()))
            .collect()
    }

    /// Ends all places that have had no agent, for this reason. Those with an agent go on, and
    /// more places can still come. If the runner is killed in between, some can be left.
    pub fn drop_waiting(&self, reason: &str) -> Result<(), Stop> {
        let mut state = self.swarm.state();
        let open = state
            .progress
            .open_added(self.number)
            .map(|(place, _)| place);
        let waiting = open.filter(|place| state.progress.group(*place).agents == 0);
        for (round, group) in waiting.collect::<Vec<_>>() {
            let ended = RunnerEvent::GroupEnded {
                round,
                group,
                reason: reason.into(),
            };
            self.swarm.record_in(&mut state, ended)?;
        }
        drop(state);
        self.swarm.changed.notify_all();
        Ok(())
    }

    /// Whether no agent works on this place any more.
    pub fn has_ended(&self, place: Place) -> bool {
        self.swarm.state().progress.group(place).is_ended
    }

    /// Waits until this is true. Fails if the run stops before.
    pub fn wait_until(&self, is_true: impl Fn() -> bool) -> Result<(), Stop> {
        loop {
            self.swarm.check()?;
            if is_true() {
                return Ok(());
            }
            self.swarm.wait(self.swarm.state(), TICK);
        }
    }

    fn is_closed(&self) -> bool {
        self.swarm.state().progress.closed.contains(&self.number)
    }

    /// Not after a stop: then more places can come when the run continues.
    fn close(&self) -> Result<(), Stop> {
        self.swarm.check()?;
        let round = self.number;
        self.swarm.record(RunnerEvent::RoundClosed { round })?;
        self.swarm.changed.notify_all();
        Ok(())
    }

    /// Waits for a place that nobody has, and takes it. `None` if none comes any more, or if
    /// everybody stops.
    fn next(&self, is_outside: bool) -> Option<(Place, f64)> {
        loop {
            if let Err(stop) = self.swarm.check() {
                self.swarm.stop(stop);
                return None;
            }
            let mut state = self.swarm.state();
            let waiting = {
                let open = state.progress.open_added(self.number);
                let mut waiting = open.filter(|(place, added)| {
                    added.is_outside == is_outside && !state.taken.contains(place)
                });
                waiting.next().map(|(place, added)| (place, added.limit))
            };
            if let Some((place, _)) = waiting {
                state.taken.insert(place);
                return waiting;
            }
            if state.progress.closed.contains(&self.number) {
                return None;
            }
            self.swarm.wait(state, TICK);
        }
    }
}
