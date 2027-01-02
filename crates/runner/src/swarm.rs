//! The agents of a run, several at once: when each one starts and stops, and what happens
//! then. This is the same for every harness. What differs comes from outside: a [`Record`]
//! for the events, and [`Work`] for the places.
//!
//! - `entries` has the rounds of the selection harness.
//! - `round` has rounds that get new places while agents work, for the optimization.
//! - `final_report` has the agent that may use the reserve of the budget.
use std::{
    collections::BTreeSet,
    sync::{Condvar, Mutex, MutexGuard, PoisonError},
    thread,
    time::{Duration, Instant},
};

use harness::{
    Contradictions, Optimization, Run,
    log::{RunnerEvent, now},
};
use server::{Prompt, Role, Server};

use crate::{
    Budget, Interrupts, Settings,
    messages::{self, Answer, EndKind, Ended, Message, Problem, RateLimit, Started},
    process::{Files, LAST_OUTPUT, Next, Options, Process},
    progress::{Agent, Group, Pause, Place, Progress, Told},
    tokens::{Comparison, Counter, Wait},
};

mod entries;
mod final_report;
mod round;

pub use round::{Limits, NotAdded, Round};

/// How often a waiting thread looks whether something else changed.
pub const TICK: Duration = Duration::from_millis(50);

/// How often the estimates of answers that are being written go into the log. Each line in
/// it waits for the disk, and an answer can come in thousands of parts.
const LOG_ESTIMATES: Duration = Duration::from_secs(1);

/// How many messages of a process that nobody could read the log names, if the count of its
/// tokens may be too low.
const MAX_UNREAD: usize = 10;

/// What the agents need of a run.
///
/// The swarm calls `record_runner` and `wrong_program` while it holds its own lock. So nobody
/// may call a function of [`Swarm`] or [`Round`] while holding a lock that these two need:
/// both would wait for ever.
pub trait Record: Sync {
    /// The event is in the log afterwards.
    fn record_runner(&self, event: RunnerEvent) -> Result<u64, String>;

    /// All of these events since the run started, also before it was continued.
    fn runner_events(&self) -> Result<Vec<RunnerEvent>, String>;

    /// Why the run has stopped, if a compiled program gave a wrong result.
    fn wrong_program(&self) -> Option<String>;

    /// Those since this was opened, also the ones that are found later.
    fn contradictions(&self) -> Contradictions;

    /// See `Shared::contradiction` in the crate `harness`.
    fn contradiction(&self) -> Option<String> {
        self.contradictions().text()
    }
}

impl Record for Run<'_> {
    fn record_runner(&self, event: RunnerEvent) -> Result<u64, String> {
        self.record_runner(event)
    }

    fn runner_events(&self) -> Result<Vec<RunnerEvent>, String> {
        self.runner_events()
    }

    fn wrong_program(&self) -> Option<String> {
        self.wrong_program()
    }

    fn contradictions(&self) -> Contradictions {
        self.contradictions()
    }
}

impl Record for Optimization<'_> {
    fn record_runner(&self, event: RunnerEvent) -> Result<u64, String> {
        self.record_runner(event)
    }

    fn runner_events(&self) -> Result<Vec<RunnerEvent>, String> {
        self.runner_events()
    }

    fn wrong_program(&self) -> Option<String> {
        self.wrong_program()
    }

    fn contradictions(&self) -> Contradictions {
        self.contradictions()
    }
}

/// What a harness knows about its places. All texts for an LLM come from here.
pub trait Work: Sync {
    /// What an agent of a place still has to do.
    type Left;

    /// Why a place ends when its limit is used up, for the log.
    const LIMIT_USED: &'static str;

    fn left(&self, place: Place) -> Result<Left<Self::Left>, Stop>;

    /// Gives a new agent its work. It gets the note of the agent before it. If the runner is
    /// killed before the agent is in the log, this happens again with the same name.
    fn assign(
        &self,
        agent: &str,
        place: Place,
        left: &Self::Left,
        note: Option<&str>,
    ) -> Result<Prompt, Stop>;

    /// The message for an agent whose process stopped, and that has to go on.
    fn go_on(&self) -> &str;

    /// The message for an agent that another one will replace.
    fn ask_for_note(&self) -> &str;

    /// What the agents of this place are told before its limit, once for all of them. Without
    /// it, nobody is told.
    fn before_limit(&self, _: Place) -> Option<BeforeLimit<'_>> {
        None
    }

    /// The message for an agent of this place that has nothing more to do, although its work is
    /// not done. It gets this once. Without it, the place just ends.
    fn not_done(&self, _: Place) -> Option<&str> {
        None
    }

    /// The round in the names of the agents of this place. Counts from 0.
    fn round_in_name(&self, place: Place) -> Result<usize, Stop> {
        Ok(place.0)
    }

    /// How many agents may take over this place, after a failure or a conversation that got too
    /// long. Without it, [`Settings::attempts`] limits the failures, and nothing the others.
    fn replacements(&self, _: Place) -> Option<usize> {
        None
    }

    /// Which tools the agents of this place have. A server with only one list needs none.
    fn role(&self, _: Place) -> Option<Role> {
        None
    }

    /// A process of this agent has ended, and the server takes no more calls from it. Nobody
    /// reads the answers to those that still run. The bool says whether the agent had nothing
    /// more to do, so that nobody stopped the process and no error ended it.
    fn process_stopped(&self, _: &str, _: bool) -> Result<(), Stop> {
        Ok(())
    }
}

/// A message for an agent whose limit is near. It names no number, because agents do not hear
/// their budget.
#[derive(Clone, Copy, Debug)]
pub struct BeforeLimit<'a> {
    /// When it comes: at this share of the limit, between 0 and 1. A setting of the run.
    pub share: f64,
    pub text: &'a str,
}

/// What a place that somebody added is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// It counts in [`Settings::agents`].
    Inside,
    /// It works beside them.
    Outside,
    /// See [`Swarm::write_report`].
    Report,
}

pub enum Left<T> {
    Something(T),
    /// The place needs no agent any more, for this reason.
    Nothing(String),
}

/// Why all agents stop before the work is done.
#[derive(Clone, Debug, PartialEq)]
pub enum Stop {
    /// The run can continue with a larger budget.
    BudgetUsed,
    /// A round did not start, because too little of the budget is left for it. The
    /// budget cannot be raised then, although it should (Q407), because
    /// [`RunnerEvent::BudgetStopped`] is not in the log. How it goes on then is decided
    /// (Q497), but not built.
    TooLittleLeft(String),
    Interrupted,
    /// It would hit every agent, so no agent can go on. The run can be continued.
    Everyone(String),
    /// The run itself answers with an error, so it must be continued from its log.
    Run(String),
}

impl Stop {
    /// The end of the budget is no reason to finish a run in which something else is
    /// wrong.
    fn is_worse_than(&self, other: &Self) -> bool {
        *other == Self::BudgetUsed && *self != Self::BudgetUsed
    }

    /// What whoever started the run hears, if it cannot give a result.
    pub fn reason(self) -> String {
        match self {
            Self::BudgetUsed => "the budget is used up".into(),
            Self::Interrupted => crate::INTERRUPTED_RUN.into(),
            Self::TooLittleLeft(reason) | Self::Everyone(reason) | Self::Run(reason) => reason,
        }
    }
}

/// How a process of an agent ended.
#[derive(Debug)]
enum End {
    /// The LLM had nothing more to do. With its last text.
    Finished(String),
    /// The conversation got too long. It still has room for a note, or not.
    TooLong {
        has_room: bool,
    },
    LimitUsed,
    /// The agent goes on, but has to hear about it.
    LimitNear,
    /// It has to go on after the pause.
    RateLimit,
    Failed(String),
    /// The session that it should continue does not exist.
    Lost(String),
}

/// What a process is for.
#[derive(Clone, Copy, PartialEq)]
enum Purpose {
    Work,
    /// Work after the message that the limit is near.
    BeforeLimit,
    /// Work after [`Work::not_done`].
    NotDone,
    Note,
}

pub struct Swarm<'a, R: Record> {
    run: &'a R,
    server: &'a Server,
    settings: &'a Settings,
    budget: Budget,
    interrupts: &'a Interrupts,
    files: &'a Files,
    state: Mutex<State>,
    /// The swarm stops, or a pause is over.
    changed: Condvar,
}

struct State {
    /// Follows from the log, except for the counts of the agents in `unlogged`.
    progress: Progress,
    /// The agents whose last count is not in the log yet. It is only an estimate.
    unlogged: BTreeSet<String>,
    /// When all counts were last in the log.
    logged_at: Instant,
    stop: Option<Stop>,
    /// Since when nobody knows when the rate limit ends.
    guessing_since: Option<Instant>,
    /// The group whose agent tries first whether it has ended.
    first: Option<Place>,
    /// The added places that have a worker.
    taken: BTreeSet<Place>,
    is_round_working: bool,
    /// Then the reserve can be used. Never at the same time as `is_round_working`.
    is_report_written: bool,
}

/// Stops the other agents if the thread of one panics.
pub(crate) struct StopOnPanic<'s, 'a, R: Record>(pub &'s Swarm<'a, R>);

impl<R: Record> Drop for StopOnPanic<'_, '_, R> {
    fn drop(&mut self) {
        if thread::panicking() {
            self.0.stop(Stop::Everyone("the runner crashed".into()));
        }
    }
}

impl<'a, R: Record> Swarm<'a, R> {
    pub fn new(
        run: &'a R,
        server: &'a Server,
        settings: &'a Settings,
        budget: impl Into<Budget>,
        interrupts: &'a Interrupts,
        files: &'a Files,
    ) -> Result<Self, String> {
        let budget = budget.into();
        Ok(Self {
            run,
            server,
            settings,
            budget,
            interrupts,
            files,
            state: Mutex::new(State {
                progress: Progress::new(&run.runner_events()?),
                unlogged: BTreeSet::new(),
                logged_at: Instant::now(),
                stop: None,
                guessing_since: None,
                first: None,
                taken: BTreeSet::new(),
                is_round_working: false,
                is_report_written: false,
            }),
            changed: Condvar::new(),
        })
    }

    /// Writes why everybody stopped before the end, if they did.
    fn end(&self, result: Result<(), Stop>) -> Result<(), Stop> {
        let result = result.and_then(|()| self.check());
        if let Err(stop) = &result {
            let reason = match stop {
                Stop::BudgetUsed => self.why_budget_used(),
                Stop::Interrupted => "stopped by Ctrl-C".into(),
                Stop::Everyone(reason) | Stop::Run(reason) | Stop::TooLittleLeft(reason) => {
                    reason.clone()
                }
            };
            // If the log cannot be written, `stop` says so already.
            let _ = self.record(RunnerEvent::Stopped { reason });
        }
        result
    }

    /// Works on one place after the other, each with its limit, until `next` has none.
    /// Linux ends an agent when the thread that started it ends. So this needs a thread that
    /// does nothing else.
    fn work_on_places<W: Work>(
        &self,
        work: &W,
        next: impl Fn() -> Option<(Place, f64)>,
        ended: impl Fn(Place),
    ) {
        let _guard = StopOnPanic(self);
        while let Some((place, limit)) = next() {
            let finished = self.finish_place(work, place, limit);
            // It can end without a process after a rate limit, although it is the first to try
            // again. Otherwise, everybody would wait for it.
            self.stopped_trying(place);
            if let Err(stop) = finished {
                self.stop(stop);
                break;
            }
            ended(place);
        }
    }

    /// Lets agents work on a place until it is ended. They share its limit.
    fn finish_place<W: Work>(&self, work: &W, place: Place, limit: f64) -> Result<(), Stop> {
        if let Some(BeforeLimit { share, .. }) = work.before_limit(place)
            && !(share > 0.0 && share < 1.0)
        {
            let error = format!("{share} is no share of a limit at which a message can come");
            return Err(Stop::Everyone(error));
        }
        let reason = loop {
            self.wait_for_pause(place)?;
            if self.state().progress.group(place).is_ended {
                // It was dropped before it had an agent.
                return Ok(());
            }
            let left = match work.left(place)? {
                Left::Something(left) => left,
                Left::Nothing(reason) => break reason,
            };
            if self.spent(place) >= limit {
                break W::LIMIT_USED.into();
            }
            let group = self.state().progress.group(place);
            match work.replacements(place) {
                Some(most) if group.failures + group.too_long > most => {
                    break "no other agent may take over".into();
                }
                None if group.failures >= self.settings.attempts => {
                    break "its agents failed too often".into();
                }
                _ => {}
            }
            let agent = match group.agent {
                Some(agent) => agent,
                None => match self.start_agent(work, place, limit, &left, &group)? {
                    Some(agent) => agent,
                    None => return Ok(()),
                },
            };
            let replaced = |note: Option<String>| {
                self.record(RunnerEvent::Replaced {
                    agent: agent.clone(),
                    note: note.filter(|note| !note.trim().is_empty()),
                })
            };
            // For this process only. The next one continues a session that has the message.
            let purpose = {
                let progress = &self.state().progress;
                let group = progress.group(place);
                match progress.agent(&agent).is_too_long {
                    true => Purpose::Note,
                    false if group.told == Told::Next => Purpose::BeforeLimit,
                    false if group.reminded == Told::Next => Purpose::NotDone,
                    false => Purpose::Work,
                }
            };
            let end = self.process(work, &agent, place, limit, purpose)?;
            match (end, purpose) {
                (End::Finished(note), Purpose::Note) => replaced(Some(note))?,
                (End::Finished(_), _)
                    if let Some(text) = work.not_done(place)
                        && self.state().progress.group(place).reminded == Told::No
                        && matches!(work.left(place)?, Left::Something(_)) =>
                {
                    self.record(RunnerEvent::Reminded {
                        round: place.0,
                        group: place.1,
                        text: text.into(),
                    })?;
                }
                (End::Finished(_), _) => break "the agent has nothing more to do".into(),
                (
                    End::TooLong { has_room: true },
                    Purpose::Work | Purpose::BeforeLimit | Purpose::NotDone,
                ) => self.record(RunnerEvent::TooLong { agent })?,
                (End::TooLong { .. }, _) => replaced(None)?,
                (End::LimitNear, _) => {
                    if let Some(message) = work.before_limit(place) {
                        self.record_limit_near(place, message)?;
                    }
                }
                // The next step of the loop sees why.
                (End::LimitUsed | End::RateLimit, _) => {}
                (End::Lost(reason), _) => self.record(RunnerEvent::Lost { agent, reason })?,
                (End::Failed(reason), _) => self.record(RunnerEvent::Failed { agent, reason })?,
            }
        };
        let (round, group) = place;
        self.record(RunnerEvent::GroupEnded {
            round,
            group,
            reason,
        })
    }

    /// Nothing if somebody dropped the place in the meantime.
    fn start_agent<W: Work>(
        &self,
        work: &W,
        place: Place,
        limit: f64,
        left: &W::Left,
        before: &Group,
    ) -> Result<Option<String>, Stop> {
        let (round, group) = place;
        let number = before.agents + 1;
        let shown = work.round_in_name(place)? + 1;
        let agent = format!("round{shown}-group{}-agent{number}", group + 1);
        let mut prompt = work.assign(&agent, place, left, before.note.as_deref())?;
        // The one before it can have used most of the limit. Then this one hears it at once.
        if let Some(text) = self.tell_before_limit(work, place, limit)? {
            prompt.first_message += &format!("\n\n{text}");
        }
        let event = RunnerEvent::Agent {
            agent: agent.clone(),
            round,
            group,
            system: prompt.system,
            first_message: prompt.first_message,
            tools: prompt.tools,
        };
        let mut state = self.state();
        if state.progress.group(place).is_ended {
            return Ok(None);
        }
        self.record_in(&mut state, event)?;
        Ok(Some(agent))
    }

    /// The text for a new agent, if the ones before it have used so much of the limit. It gets
    /// the text also if one of them has heard it (Q411). The log has it only once.
    fn tell_before_limit<'w>(
        &self,
        work: &'w impl Work,
        place: Place,
        limit: f64,
    ) -> Result<Option<&'w str>, Stop> {
        let Some(message) = work.before_limit(place) else {
            return Ok(None);
        };
        let told = self.state().progress.group(place).told;
        match told {
            Told::No if self.spent(place) >= message.share * limit => {
                self.record_limit_near(place, message)?;
            }
            Told::Next | Told::Yes => {}
            Told::No => return Ok(None),
        }
        Ok(Some(message.text))
    }

    fn record_limit_near(&self, place: Place, message: BeforeLimit) -> Result<(), Stop> {
        self.record(RunnerEvent::LimitNear {
            round: place.0,
            group: place.1,
            share: message.share,
            text: message.text.into(),
        })
    }

    /// Runs one process of an agent, until it ends or has to stop.
    fn process(
        &self,
        work: &impl Work,
        name: &str,
        place: Place,
        limit: f64,
        purpose: Purpose,
    ) -> Result<End, Stop> {
        let agent = self.state().progress.agent(name).clone();
        let registered = match work.role(place) {
            Some(role) => self.server.register_as(name, role),
            None => self.server.register(name),
        };
        registered.map_err(Stop::Everyone)?;
        let end = self.watch(work, name, &agent, place, limit, purpose);
        self.server.remove(name);
        self.files.forget(name);
        self.stopped_trying(place);
        work.process_stopped(name, matches!(end, Ok(End::Finished(_))))?;
        end
    }

    fn watch(
        &self,
        work: &impl Work,
        name: &str,
        agent: &Agent,
        place: Place,
        limit: f64,
        purpose: Purpose,
    ) -> Result<End, Stop> {
        self.check()?;
        let configuration = self.files.configuration(name);
        let written = self.server.write_configuration(name, &configuration);
        written.map_err(Stop::Everyone)?;
        let before_limit = work.before_limit(place);
        let process = Process::start(&Options {
            program: &self.settings.program,
            model: &self.settings.model,
            effort: self.settings.effort,
            system: &agent.system,
            message: match (&agent.session, purpose) {
                (None, _) => &agent.first_message,
                (_, Purpose::Work) => work.go_on(),
                (_, Purpose::BeforeLimit) => before_limit.map_or(work.go_on(), |last| last.text),
                (_, Purpose::NotDone) => work.not_done(place).unwrap_or(work.go_on()),
                (_, Purpose::Note) => work.ask_for_note(),
            },
            session: agent.session.as_deref(),
            configuration: &configuration,
            folder: &self.files.empty_folder(),
            cache: self.settings.cache,
            dollars: self.budget.whole * self.settings.dollars_for_a_million / 1e6,
        });
        let process = process.map_err(Stop::Everyone)?;
        let mut watcher = Watcher {
            swarm: self,
            name,
            place,
            purpose,
            message_at: before_limit
                .filter(|_| matches!(purpose, Purpose::Work | Purpose::NotDone))
                .filter(|_| self.state().progress.group(place).told == Told::No)
                .map(|before| before.share * limit),
            is_continued: agent.session.is_some(),
            counter: Counter::new(agent.count),
            waiting: BTreeSet::new(),
            has_started: false,
            has_answered: false,
            has_begun: false,
            limited_until: None,
            last_message: Instant::now(),
            longest_silence: agent.silence,
            ended: None,
            unread: vec![],
            more_unread: 0,
        };
        // Why it was asked to stop, and until when it can do so by itself.
        let mut stopping: Option<(Result<End, Stop>, Instant)> = None;
        let stop = |why, stopping: &mut Option<_>| {
            // It must not change the rules any more, also if it ignores the signal.
            self.server.remove(name);
            process.interrupt();
            *stopping = Some((why, Instant::now() + self.settings.stop_time));
        };
        // Claude Code saves the tokens of the session when it ends by itself.
        let mut time_to_end = self.settings.stop_time;
        // Since when the process has ended, while something still holds its output open.
        let mut ended_at: Option<Instant> = None;
        let mut closed_at: Option<Instant> = None;
        // After the first reason, only the tokens still matter, and whether something is wrong
        // for everybody.
        let replace = |old: &mut Result<End, Stop>, why: Option<Result<End, Stop>>| {
            if let Some(Err(why)) = why
                && old.as_ref().err().is_none_or(|old| why.is_worse_than(old))
            {
                *old = Err(why);
            }
        };
        let mut has_read_all = false;
        loop {
            if self.interrupts.count() >= 2 {
                process.kill();
                let why = self.check().and(Err(Stop::Interrupted));
                stopping.get_or_insert((why, Instant::now()));
                time_to_end = Duration::ZERO;
                break;
            }
            watcher.has_begun = false;
            let next = process.next(TICK);
            let silence = match stopping {
                None => watcher.observe_silence(),
                Some(_) => None,
            };
            let why = match next {
                Next::Line(line) => watcher.read(&line).transpose(),
                // It has said everything, but does not end.
                Next::Nothing if watcher.has_ended_for(self.settings.stop_time) => {
                    time_to_end = Duration::ZERO;
                    break;
                }
                Next::Nothing if process.has_ended() => {
                    // Its children end too, so its last lines arrive now.
                    process.kill();
                    if ended_at.get_or_insert_with(Instant::now).elapsed() >= LAST_OUTPUT {
                        break;
                    }
                    None
                }
                Next::Nothing => silence.and_then(|time| watcher.is_stuck(time)).map(Ok),
                Next::End if process.has_ended() => {
                    has_read_all = true;
                    break;
                }
                Next::End => {
                    let closed = closed_at.get_or_insert_with(Instant::now);
                    if closed.elapsed() >= self.settings.stop_time {
                        has_read_all = true;
                        time_to_end = Duration::ZERO;
                        break;
                    }
                    thread::sleep(TICK);
                    None
                }
            };
            // Also while no agent says anything.
            let why = why.or_else(|| self.log_old_estimates().err().map(Err));
            match &mut stopping {
                Some((old, until)) => {
                    replace(old, why);
                    // It pays for another answer although it should stop, or it is slow.
                    if watcher.has_begun || Instant::now() > *until {
                        time_to_end = Duration::ZERO;
                        break;
                    }
                }
                None => {
                    let why = why.or_else(|| self.must_stop(place, limit).transpose());
                    if let Some(why) = why {
                        let why = self.log_estimates(&mut self.state()).and(why);
                        stop(why, &mut stopping);
                    }
                }
            }
        }
        if !has_read_all && time_to_end.is_zero() {
            // What it has printed until now counts. But it must not change the rules any more.
            self.server.remove(name);
            process.kill();
            let until = Instant::now() + LAST_OUTPUT;
            while let Some(wait) = until.checked_duration_since(Instant::now()) {
                match process.next(wait) {
                    Next::Line(line) => {
                        let why = watcher.read(&line).transpose();
                        match &mut stopping {
                            Some((old, _)) => replace(old, why),
                            None => stopping = why.map(|why| (why, Instant::now())),
                        }
                    }
                    Next::Nothing => break,
                    Next::End => {
                        has_read_all = true;
                        break;
                    }
                }
            }
        }
        let has_ended = watcher.ended.is_some();
        let how = process.end(time_to_end);
        // An answer that broke off counts too.
        let recorded = watcher.record_tokens();
        let recorded = recorded.and_then(|()| watcher.record_uncertain(has_read_all));
        let recorded = recorded.and_then(|()| {
            self.record(RunnerEvent::Silence {
                agent: name.into(),
                milliseconds: watcher.longest_silence,
            })
        });
        match stopping {
            Some((why, _)) => recorded.and(why),
            None if has_ended => recorded.and(watcher.result()),
            None => recorded.and(watcher.crash(&how)),
        }
    }

    fn must_stop(&self, place: Place, limit: f64) -> Result<Option<End>, Stop> {
        self.check()?;
        Ok((self.spent(place) >= limit).then_some(End::LimitUsed))
    }

    /// Fails if everybody has to stop.
    pub fn check(&self) -> Result<(), Stop> {
        self.check_in(&mut self.state())
    }

    fn check_in(&self, state: &mut State) -> Result<(), Stop> {
        self.check_budget(state)?;
        if state.stop.is_none() && self.interrupts.count() > 0 {
            state.stop = Some(Stop::Interrupted);
            self.changed.notify_all();
        }
        // The log still takes the last tokens, so nothing else stops the agents.
        if state.stop.is_none()
            && let Some(reason) = self.run.wrong_program()
        {
            state.stop = Some(Stop::Run(reason));
            self.changed.notify_all();
        }
        state.stop.clone().map_or(Ok(()), Err)
    }

    /// The weighted tokens of all agents.
    fn spent_by_all(&self, state: &State) -> f64 {
        self.settings.weights.of(state.progress.tokens(|_| true))
    }

    /// What all agents together may use now.
    fn allowed(&self, state: &State) -> f64 {
        match state.is_report_written {
            true => self.budget.whole,
            false => self.budget.whole - self.budget.reserve,
        }
    }

    /// Which part of the budget without the reserve is used, and whether the rest is enough for
    /// another round.
    pub(crate) fn used(&self) -> (f64, bool) {
        let state = self.state();
        let share = self.spent_by_all(&state) / self.allowed(&state);
        (share, self.left(&state) >= self.budget.for_a_round)
    }

    fn left(&self, state: &State) -> f64 {
        self.allowed(state) - self.spent_by_all(state)
    }

    /// Writes into the log how the budget is divided, if a part of it is kept back.
    pub(crate) fn divide_budget(&self) -> Result<(), String> {
        let mut state = self.state();
        state.progress.check_division(&self.budget)?;
        if !self.budget.is_divided() {
            return Ok(());
        }
        let Budget {
            whole,
            reserve,
            for_a_round,
        } = self.budget;
        let event = RunnerEvent::BudgetDivided {
            budget: whole,
            reserve,
            for_a_round,
        };
        self.run.record_runner(event.clone())?;
        state.progress.add(&event);
        Ok(())
    }

    fn why_budget_used(&self) -> String {
        let Budget { whole, reserve, .. } = self.budget;
        if reserve == 0.0 {
            return "the budget is used up".into();
        }
        let state = self.state();
        let spent = self.spent_by_all(&state);
        if spent < self.allowed(&state) {
            return format!(
                "the budget was used up before, and nobody raised it. The last count is {spent} \
                 weighted tokens, because an estimate was higher"
            );
        }
        match state.is_report_written {
            true => format!(
                "the budget is used up, also the reserve of {reserve}: {spent} of {whole} \
                 weighted tokens"
            ),
            false => format!(
                "the budget without the reserve is used up: {spent} of {whole} weighted tokens, \
                 of which {reserve} are kept back for the final report"
            ),
        }
    }

    fn check_budget(&self, state: &mut State) -> Result<(), Stop> {
        if state.stop.is_some() {
            return Ok(());
        }
        // A last count can be lower than the estimate that stopped the run. Only a raise lets
        // it go on.
        let (was_used, event) = match state.is_report_written {
            true => (state.progress.reserve_used, RunnerEvent::ReserveUsed),
            false => (state.progress.budget_stopped, RunnerEvent::BudgetStopped),
        };
        if was_used || self.spent_by_all(state) >= self.allowed(state) {
            // So the log shows why.
            self.log_estimates(state)?;
            if !was_used {
                self.record_in(state, event)?;
            }
            state.stop = Some(Stop::BudgetUsed);
            self.changed.notify_all();
        }
        Ok(())
    }

    fn spent(&self, place: Place) -> f64 {
        let state = self.state();
        self.settings
            .weights
            .of(state.progress.tokens(|other| place == other))
    }

    /// The text of a place that somebody added.
    pub fn text(&self, place: Place) -> Option<String> {
        let state = self.state();
        state.progress.added(place).map(|added| added.text.clone())
    }

    /// Nothing for a group of entries. [`Work`] can choose the role and the texts by it.
    pub fn kind(&self, place: Place) -> Option<Kind> {
        let state = self.state();
        let added = state.progress.added(place)?;
        Some(match (added.is_report, added.is_outside) {
            (true, _) => Kind::Report,
            (false, true) => Kind::Outside,
            (false, false) => Kind::Inside,
        })
    }

    /// Waits until something changed, or for a moment. Somebody has to look for Ctrl-C.
    fn wait(&self, state: MutexGuard<State>, time: Duration) {
        if state.stop.is_none() {
            let _ = self.changed.wait_timeout(state, time.min(TICK));
        }
    }

    /// The first reason counts, unless this one is worse.
    pub(crate) fn stop(&self, stop: Stop) {
        let mut state = self.state();
        if state
            .stop
            .as_ref()
            .is_none_or(|old| stop.is_worse_than(old))
        {
            state.stop = Some(stop);
        }
        drop(state);
        self.changed.notify_all();
    }

    /// Everybody waits for a rate limit, because it is the same for all. If nobody knows
    /// when it ends, only one agent tries again, and the others wait for its success.
    fn wait_for_pause(&self, place: Place) -> Result<(), Stop> {
        loop {
            self.check()?;
            let mut state = self.state();
            let Some(Pause { until, is_guess }) = state.progress.pause else {
                return Ok(());
            };
            let rest = until.saturating_sub(now());
            if rest == 0 && !is_guess {
                return self.end_pause(&mut state);
            }
            if rest == 0 && state.first.is_none() {
                state.first = Some(place);
                return Ok(());
            }
            // At most a tick, also if a rate limit will last hours.
            let time = if rest == 0 {
                TICK
            } else {
                Duration::from_millis(rest)
            };
            self.wait(state, time);
        }
    }

    fn end_pause(&self, state: &mut State) -> Result<(), Stop> {
        state.guessing_since = None;
        state.first = None;
        self.record_in(state, RunnerEvent::Unpaused)?;
        self.changed.notify_all();
        Ok(())
    }

    /// The LLM answered an agent of this group.
    fn answered(&self, place: Place) -> Result<(), Stop> {
        let mut state = self.state();
        match state.first == Some(place) {
            true => self.end_pause(&mut state),
            false => Ok(()),
        }
    }

    /// The process of this group has ended, or nobody works on it any more. If it was the first
    /// to try again, and got no answer, somebody else can try.
    fn stopped_trying(&self, place: Place) {
        let mut state = self.state();
        if state.first == Some(place) {
            state.first = None;
            self.changed.notify_all();
        }
    }

    /// Pauses the run. Returns the end in milliseconds since 1970, if it is known.
    fn pause(&self, place: Place, limit: RateLimit) -> Result<Option<u64>, Stop> {
        if limit.needs_credits {
            let reason = "the account has no usage left, and the runner never buys credits";
            return Err(Stop::Everyone(reason.into()));
        }
        let mut state = self.state();
        let Progress {
            pause, last_pause, ..
        } = state.progress;
        let pause = pause.filter(|pause| pause.until > now());
        let known = limit.resets_at.map(|seconds| seconds.saturating_mul(1000));
        // A time in the past that did not help before is no time.
        let known = known.filter(|at| *at > now() || last_pause.is_none_or(|last| *at > last));
        if let Some(until) = known {
            if pause.is_none_or(|old| old.is_guess || until > old.until) {
                state.guessing_since = None;
                let is_guess = false;
                self.record_in(&mut state, RunnerEvent::Paused { until, is_guess })?;
            }
            return Ok(Some(until));
        }
        if let Some(pause) = pause {
            return Ok((!pause.is_guess).then_some(pause.until));
        }
        if state.first.is_some_and(|first| first != place) {
            // An old request was refused late, while somebody already tries again.
            return Ok(None);
        }
        let since = *state.guessing_since.get_or_insert_with(Instant::now);
        if since.elapsed() >= self.settings.give_up_after {
            return Err(Stop::Everyone(format!(
                "there was a rate limit for {:.1} hours, and Claude Code did not say when it \
                 ends",
                since.elapsed().as_secs_f64() / 3600.0
            )));
        }
        state.first = None;
        let until = now() + self.settings.retry_after.as_millis() as u64;
        let is_guess = true;
        self.record_in(&mut state, RunnerEvent::Paused { until, is_guess })?;
        Ok(None)
    }

    fn log_old_estimates(&self) -> Result<(), Stop> {
        let mut state = self.state();
        match state.logged_at.elapsed() >= LOG_ESTIMATES {
            true => self.log_estimates(&mut state),
            false => Ok(()),
        }
    }

    /// Writes all counts that are not in the log yet.
    fn log_estimates(&self, state: &mut State) -> Result<(), Stop> {
        while let Some(agent) = state.unlogged.first().cloned() {
            let count = state.progress.agent(&agent).count;
            let event = RunnerEvent::Tokens {
                agent: agent.clone(),
                count,
            };
            self.record_in(state, event)?;
            state.unlogged.remove(&agent);
        }
        state.logged_at = Instant::now();
        Ok(())
    }

    fn record(&self, event: RunnerEvent) -> Result<(), Stop> {
        self.record_in(&mut self.state(), event)
    }

    fn record_in(&self, state: &mut State, event: RunnerEvent) -> Result<(), Stop> {
        let written = self.run.record_runner(event.clone());
        written.map_err(Stop::Run)?;
        state.progress.add(&event);
        Ok(())
    }

    fn state(&self) -> MutexGuard<'_, State> {
        // An event is in the log before the state changes, and then nothing can panic. An
        // estimate that is not in the log changes only one count.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What the messages of a process say.
struct Watcher<'a, R: Record> {
    swarm: &'a Swarm<'a, R>,
    name: &'a str,
    place: Place,
    purpose: Purpose,
    /// The agent gets a message when its place has used so many weighted tokens.
    message_at: Option<f64>,
    is_continued: bool,
    counter: Counter,
    /// The calls that the LLM has no result for.
    waiting: BTreeSet<String>,
    has_started: bool,
    /// The LLM has answered, so the session exists.
    has_answered: bool,
    /// An answer began since somebody last looked.
    has_begun: bool,
    /// Milliseconds since 1970, if the last request was refused.
    limited_until: Option<u64>,
    last_message: Instant,
    longest_silence: u64,
    ended: Option<Ended>,
    /// Why nobody could read a message, or count its tokens. Only the first [`MAX_UNREAD`]: a
    /// process can print such lines without an end.
    unread: Vec<String>,
    /// How many more there were.
    more_unread: usize,
}

impl<R: Record> Watcher<'_, R> {
    /// Returns why the process must stop, if it must.
    fn read(&mut self, line: &str) -> Result<Option<End>, Stop> {
        let result = self.read_message(line);
        // Afterwards, because the disk can be slow, and that is not the agent's fault.
        self.last_message = Instant::now();
        result
    }

    fn add_unread(&mut self, error: &str) {
        match self.unread.len() < MAX_UNREAD {
            true => self.unread.push(error.into()),
            false => self.more_unread += 1,
        }
    }

    fn read_message(&mut self, line: &str) -> Result<Option<End>, Stop> {
        let message = match messages::parse(line) {
            Ok(message) => message,
            Err(error) => {
                self.add_unread(&error);
                return Ok(Some(End::Failed(error)));
            }
        };
        let read = messages::read(&message);
        if messages::is_logged(&message) {
            let agent = self.name.into();
            let message = line.into();
            self.swarm.record(RunnerEvent::Message { agent, message })?;
        }
        if let Err(Problem::Unreadable(error) | Problem::Uncounted(error)) = &read {
            self.add_unread(error);
        }
        let message = match read {
            Ok(message) => message,
            Err(Problem::Unreadable(error)) => return Ok(Some(End::Failed(error))),
            Err(Problem::Uncounted(error)) => return Err(Stop::Everyone(error)),
        };
        match message {
            Message::Begun { id, tokens } => {
                self.has_begun = true;
                self.limited_until = None;
                let wait = self.counter.begin(&id, tokens, now());
                if let Some(Wait {
                    milliseconds,
                    again,
                }) = wait
                {
                    self.swarm.record(RunnerEvent::Wait {
                        agent: self.name.into(),
                        milliseconds,
                        again,
                    })?;
                }
                self.record_tokens()?;
                self.swarm.answered(self.place)?;
            }
            Message::Part(characters) => {
                self.counter.part(characters);
                self.count_tokens(false)?;
            }
            Message::Output(tokens) => {
                self.counter.output(tokens);
                self.record_tokens()?;
            }
            Message::Started(started) => self.start(started)?,
            Message::Answer(answer) => return self.answer(answer),
            Message::Results(calls) => {
                calls.iter().for_each(|call| {
                    self.waiting.remove(call);
                });
                // Now the LLM gets the conversation again, with the results. Between a
                // call and its result, stopping would lose the result.
                if self.waiting.is_empty() {
                    // If it is both, another agent takes over, and gets the message.
                    return Ok(self.is_too_long().or_else(|| self.is_limit_near()));
                }
            }
            Message::Shortened { before, after } => {
                self.counter.shorten(before, after);
                self.record_tokens()?;
            }
            Message::RateLimit(limit) => {
                self.limited_until = self.swarm.pause(self.place, limit)?;
                if self.limited_until.is_none() {
                    // Otherwise, it would try again by itself.
                    return Ok(Some(End::RateLimit));
                }
            }
            Message::MayPay(field) => {
                return Err(Stop::Everyone(format!(
                    "the account may pay for usage ({field}), and the runner never buys \
                     anything. Switch usage credits off before you continue the run"
                )));
            }
            Message::Ended(ended) => {
                let Comparison {
                    counted,
                    reported,
                    is_possible,
                } = match ended.has_helpers {
                    true => self.counter.correct(ended.tokens),
                    false => self.counter.correct_answers(ended.tokens),
                };
                self.swarm.record(RunnerEvent::Compared {
                    agent: self.name.into(),
                    counted,
                    reported,
                    is_possible,
                })?;
                self.record_tokens()?;
                let reached = self.dollar_limit(&ended);
                self.ended = Some(ended);
                if let Some(stop) = reached {
                    // At once, so that no other agent starts while this process ends.
                    self.swarm.stop(stop.clone());
                    return Err(stop);
                }
            }
            Message::Other => {}
        }
        Ok(None)
    }

    /// Checks what every agent has in common, so an error is one of all agents.
    fn start(&mut self, started: Started) -> Result<(), Stop> {
        let settings = self.swarm.settings;
        let wrong = |what: String| Err(Stop::Everyone(what));
        if started.claude_code_version != settings.version {
            return wrong(format!(
                "this is version {} of Claude Code, and not {}",
                started.claude_code_version, settings.version
            ));
        }
        if started.model != settings.model {
            return wrong(format!(
                "this is the model {}, and not {}",
                started.model, settings.model
            ));
        }
        let mut tools = started.tools.iter();
        if let Some(tool) = tools.find(|tool| !tool.starts_with("mcp__vb__")) {
            return wrong(format!("the agent has a tool that is not ours: {tool}"));
        }
        let servers = started.mcp_servers.iter();
        let servers = servers.map(|server| (&*server.name, &*server.status));
        let servers: Vec<_> = servers.collect();
        // It is `pending` if Claude Code knows the tools from an earlier connection.
        let is_connected = matches!(servers[..], [("vb", "connected" | "pending")]);
        if !is_connected || started.tools.is_empty() {
            return wrong(format!("the agent cannot use our tools: {servers:?}"));
        }
        self.has_started = true;
        self.swarm.record(RunnerEvent::Session {
            agent: self.name.into(),
            session: started.session_id,
        })
    }

    fn answer(&mut self, answer: Answer) -> Result<Option<End>, Stop> {
        match answer.error.as_deref() {
            None => {
                self.has_answered = true;
                self.limited_until = None;
            }
            Some(
                error @ ("authentication_failed"
                | "oauth_org_not_allowed"
                | "account_on_hold"
                | "billing_error"
                | "model_not_found"
                | "cloud_credential_error"),
            ) => return Err(Stop::Everyone(format!("{error}: {}", answer.text))),
            Some(_) => {}
        }
        self.waiting.extend(answer.calls);
        self.counter.add(&answer.id, answer.tokens);
        self.record_tokens()?;
        Ok(None)
    }

    /// Every process may use the budget of the whole run. So if one reaches it, and we
    /// counted less for all agents together, our count is wrong, and cannot stop anybody.
    fn dollar_limit(&self, ended: &Ended) -> Option<Stop> {
        let Swarm { settings, .. } = self.swarm;
        // Each process gets it with the reserve.
        let budget = self.swarm.budget.whole;
        let spent = settings
            .weights
            .of(self.swarm.state().progress.tokens(|_| true));
        if ended.kind != EndKind::DollarLimit || spent >= budget {
            return None;
        }
        let dollars = |tokens: f64| tokens * settings.dollars_for_a_million / 1e6;
        let theirs = match ended.dollars {
            Some(dollars) => format!("{dollars:.4} dollars for its session"),
            None => "no number".into(),
        };
        Some(Stop::Everyone(format!(
            "our count and Claude Code's differ: {} reached the limit of {:.4} dollars for the \
             whole run (error_max_budget_usd), and Claude Code reports {theirs}. But we counted \
             only {:.4} dollars for all agents together, which are {spent:.0} of {budget:.0} \
             weighted tokens. Find out why before you continue the run",
            self.name,
            dollars(budget),
            dollars(spent),
        )))
    }

    /// Says in the log why the count is not exact, if it is not. Nothing is added for it: nobody
    /// knows how much is missing.
    fn record_uncertain(&self, has_read_all: bool) -> Result<(), Stop> {
        let mut why = self.unread.clone();
        if self.more_unread > 0 {
            why.push(format!("{} more messages like these", self.more_unread));
        }
        why.extend(self.counter.doubts().into_iter().map(str::to_owned));
        // The last message has the tokens of the whole process.
        if !has_read_all && self.ended.is_none() {
            why.push("the output of the process did not end in time".into());
        }
        if why.is_empty() {
            return Ok(());
        }
        let agent = self.name.into();
        self.swarm
            .record(RunnerEvent::CountUncertain { agent, why })
    }

    /// Counts what is new, and writes it into the log.
    fn record_tokens(&self) -> Result<(), Stop> {
        self.count_tokens(true)
    }

    /// The budget holds for every new count at once, also if it is not in the log yet.
    fn count_tokens(&self, is_logged: bool) -> Result<(), Stop> {
        let agent = self.name.to_owned();
        let count = self.counter.count();
        let mut state = self.swarm.state();
        if state.progress.agent(&agent).count != count {
            state.unlogged.insert(agent.clone());
            state.progress.add(&RunnerEvent::Tokens { agent, count });
        }
        if is_logged {
            self.swarm.log_estimates(&mut state)?;
        }
        self.swarm.check_budget(&mut state)
    }

    fn is_too_long(&self) -> Option<End> {
        let limit = self.swarm.settings.conversation?;
        let length = self.counter.conversation();
        let has_room = length < limit.end_at;
        let is_too_long = match self.purpose {
            Purpose::Work | Purpose::BeforeLimit | Purpose::NotDone => length >= limit.note_at,
            Purpose::Note => !has_room,
        };
        is_too_long.then_some(End::TooLong { has_room })
    }

    fn is_limit_near(&self) -> Option<End> {
        let spent = self.swarm.spent(self.place);
        let is_near = self.message_at.is_some_and(|at| spent >= at);
        is_near.then_some(End::LimitNear)
    }

    fn has_ended_for(&self, time: Duration) -> bool {
        self.ended.is_some() && self.last_message.elapsed() >= time
    }

    /// Returns how long the agent has been silent, except while a tool runs: that is work,
    /// however long it takes. Waiting for a rate limit is no silence of the agent.
    fn observe_silence(&mut self) -> Option<Duration> {
        if self.ended.is_some() {
            return None;
        }
        let activity = self.swarm.server.activity(self.name);
        let last = activity.last_answer.max(Some(self.last_message))?;
        let call = activity.running.iter().map(|(_, began)| *began).min();
        let silence = call
            .unwrap_or_else(Instant::now)
            .saturating_duration_since(last);
        if self.limited_until.is_none() {
            let milliseconds = silence.as_millis() as u64;
            self.longest_silence = self.longest_silence.max(milliseconds);
        }
        call.is_none().then_some(silence)
    }

    fn is_stuck(&self, silence: Duration) -> Option<End> {
        let after = self.swarm.settings.stuck_after;
        if silence < after {
            return None;
        }
        match self.limited_until {
            // It did not go on by itself after the limit, which is not its fault.
            Some(until) if now().saturating_sub(until) >= after.as_millis() as u64 => {
                Some(End::RateLimit)
            }
            // The limit has not ended, or only just.
            Some(_) => None,
            None => Some(End::Failed(format!(
                "no message for {} seconds",
                after.as_secs_f64()
            ))),
        }
    }

    /// What the last message of the process means.
    fn result(self) -> Result<End, Stop> {
        let ended = self.ended.as_ref().expect("there is a last message");
        let Some(error) = &ended.error else {
            return Ok(End::Finished(ended.text.clone()));
        };
        match ended.status {
            // The login, the account or the model.
            Some(status @ 401..=404) if self.limited_until.is_none() => {
                Err(Stop::Everyone(format!("error {status}: {error}")))
            }
            // Everything below can be free, and nobody knows whether this is.
            _ if ended.kind == EndKind::Unknown => Ok(End::Failed(error.clone())),
            _ if self.limited_until.is_some() => Ok(End::RateLimit),
            Some(429) => {
                let limit = RateLimit {
                    resets_at: None,
                    needs_credits: false,
                };
                self.swarm.pause(self.place, limit)?;
                Ok(End::RateLimit)
            }
            Some(_) => Ok(End::Failed(error.clone())),
            None => self.crash(error),
        }
    }

    /// The process ended without a last message, or with an error of its own.
    fn crash(&self, how: &str) -> Result<End, Stop> {
        Ok(match (self.is_continued, self.has_started) {
            _ if self.limited_until.is_some() => End::RateLimit,
            (true, _) if !self.has_answered && how.contains("No conversation found") => {
                End::Lost(how.into())
            }
            (false, false) => {
                let reason = format!("Claude Code does not start: {how}");
                return Err(Stop::Everyone(reason));
            }
            _ => End::Failed(how.into()),
        })
    }
}

#[cfg(test)]
impl<R: Record> Swarm<'_, R> {
    /// Returns what the other threads see after one panics while it changes the state.
    pub fn crash_in_a_thread(&self) -> Result<(), Stop> {
        let crashed = thread::scope(|scope| {
            let thread = scope.spawn(|| {
                let _guard = StopOnPanic(self);
                let _state = self.state();
                panic!("on purpose");
            });
            thread.join()
        });
        assert!(crashed.is_err());
        self.check()
    }
}
