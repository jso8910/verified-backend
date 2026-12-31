//! The agents of a run, several at once: which group each one works on, when it stops,
//! and what happens then.
use std::{
    collections::BTreeSet,
    sync::{Condvar, Mutex, MutexGuard, PoisonError},
    thread,
    time::{Duration, Instant},
};

use harness::{
    Run, is_general_access, is_in_frame,
    log::{RunnerEvent, now},
};
use rules::work_list::{self, Entry, WorkList};
use server::{Server, ask_for_note, go_on, prompt};

use crate::{
    Interrupts, Settings, covered,
    messages::{self, Answer, EndKind, Ended, Message, Problem, RateLimit, Started},
    process::{Files, LAST_OUTPUT, Next, Options, Process},
    progress::{Agent, Pause, Place, Progress},
    tokens::{Comparison, Counter, Wait},
};

/// How often a waiting thread looks whether something else changed.
pub const TICK: Duration = Duration::from_millis(50);

/// How often the estimates of answers that are being written go into the log. Each line in
/// it waits for the disk, and an answer can come in thousands of parts.
const LOG_ESTIMATES: Duration = Duration::from_secs(1);

/// The first one, and a second one for the entries that it did not solve.
const ROUNDS: usize = 2;

/// Why all agents stop before the work is done.
#[derive(Clone, Debug, PartialEq)]
pub enum Stop {
    /// The run can continue with a larger budget.
    BudgetUsed,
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
    Note,
}

pub struct Swarm<'a, 'm> {
    run: &'a Run<'m>,
    server: &'a Server,
    settings: &'a Settings,
    budget: f64,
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
}

/// Stops the other agents if the thread of one panics.
struct StopOnPanic<'a, 'm>(&'a Swarm<'a, 'm>);

impl Drop for StopOnPanic<'_, '_> {
    fn drop(&mut self) {
        if thread::panicking() {
            self.0.stop(Stop::Everyone("the runner crashed".into()));
        }
    }
}

impl<'a, 'm> Swarm<'a, 'm> {
    pub fn new(
        run: &'a Run<'m>,
        server: &'a Server,
        settings: &'a Settings,
        budget: f64,
        interrupts: &'a Interrupts,
        files: &'a Files,
    ) -> Result<Self, String> {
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
            }),
            changed: Condvar::new(),
        })
    }

    /// Works on all groups that are not ended, in both rounds. `entries` are for the first
    /// round, if it has not started yet. Returns why it stopped before the end, if it did.
    pub fn work(&self, entries: &[String]) -> Result<(), Stop> {
        let result = self.rounds(entries).and_then(|()| self.check());
        if let Err(stop) = &result {
            let reason = match stop {
                Stop::BudgetUsed => "the budget is used up",
                Stop::Interrupted => "stopped by Ctrl-C",
                Stop::Everyone(reason) | Stop::Run(reason) => reason,
            };
            // If the log cannot be written, `stop` says so already.
            let _ = self.record(RunnerEvent::Stopped {
                reason: reason.into(),
            });
        }
        result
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
                    return Some(waiting.remove(index));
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
                    let _guard = StopOnPanic(self);
                    while let Some(place) = next() {
                        if let Err(stop) = self.finish_group(place) {
                            self.stop(stop);
                            break;
                        }
                        lock().1.remove(&place);
                    }
                });
            }
        });
        self.state().stop.clone().map_or(Ok(()), Err)
    }

    /// Lets agents work on a group until it is ended.
    fn finish_group(&self, place: Place) -> Result<(), Stop> {
        let (round, number) = place;
        let entries = self.state().progress.rounds[round][number].clone();
        let limit = self.settings.entry_limit * entries.len() as f64;
        let mut purpose = Purpose::Work;
        let reason = loop {
            self.wait_for_pause(place)?;
            let open = self.open(&entries)?;
            if open.is_empty() {
                let list = self.run.work_list().map_err(Stop::Run)?;
                let covered = covered(&list);
                break match entries.iter().all(|name| covered.contains(&**name)) {
                    true => "all entries are covered",
                    false => "all entries are covered, or optional and no error any more",
                }
                .to_owned();
            }
            if self.spent(place) >= limit {
                break "the token limit of the entries is used up".into();
            }
            let group = self.state().progress.group(place);
            if group.failures >= self.settings.attempts {
                break "its agents failed too often".into();
            }
            let agent = match group.agent {
                Some(agent) => agent,
                None => {
                    purpose = Purpose::Work;
                    self.start_agent(place, group.agents, &open, group.note.as_deref())?
                }
            };
            let replaced = |note: Option<String>| {
                self.record(RunnerEvent::Replaced {
                    agent: agent.clone(),
                    note: note.filter(|note| !note.trim().is_empty()),
                })
            };
            match (self.process(&agent, place, limit, purpose)?, purpose) {
                (End::Finished(_), Purpose::Work) => {
                    break "the agent has nothing more to do".into();
                }
                (End::Finished(note), Purpose::Note) => replaced(Some(note))?,
                (End::TooLong { has_room: true }, Purpose::Work) => purpose = Purpose::Note,
                (End::TooLong { .. }, _) => replaced(None)?,
                // The next step of the loop sees why.
                (End::LimitUsed | End::RateLimit, _) => {}
                (End::Lost(reason), _) => self.record(RunnerEvent::Lost { agent, reason })?,
                (End::Failed(reason), _) => self.record(RunnerEvent::Failed { agent, reason })?,
            }
        };
        self.record(RunnerEvent::GroupEnded {
            round,
            group: number,
            reason,
        })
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

    fn start_agent(
        &self,
        (round, group): Place,
        earlier: usize,
        entries: &[String],
        note: Option<&str>,
    ) -> Result<String, Stop> {
        let agent = format!("round{}-group{}-agent{}", round + 1, group + 1, earlier + 1);
        self.run.assign(&agent, entries).map_err(Stop::Run)?;
        let prompt = prompt(self.run, entries, note).map_err(Stop::Everyone)?;
        self.record(RunnerEvent::Agent {
            agent: agent.clone(),
            round,
            group,
            system: prompt.system,
            first_message: prompt.first_message,
            tools: prompt.tools,
        })?;
        Ok(agent)
    }

    /// Runs one process of an agent, until it ends or has to stop.
    fn process(&self, name: &str, place: Place, limit: f64, purpose: Purpose) -> Result<End, Stop> {
        let agent = self.state().progress.agent(name).clone();
        self.server.register(name).map_err(Stop::Everyone)?;
        let end = self.watch(name, &agent, place, limit, purpose);
        self.server.remove(name);
        self.files.forget(name);
        self.stopped_trying(place);
        end
    }

    fn watch(
        &self,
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
        let process = Process::start(&Options {
            program: &self.settings.program,
            model: &self.settings.model,
            effort: self.settings.effort,
            system: &agent.system,
            message: match (&agent.session, purpose) {
                (None, _) => &agent.first_message,
                (_, Purpose::Work) => go_on(),
                (_, Purpose::Note) => ask_for_note(),
            },
            session: agent.session.as_deref(),
            configuration: &configuration,
            folder: &self.files.empty_folder(),
            cache: self.settings.cache,
            dollars: self.budget * self.settings.dollars_for_a_million / 1e6,
        });
        let process = process.map_err(Stop::Everyone)?;
        let mut watcher = Watcher {
            swarm: self,
            name,
            place,
            purpose,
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
                Next::End if process.has_ended() => break,
                Next::End => {
                    let closed = closed_at.get_or_insert_with(Instant::now);
                    if closed.elapsed() >= self.settings.stop_time {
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
                    // After the first reason, only the tokens still matter, and whether
                    // something is wrong for everybody.
                    if let Some(Err(why)) = why
                        && old.as_ref().err().is_none_or(|old| why.is_worse_than(old))
                    {
                        *old = Err(why);
                    }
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
        let has_ended = watcher.ended.is_some();
        let how = process.end(time_to_end);
        // An answer that broke off counts too.
        let recorded = watcher.record_tokens().and_then(|()| {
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
        let mut state = self.state();
        self.check_budget(&mut state)?;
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

    fn check_budget(&self, state: &mut State) -> Result<(), Stop> {
        if state.stop.is_none()
            && self.settings.weights.of(state.progress.tokens(|_| true)) >= self.budget
        {
            // So the log shows why.
            self.log_estimates(state)?;
            self.record_in(state, RunnerEvent::BudgetStopped)?;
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

    /// The first reason counts, unless this one is worse.
    fn stop(&self, stop: Stop) {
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
            if state.stop.is_none() {
                // Poll for Ctrl-C even if a rate limit will last hours.
                let wait = if rest == 0 {
                    TICK
                } else {
                    Duration::from_millis(rest).min(TICK)
                };
                let _ = self.changed.wait_timeout(state, wait);
            }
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

    /// The process of this group has ended. If it was the first to try again, and got no
    /// answer, somebody else can try.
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
struct Watcher<'a, 'm> {
    swarm: &'a Swarm<'a, 'm>,
    name: &'a str,
    place: Place,
    purpose: Purpose,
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
}

impl Watcher<'_, '_> {
    /// Returns why the process must stop, if it must.
    fn read(&mut self, line: &str) -> Result<Option<End>, Stop> {
        let result = self.read_message(line);
        // Afterwards, because the disk can be slow, and that is not the agent's fault.
        self.last_message = Instant::now();
        result
    }

    fn read_message(&mut self, line: &str) -> Result<Option<End>, Stop> {
        let message = match messages::parse(line) {
            Ok(message) => message,
            Err(error) => return Ok(Some(End::Failed(error))),
        };
        let read = messages::read(&message);
        if messages::is_logged(&message) {
            let agent = self.name.into();
            let message = line.into();
            self.swarm.record(RunnerEvent::Message { agent, message })?;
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
                    return Ok(self.is_too_long());
                }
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
                } = self.counter.correct(ended.tokens);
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
        let Swarm {
            budget, settings, ..
        } = self.swarm;
        let spent = settings
            .weights
            .of(self.swarm.state().progress.tokens(|_| true));
        if ended.kind != EndKind::DollarLimit || spent >= *budget {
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
            dollars(*budget),
            dollars(spent),
        )))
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
            Purpose::Work => length >= limit.note_at,
            Purpose::Note => !has_room,
        };
        is_too_long.then_some(End::TooLong { has_room })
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
impl Swarm<'_, '_> {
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
