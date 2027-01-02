//! Lets an orchestrator and its agents work on an optimization, and then another agent on the
//! final report.
//!
//! The orchestrator starts nobody itself. The log of the run says for which areas it wants an
//! agent, and [`lead`] adds a place for each that has none. So it does not matter where the
//! program is killed.
use std::{
    num::NonZero,
    sync::atomic::{AtomicBool, Ordering},
    thread,
};

use harness::{
    Leading, Optimization,
    log::{Event, Line, OptimizationEvent, RunnerEvent},
};
use serde_json::{Value, json};
use server::{
    Prompt, Role,
    optimization::{self, Before, StartingRules},
    serve_optimization,
};

use crate::{
    BeforeLimit, Budget, CONTINUE, Interrupts, Kind, Left, Limits, NotAdded, Place, Record, Round,
    Settings, Stop, Swarm, Weights, Work, open_again,
    progress::Progress,
    spent,
    swarm::{StopOnPanic, TICK},
    unless_contradicted, with_agents,
};

/// The texts of the places without an area. They are only in the log.
const ORCHESTRATOR: &str = "orchestrator";
const REPORT: &str = "final report";

/// The settings of an optimization, beside [`Settings`]. None has a default. The limit of an
/// area is [`Settings::entry_limit`], and `budget.whole` counts instead of
/// [`Settings::budget`].
#[derive(Clone, Copy, Debug)]
pub struct Optimizing {
    pub budget: Budget,
    pub rounds: usize,
    pub agents_in_a_round: usize,
    /// In weighted tokens, for all orchestrators together.
    pub orchestrator_limit: f64,
    /// At which share of the limit of its area an agent hears that it is near.
    pub before_limit_share: f64,
    /// Only for a run that its budget has stopped.
    pub raise_budget_to: Option<f64>,
    /// Where the first rules come from, because agents hear it.
    pub starting: StartingRules,
}

/// Before the first agent: lets the tool remove the rules of the start that make the programs
/// worse, see [`Optimization::try_start_rules`]. This needs neither an LLM nor the budget. Does
/// nothing if the optimization does not want it, or has done it. The first Ctrl-C ends it after
/// the measurements that run then, and the optimization can continue.
pub fn try_start_rules(
    run: &Optimization,
    at_once: NonZero<usize>,
    interrupts: &Interrupts,
) -> Result<(), Stop> {
    if !run.has_start_rules_to_try().map_err(Stop::Run)? {
        return Ok(());
    }
    eprintln!(
        "Before the agents begin, the tool tries the rules without those of one operation at a \
         time. Measurements at once: {at_once}"
    );
    interrupts.watch(run);
    let tried = run.try_start_rules(at_once, || interrupts.count() > 0);
    match tried.map_err(Stop::Run)? {
        true => Ok(()),
        false => Err(Stop::Interrupted),
    }
}

/// Starts or continues the work of all agents, until the final report is there or the run
/// stops. The outer error is for settings that do not fit the run, or a server that cannot
/// start. If the budget without the reserve is used up, there is a report, and the inner error
/// is [`Stop::BudgetUsed`].
///
/// The caller has asked [`Settings::check_client`] before, and it calls this inside of
/// [`Interrupts::end_at_second`].
pub fn optimize(
    run: &Optimization,
    settings: &Settings,
    options: &Optimizing,
    interrupts: &Interrupts,
) -> Result<Result<(), Stop>, String> {
    let events = run.runner_events()?;
    settings.check_compatibility(&events)?;
    check_options(&events, options)?;
    let before_limit = optimization::before_limit()?;
    let (whole, previous) =
        Progress::new(&events).budget_for_resume(options.budget.whole, options.raise_budget_to)?;
    let options = Optimizing {
        budget: Budget {
            whole,
            ..options.budget
        },
        ..*options
    };
    run.record_runner(began(run, settings, &options, previous))?;
    run.lead_with(Leading {
        rounds: options.rounds,
        agents_in_a_round: options.agents_in_a_round,
        limit: settings.entry_limit as u64,
    });
    serve_optimization(run, |server| {
        let _stop = StopWaiting(run);
        let folder = run.folder();
        with_agents(
            run,
            server,
            settings,
            options.budget,
            interrupts,
            folder,
            |swarm| {
                let team = Team {
                    run,
                    swarm,
                    settings,
                    options: &options,
                    before_limit: &before_limit,
                };
                team.work()
            },
        )
    })?
}

/// The same as [`optimize`], and if the run itself answers with an error, it goes on from its
/// log, which `resume` opens again. Returns the run as it is at the end. After a contradiction
/// of the prover, there is an error with it, whatever stopped the work first.
pub fn optimize_until_end<'m>(
    run: Optimization<'m>,
    resume: impl Fn() -> Result<Optimization<'m>, String>,
    settings: &Settings,
    options: &Optimizing,
    interrupts: &Interrupts,
) -> Result<(Optimization<'m>, Result<(), Stop>), String> {
    until_end(run, resume, &settings.weights, |run, is_retry| {
        let mut options = *options;
        if is_retry {
            settings.check_usage(interrupts)?;
            // The budget is raised already.
            let raised = options.raise_budget_to.take();
            options.budget.whole = raised.unwrap_or(options.budget.whole);
        }
        optimize(run, settings, &options, interrupts)
    })
}

/// How the work of an optimization has ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// Not because of its budget, so nobody works on it any more (Q575).
    Finished,
    /// A larger budget lets it go on.
    BudgetUsed,
}

/// Whether the work has ended, from the log alone, so that its rules can be written without an
/// LLM (Q576). An error if only `--continue` can tell: after Ctrl-C, after an error, or if the
/// program was killed.
pub fn how_ended(lines: &[Line]) -> Result<Ended, String> {
    let mut progress = Progress::default();
    let (mut is_written, mut is_last) = (false, false);
    for line in lines {
        match &line.event {
            Event::Ending | Event::Finished => return Ok(Ended::Finished),
            Event::Optimization(OptimizationEvent::ReportWritten { .. }) => {
                (is_written, is_last) = (true, true);
            }
            Event::Runner(event) => {
                let raises = progress.budget_raises.len();
                progress.add(event);
                if progress.budget_raises.len() > raises {
                    // Agents work again, so an older report says nothing about the end.
                    (is_written, is_last) = (false, false);
                } else if matches!(event, RunnerEvent::Stopped { .. }) {
                    is_last = false;
                }
            }
            _ => {}
        }
    }
    // After a stop by the budget, there is a report too, and then a line about the stop.
    match progress.budget_stopped {
        true if is_written || progress.reserve_used => Ok(Ended::BudgetUsed),
        false if is_last => Ok(Ended::Finished),
        _ => Err(
            "the work of this optimization has not ended, or its log does not say so. Use \
             `vb run optimization` with --continue, which also writes its rules at the end"
                .into(),
        ),
    }
}

pub(crate) fn until_end<R: Record>(
    mut run: R,
    resume: impl Fn() -> Result<R, String>,
    weights: &Weights,
    work: impl Fn(&R, bool) -> Result<Result<(), Stop>, String>,
) -> Result<(R, Result<(), Stop>), String> {
    let mut is_retry = false;
    loop {
        let before = spent(&run, weights)?;
        match unless_contradicted(&run, work(&run, is_retry))? {
            Err(Stop::Run(reason)) => run = open_again(run, reason, before, weights, &resume)?,
            ended => return Ok((run, ended)),
        }
        is_retry = true;
    }
}

/// How many calculations may go on after a check has given them up. Each needs a processor and
/// more and more memory, and only the end of the program ends it. The number is a guess.
const MOST_GIVEN_UP: usize = 4;

/// The name of the settings of an optimization in [`RunnerEvent::Began`].
const OPTIONS: &str = "optimization";

/// [`RunnerEvent::Began`] with the settings of an optimization.
fn began(
    run: &Optimization,
    settings: &Settings,
    options: &Optimizing,
    previous: Option<f64>,
) -> RunnerEvent {
    let mut began = settings.snapshot(options.budget.whole, previous, run.settings(), &None);
    if let RunnerEvent::Began {
        settings: Some(settings),
        ..
    } = &mut began
    {
        settings.options[OPTIONS] = own_options(options);
    }
    began
}

fn own_options(options: &Optimizing) -> Value {
    json!({
        "rounds": options.rounds,
        "agents_in_a_round": options.agents_in_a_round,
        "orchestrator_limit": options.orchestrator_limit,
        "before_limit_share": options.before_limit_share,
        "reserve": options.budget.reserve,
        "for_a_round": options.budget.for_a_round,
        "starting_with_search": options.starting == StartingRules::WithSearch,
    })
}

/// A run goes on with the numbers that it started with. None of them may change (Q473).
fn check_options(events: &[RunnerEvent], options: &Optimizing) -> Result<(), String> {
    let before = events.iter().find_map(|event| match event {
        RunnerEvent::Began { settings, .. } => settings.as_ref(),
        _ => None,
    });
    let Some(before) = before else {
        return Ok(());
    };
    let now = own_options(options);
    for name in ["rounds", "agents_in_a_round", "orchestrator_limit"] {
        let (before, now) = (&before.options[OPTIONS][name], &now[name]);
        if before != now {
            return Err(format!(
                "the run started with {name} {before}, and cannot continue with {now}"
            ));
        }
    }
    Ok(())
}

/// The server waits for all calls at its end, so none may wait for news then, also after a
/// panic.
struct StopWaiting<'r, 'm>(&'r Optimization<'m>);

impl Drop for StopWaiting<'_, '_> {
    fn drop(&mut self) {
        self.0.stop_waiting();
    }
}

struct Team<'s, 'a, 'm> {
    run: &'s Optimization<'m>,
    swarm: &'s Swarm<'a, Optimization<'m>>,
    settings: &'s Settings,
    options: &'s Optimizing,
    before_limit: &'s str,
}

impl<'a, 'm> Team<'_, 'a, 'm> {
    fn work(&self) -> Result<(), Stop> {
        let has_ended = AtomicBool::new(false);
        let worked = thread::scope(|scope| {
            // As many as agents, as if each one waited for its own proofs.
            for _ in 0..self.settings.agents {
                scope.spawn(|| {
                    let _guard = StopOnPanic(self.swarm);
                    // After a stop, what is not done yet waits until the run continues.
                    let is_stopped =
                        || has_ended.load(Ordering::SeqCst) || self.swarm.check().is_err();
                    if let Err(why) = self.run.keep_working(is_stopped) {
                        self.swarm.stop(Stop::Run(why));
                    }
                });
            }
            // At once, because the runner waits for the processes, and one that waits for news
            // may not hear that it should stop. This also looks at what nobody can end.
            scope.spawn(|| {
                while !has_ended.load(Ordering::SeqCst) {
                    let given_up = self.run.given_up();
                    if given_up >= MOST_GIVEN_UP {
                        self.swarm.stop(Stop::Everyone(format!(
                            "{given_up} checks took too long and still go on, and only the end \
                             of this program ends them{CONTINUE}"
                        )));
                    }
                    if self.swarm.check().is_err() {
                        return self.run.stop_waiting();
                    }
                    thread::sleep(TICK);
                }
            });
            let _end = crate::SetAtEnd(&has_ended, true);
            // For the runner, all rounds of the orchestrator are one, because it works in all.
            let limits = Limits {
                inside: self.settings.entry_limit,
                outside: self.options.orchestrator_limit,
            };
            Round::new(self.swarm, self, 0, limits)?.work(|round| self.lead(round))
        });
        match worked {
            Ok(()) | Err(Stop::BudgetUsed) => {}
            Err(_) => return worked,
        }
        self.swarm.write_report(self, REPORT)?;
        worked
    }

    /// Adds a place for each area that the orchestrator wants, until it has ended the run or
    /// works no more.
    fn lead(&self, round: &Round<'_, 'a, Optimization<'m>, Self>) -> Result<(), Stop> {
        let is_orchestrator = |place: &Place| self.swarm.kind(*place) == Some(Kind::Outside);
        self.tell_budget();
        let first = round.added().into_iter().map(|(place, _)| place);
        let orchestrator = match first.into_iter().find(is_orchestrator) {
            Some(place) => place,
            None => add(round, self.options.orchestrator_limit, ORCHESTRATOR, true)?,
        };
        loop {
            self.swarm.check()?;
            self.tell_budget();
            if self.run.last_note().map_err(Stop::Run)?.is_some() || round.has_ended(orchestrator) {
                break;
            }
            let mut added = round.added();
            added.retain(|(place, _)| !is_orchestrator(place));
            for wanted in self.run.wanted().map_err(Stop::Run)? {
                let name = &wanted.area.name;
                if added.iter().all(|(_, area)| area != name) {
                    // The limit in the settings can have been higher before.
                    let limit = self.settings.entry_limit.min(wanted.limit as f64);
                    add(round, limit, name, false)?;
                }
            }
            thread::sleep(TICK);
        }
        // Agents that work already finish their areas.
        round.drop_waiting("the orchestrator works no more")
    }

    fn tell_budget(&self) {
        let (share, is_enough) = self.swarm.used();
        self.run.budget_is((share * 100.0) as u64, is_enough);
    }

    fn job<'j>(&self, place: Place, text: &'j str) -> harness::Job<'j> {
        match self.swarm.kind(place) {
            Some(Kind::Outside) => harness::Job::Orchestrator,
            Some(Kind::Report) => harness::Job::Report,
            _ => harness::Job::Area(text),
        }
    }

    /// Whether another agent worked on it before this one.
    fn begin(&self, agent: &str, job: harness::Job) -> Result<bool, String> {
        match (self.run.worker(job)?, job) {
            // The runner was killed before the agent was in its log.
            (Some(old), _) if old.agent == agent => {}
            (Some(old), _) => self.run.take_over(&old.agent, agent)?,
            (None, harness::Job::Area(area)) => self.run.begin(agent, Some(area))?,
            (None, harness::Job::Orchestrator) => self.run.begin(agent, None)?,
            (None, harness::Job::Report) => self.run.begin_report(agent)?,
        }
        let worker = self.run.worker(job)?;
        Ok(worker.is_some_and(|worker| worker.has_taken_over))
    }

    fn prompt(
        &self,
        agent: &str,
        job: harness::Job,
        is_taken_over: bool,
        note: Option<&str>,
    ) -> Result<Prompt, String> {
        let model = self.run.model();
        let shows_shares = self.run.shows_shares();
        let starting = (self.options.starting, shows_shares);
        match job {
            harness::Job::Area(name) => {
                let wanted = self.run.wanted()?;
                let wanted = wanted.iter().find(|wanted| wanted.area.name == name);
                let wanted = wanted.ok_or_else(|| format!("nobody wanted the area `{name}`"))?;
                let before = Before {
                    is_taken_over,
                    note,
                    ideas: &self.run.ideas(agent)?,
                };
                optimization::agent_prompt(model, starting, &wanted.area, before)
            }
            harness::Job::Orchestrator => {
                let limits = optimization::Limits {
                    rounds: self.options.rounds,
                    agents: self.settings.agents,
                    agents_in_a_round: self.options.agents_in_a_round,
                    limit: self.settings.entry_limit as u64,
                };
                optimization::orchestrator_prompt(model, starting, limits, is_taken_over, note)
            }
            harness::Job::Report => {
                let last = self.run.last_note()?;
                // The other one is from an agent that has begun the report.
                let notes: Vec<_> = last.as_deref().into_iter().chain(note).collect();
                let notes = (!notes.is_empty()).then(|| notes.join("\n\n"));
                optimization::report_prompt(model, shows_shares, notes.as_deref())
            }
        }
    }
}

fn add<W: Work>(
    round: &Round<'_, '_, Optimization<'_>, W>,
    limit: f64,
    text: &str,
    is_outside: bool,
) -> Result<Place, Stop> {
    round.add(limit, text, is_outside).map_err(|why| match why {
        NotAdded::Stopped(stop) => stop,
        why => Stop::Everyone(format!("there is no place for {text}: {why:?}")),
    })
}

impl Work for Team<'_, '_, '_> {
    /// The text of the place.
    type Left = String;

    const LIMIT_USED: &'static str = harness::LIMIT_USED;

    fn left(&self, place: Place) -> Result<Left<String>, Stop> {
        let is_done = match self.swarm.kind(place) {
            Some(Kind::Outside) => self.run.last_note().map_err(Stop::Run)?.is_some(),
            Some(Kind::Report) => self.run.report().map_err(Stop::Run)?.is_some(),
            _ => false,
        };
        let text = self.swarm.text(place).unwrap_or_default();
        Ok(match is_done {
            true => Left::Nothing(format!("the work is done: {text}")),
            false => Left::Something(text),
        })
    }

    fn assign(
        &self,
        agent: &str,
        place: Place,
        text: &String,
        note: Option<&str>,
    ) -> Result<Prompt, Stop> {
        let job = self.job(place, text);
        let is_taken_over = self.begin(agent, job).map_err(Stop::Run)?;
        self.prompt(agent, job, is_taken_over, note)
            .map_err(Stop::Everyone)
    }

    fn go_on(&self) -> &str {
        optimization::go_on()
    }

    fn ask_for_note(&self) -> &str {
        optimization::ask_for_note()
    }

    /// Only agents with an area. Whether the orchestrator hears of its own limit is not
    /// decided.
    fn before_limit(&self, place: Place) -> Option<BeforeLimit<'_>> {
        let is_inside = self.swarm.kind(place) == Some(Kind::Inside);
        is_inside.then_some(BeforeLimit {
            share: self.options.before_limit_share,
            text: self.before_limit,
        })
    }

    /// An orchestrator that stops without `end_run` hears it once (Q472).
    fn not_done(&self, place: Place) -> Option<&str> {
        let is_orchestrator = self.swarm.kind(place) == Some(Kind::Outside);
        is_orchestrator.then(optimization::not_ended)
    }

    /// The runner has one round for the whole run, so the orchestrator's rounds are counted by
    /// the log. The group is different in all of them.
    fn round_in_name(&self, place: Place) -> Result<usize, Stop> {
        let text = self.swarm.text(place).unwrap_or_default();
        self.run.round_of(self.job(place, &text)).map_err(Stop::Run)
    }

    /// One new orchestrator, whatever [`Settings::attempts`] says (Q389).
    fn replacements(&self, place: Place) -> Option<usize> {
        (self.swarm.kind(place) == Some(Kind::Outside)).then_some(1)
    }

    fn role(&self, place: Place) -> Option<Role> {
        Some(match self.swarm.kind(place) {
            Some(Kind::Outside) => Role::Orchestrator,
            Some(Kind::Report) => Role::Reporter,
            _ => Role::Agent,
        })
    }

    fn process_stopped(&self, agent: &str, by_itself: bool) -> Result<(), Stop> {
        let logged = self.run.process_stopped(agent, by_itself);
        logged.map_err(Stop::Run)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WRITTEN: &str = r#"{"optimization":{"report_written":{"agent":"a","text":"all"}}}"#;
    const ENDED: &str = r#"{"optimization":{"run_ended":{"note":"n"}}}"#;
    const USED: &str = r#"{"runner":"budget_stopped"}"#;
    const RESERVE: &str = r#"{"runner":"reserve_used"}"#;
    const STOPPED: &str = r#"{"runner":{"stopped":{"reason":"stopped by Ctrl-C"}}}"#;

    fn ended(events: &[&str]) -> Result<Ended, String> {
        let lines = events.iter().enumerate().map(|(number, event)| Line {
            number: number as u64,
            milliseconds: 0,
            event: serde_json::from_str(event).unwrap(),
        });
        how_ended(&lines.collect::<Vec<_>>())
    }

    #[test]
    fn a_log_says_how_the_work_has_ended() {
        let began = |previous: Option<f64>| {
            let settings = json!({ "budget": 9.0, "previous_budget": previous, "options": {} });
            let began = json!({
                "version": "1", "model": "m", "cache": "5m", "variables": [],
                "settings": settings,
            });
            json!({ "runner": { "began": began } }).to_string()
        };
        let (start, raised) = (began(None), began(Some(5.0)));
        let (start, raised) = (&*start, &*raised);
        for events in [
            &[start, ENDED, WRITTEN][..],
            // It was killed after the report, or Ctrl-C came before it.
            &[start, ENDED, WRITTEN, start],
            &[start, STOPPED, start, ENDED, WRITTEN],
            &[start, USED, WRITTEN, STOPPED, raised, WRITTEN],
            // Only the end writes these.
            &[start, USED, WRITTEN, STOPPED, raised, "\"ending\""],
            &[start, ENDED, WRITTEN, STOPPED, start, "\"finished\""],
        ] {
            assert_eq!(ended(events), Ok(Ended::Finished), "{events:?}");
        }
        for events in [
            &[start, USED, WRITTEN, STOPPED][..],
            &[start, USED, WRITTEN],
            &[start, USED, RESERVE, STOPPED],
            &[start, USED, WRITTEN, STOPPED, start],
            &[
                start, USED, WRITTEN, STOPPED, raised, USED, WRITTEN, STOPPED,
            ],
        ] {
            assert_eq!(ended(events), Ok(Ended::BudgetUsed), "{events:?}");
        }
        for events in [
            &[][..],
            &[start],
            &[start, STOPPED],
            // The final report is missing.
            &[start, ENDED],
            &[start, ENDED, STOPPED],
            &[start, USED],
            &[start, USED, STOPPED],
            // Nobody knows whether everything was done.
            &[start, ENDED, WRITTEN, STOPPED],
            // Agents can have accepted more since then.
            &[start, USED, WRITTEN, STOPPED, raised],
            &[start, USED, WRITTEN, STOPPED, raised, STOPPED],
            // The report is from before the larger budget.
            &[start, USED, WRITTEN, STOPPED, raised, USED],
            &[start, USED, WRITTEN, STOPPED, raised, USED, STOPPED],
        ] {
            let error = ended(events).expect_err(&format!("{events:?}"));
            assert!(error.contains("--continue"), "{error}");
        }
    }
}
