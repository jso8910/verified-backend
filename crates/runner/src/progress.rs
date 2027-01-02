//! What the runner has done until now. Everything here follows from its events in the log
//! of the run, so a run continues in the same way as it would have gone on.
use std::collections::{BTreeMap, BTreeSet};

use harness::log::{Count, RunnerEvent, Tokens};

use crate::{Budget, SecondAttempts, tokens::Weights};

/// A round, and a group in it.
pub type Place = (usize, usize);

#[derive(Default)]
pub struct Progress {
    pub began: Option<Began>,
    pub budget: Option<f64>,
    /// If a part was kept back.
    pub divided: Option<Budget>,
    pub budget_raises: Vec<(f64, f64)>,
    pub budget_stopped: bool,
    /// Then not even the final report goes on, unless the budget is raised.
    pub reserve_used: bool,
    /// The entries that somebody chose for the run, instead of those that are errors.
    pub named: BTreeSet<String>,
    /// The optional entries that agents get because of the search.
    pub optional: BTreeSet<String>,
    /// The entries of each group of each round.
    pub rounds: Vec<Vec<Vec<String>>>,
    /// The places that were added to a round, whose groups are empty then.
    added: BTreeMap<Place, Added>,
    /// The place of the final report, unless agents worked on something else afterwards.
    pub report: Option<Place>,
    /// The rounds that get no more places.
    pub closed: BTreeSet<usize>,
    groups: BTreeMap<Place, Group>,
    agents: BTreeMap<String, Agent>,
    pub pause: Option<Pause>,
    /// The end of the last pause, also if it is over.
    pub last_pause: Option<u64>,
    pub waits: Waits,
    /// The processes whose last message had impossible numbers.
    pub wrong_ends: usize,
    /// The processes after which the count of their agent was not exact.
    pub uncertain_ends: usize,
    /// Agents could change nothing any more. Whether the budget was the reason.
    pub finishing: Option<bool>,
}

/// What stays the same during a run, so that its results can be compared.
#[derive(Clone, Debug, PartialEq)]
pub struct Began {
    pub version: String,
    pub model: String,
    pub cache: String,
    /// Old logs do not have it.
    pub effort: Option<String>,
    /// See [`crate::Settings::only_required`]. Before it existed, nothing was left out.
    pub only_required: bool,
    /// See [`crate::Settings::search`]. Before it existed, no run with agents had a search.
    pub search: bool,
}

#[derive(Clone, Copy)]
pub struct Pause {
    /// In milliseconds since 1970.
    pub until: u64,
    /// Nobody said when the limit ends.
    pub is_guess: bool,
}

/// The times in which an agent sent nothing to the LLM for more than 5 minutes.
#[derive(Clone, Copy, Default)]
pub struct Waits {
    pub count: usize,
    /// The tokens that a cache of 1 hour would have kept.
    pub again: u64,
}

#[derive(Clone, Debug)]
pub struct Added {
    /// In weighted tokens, for all agents of the place together.
    pub limit: f64,
    pub text: String,
    /// It does not count in the number of agents that work at once.
    pub is_outside: bool,
    /// It is not one of the places that a round works on.
    pub is_report: bool,
}

#[derive(Clone, Default)]
pub struct Group {
    /// The agent that works on it.
    pub agent: Option<String>,
    /// From the last agent, for the next one.
    pub note: Option<String>,
    pub failures: usize,
    /// How many of its agents were replaced because their conversation got too long, also if the
    /// session was lost before the note. A crash before the note is only in `failures`.
    pub too_long: usize,
    /// How many agents it had.
    pub agents: usize,
    pub is_ended: bool,
    pub told: Told,
    /// The same for the message that its work is not done.
    pub reminded: Told,
}

/// Whether an agent of a place got a message that comes once.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Told {
    #[default]
    No,
    /// The next process gets the message.
    Next,
    /// It is in a session, like every message with which a process has started. An agent that
    /// takes over afterwards gets the text about the limit with its first message (Q411).
    Yes,
}

#[derive(Clone)]
pub struct Agent {
    place: Place,
    pub system: String,
    pub first_message: String,
    pub session: Option<String>,
    /// All its later processes are only for the note.
    pub is_too_long: bool,
    pub count: Count,
    pub silence: u64,
}

impl Progress {
    pub fn new(events: &[RunnerEvent]) -> Self {
        let mut progress = Self::default();
        events.iter().for_each(|event| progress.add(event));
        progress
    }

    /// All agents that have worked on this place, or do so now.
    pub fn agents_of(&self, place: Place) -> Vec<String> {
        let agents = self.agents.iter();
        let agents = agents.filter(|(_, agent)| agent.place == place);
        agents.map(|(name, _)| name.clone()).collect()
    }

    pub fn add(&mut self, event: &RunnerEvent) {
        match event.clone() {
            RunnerEvent::Began {
                version,
                model,
                cache,
                settings,
                ..
            } => {
                let mut effort = None;
                let mut only_required = false;
                let mut search = false;
                if let Some(settings) = settings {
                    effort = settings.options["effort"].as_str().map(str::to_owned);
                    only_required = settings.options["only_required"] == true;
                    search = settings.options["search"] == true;
                    let named = settings.options["entries"].as_array();
                    let named = named.into_iter().flatten().filter_map(|name| name.as_str());
                    self.named.extend(named.map(str::to_owned));
                    self.budget = Some(settings.budget);
                    if let Some(previous) = settings.previous_budget {
                        self.budget_raises.push((previous, settings.budget));
                        self.budget_stopped = false;
                        self.reserve_used = false;
                    }
                }
                self.began = Some(Began {
                    version,
                    model,
                    cache,
                    effort,
                    only_required,
                    search,
                });
            }
            RunnerEvent::Round {
                groups, optional, ..
            } => {
                self.report = None;
                self.rounds.push(groups);
                self.optional.extend(optional);
            }
            RunnerEvent::Place {
                round,
                group,
                limit,
                text,
                is_outside,
                is_report,
            } => {
                let new = Added {
                    limit,
                    text,
                    is_outside,
                    is_report,
                };
                self.added.insert((round, group), new);
                self.report = is_report.then_some((round, group));
            }
            RunnerEvent::RoundClosed { round } => {
                self.closed.insert(round);
            }
            RunnerEvent::Agent {
                agent,
                round,
                group: number,
                system,
                first_message,
                ..
            } => {
                let place = (round, number);
                let group = self.groups.entry(place).or_default();
                group.agent = Some(agent.clone());
                group.note = None;
                group.agents += 1;
                let new = Agent {
                    place,
                    system,
                    first_message,
                    session: None,
                    is_too_long: false,
                    count: Count::default(),
                    silence: 0,
                };
                self.agents.insert(agent, new);
            }
            RunnerEvent::Session { agent, session } => {
                if let Some(agent) = self.agents.get_mut(&agent) {
                    agent.session = Some(session);
                    let place = agent.place;
                    self.report = self.report.filter(|report| *report == place);
                    let group = self.groups.entry(place).or_default();
                    for told in [&mut group.told, &mut group.reminded] {
                        if *told == Told::Next {
                            *told = Told::Yes;
                        }
                    }
                }
            }
            RunnerEvent::LimitNear { round, group, .. } => {
                self.groups.entry((round, group)).or_default().told = Told::Next;
            }
            RunnerEvent::Reminded { round, group, .. } => {
                self.groups.entry((round, group)).or_default().reminded = Told::Next;
            }
            RunnerEvent::BudgetDivided {
                budget,
                reserve,
                for_a_round,
            } => {
                self.divided = Some(Budget {
                    whole: budget,
                    reserve,
                    for_a_round,
                });
            }
            RunnerEvent::Tokens { agent, count } => {
                if let Some(agent) = self.agents.get_mut(&agent) {
                    agent.count = count;
                }
            }
            RunnerEvent::Wait { again, .. } => {
                self.waits.count += 1;
                self.waits.again += again;
            }
            RunnerEvent::TooLong { agent } => {
                if let Some(agent) = self.agents.get_mut(&agent) {
                    agent.is_too_long = true;
                }
            }
            RunnerEvent::Replaced { agent, note } => {
                if let Some(group) = self.group_of(&agent) {
                    group.agent = None;
                    group.note = note;
                    group.too_long += 1;
                }
            }
            RunnerEvent::Lost { agent, .. } => {
                let is_too_long = self.agents.get(&agent).is_some_and(|a| a.is_too_long);
                if let Some(group) = self.group_of(&agent) {
                    group.agent = None;
                    group.too_long += usize::from(is_too_long);
                }
            }
            RunnerEvent::Failed { agent, .. } => {
                if let Some(group) = self.group_of(&agent) {
                    group.failures += 1;
                    group.agent = None;
                }
            }
            RunnerEvent::GroupEnded { round, group, .. } => {
                self.groups.entry((round, group)).or_default().is_ended = true;
            }
            RunnerEvent::Paused { until, is_guess } => {
                self.pause = Some(Pause { until, is_guess });
                self.last_pause = Some(until);
            }
            RunnerEvent::Unpaused => self.pause = None,
            RunnerEvent::Finishing { is_budget_used } => self.finishing = Some(is_budget_used),
            RunnerEvent::Compared { is_possible, .. } => {
                self.wrong_ends += usize::from(!is_possible);
            }
            RunnerEvent::Silence {
                agent,
                milliseconds,
            } => {
                if let Some(agent) = self.agents.get_mut(&agent) {
                    agent.silence = agent.silence.max(milliseconds);
                }
            }
            RunnerEvent::BudgetStopped => self.budget_stopped = true,
            RunnerEvent::ReserveUsed => {
                self.budget_stopped = true;
                self.reserve_used = true;
            }
            RunnerEvent::CountUncertain { .. } => self.uncertain_ends += 1,
            RunnerEvent::Message { .. } | RunnerEvent::Stopped { .. } => {}
        }
    }

    /// The CLI still requires the recorded budget. Only a separate, explicit raise can
    /// change it, and only after a budget stop.
    pub fn budget_for_resume(
        &self,
        budget: f64,
        raise_to: Option<f64>,
    ) -> Result<(f64, Option<f64>), String> {
        let old = self.budget.unwrap_or(budget);
        if budget != old {
            return Err(format!(
                "--budget must match the recorded budget of {old}. Use --raise-budget-to to raise it"
            ));
        }
        let Some(new) = raise_to else {
            return Ok((old, None));
        };
        if !self.budget_stopped {
            return Err("only a run stopped by its budget can use --raise-budget-to".into());
        }
        if !new.is_finite() || new <= old {
            return Err(format!("--raise-budget-to must be greater than {old}"));
        }
        Ok((new, Some(old)))
    }

    fn group_of(&mut self, agent: &str) -> Option<&mut Group> {
        let place = self.agents.get(agent)?.place;
        self.groups.get_mut(&place)
    }

    pub fn group(&self, place: Place) -> Group {
        self.groups.get(&place).cloned().unwrap_or_default()
    }

    pub fn agent(&self, name: &str) -> &Agent {
        &self.agents[name]
    }

    /// The groups of the last round that still need an agent.
    pub fn open_groups(&self) -> Vec<Place> {
        let Some(round) = self.rounds.len().checked_sub(1) else {
            return vec![];
        };
        let places = (0..self.rounds[round].len()).map(|group| (round, group));
        places
            .filter(|place| !self.group(*place).is_ended)
            .collect()
    }

    /// Fails if this is not the division that the log has. Only a raise, which the log has
    /// too, changes the budget, and nothing changes the reserve: agents would get a part of it.
    pub fn check_division(&self, new: &Budget) -> Result<(), String> {
        let Budget {
            whole,
            reserve,
            for_a_round,
        } = *new;
        let is_right = reserve >= 0.0 && for_a_round >= 0.0 && reserve + for_a_round <= whole;
        if new.is_divided() && !(is_right && whole.is_finite() && reserve < whole) {
            return Err(format!("the budget cannot be divided like this: {new:?}"));
        }
        let old = self.divided;
        let before = self.budget.or(old.map(|old| old.whole));
        let is_same = before.is_none_or(|before| before == whole)
            && old.is_none_or(|old| (old.reserve, old.for_a_round) == (reserve, for_a_round));
        match is_same {
            true => Ok(()),
            false => Err(format!(
                "the run cannot continue with {new:?}: its budget was {before:?}, divided as {old:?}"
            )),
        }
    }

    /// How many places this round has got, with those of final reports.
    pub fn count_added(&self, round: usize) -> usize {
        self.added.range((round, 0)..=(round, usize::MAX)).count()
    }

    /// The places that were added to this round, in their order, without final reports.
    pub fn added_to(&self, round: usize) -> impl Iterator<Item = (Place, &Added)> {
        let added = self.added.range((round, 0)..=(round, usize::MAX));
        let added = added.filter(|(_, added)| !added.is_report);
        added.map(|(place, added)| (*place, added))
    }

    pub fn added(&self, place: Place) -> Option<&Added> {
        self.added.get(&place)
    }

    /// Those that have not ended.
    pub fn open_added(&self, round: usize) -> impl Iterator<Item = (Place, &Added)> {
        self.added_to(round)
            .filter(|(place, _)| !self.groups.get(place).is_some_and(|group| group.is_ended))
    }

    /// The tokens of all agents that work on these groups.
    pub fn tokens(&self, is_counted: impl Fn(Place) -> bool) -> Tokens {
        let agents = self.agents.values();
        let agents = agents.filter(|agent| is_counted(agent.place));
        agents.map(|agent| agent.count.total).sum()
    }

    /// What the agents of the second round did. `is_covered` is for the name of an entry.
    pub fn second_attempts(
        &self,
        weights: &Weights,
        is_covered: impl Fn(&str) -> bool,
    ) -> SecondAttempts {
        let entries: Vec<_> = self.rounds.get(1).into_iter().flatten().flatten().collect();
        SecondAttempts {
            entries: entries.len(),
            solved: entries.iter().filter(|name| is_covered(name)).count(),
            spent: weights.of(self.tokens(|(round, _)| round == 1)),
        }
    }

    /// The same tokens if everything had been in a cache for 1 hour.
    pub fn tokens_with_one_hour(&self) -> Tokens {
        let tokens = self.tokens(|_| true);
        let again = self.waits.again.min(tokens.cache_write());
        Tokens {
            cache_read: tokens.cache_read + again,
            cache_write_5_minutes: 0,
            cache_write_1_hour: tokens.cache_write() - again,
            ..tokens
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(name: &str, round: usize) -> RunnerEvent {
        RunnerEvent::Agent {
            agent: name.into(),
            round,
            group: 0,
            system: String::new(),
            first_message: String::new(),
            tools: String::new(),
        }
    }

    #[test]
    fn failed_agents_leave_the_group_without_a_session() {
        let progress = Progress::new(&[
            agent("first", 0),
            RunnerEvent::Session {
                agent: "first".into(),
                session: "old".into(),
            },
            RunnerEvent::Failed {
                agent: "first".into(),
                reason: "crash".into(),
            },
        ]);
        let group = progress.group((0, 0));
        assert_eq!(group.failures, 1);
        assert!(group.agent.is_none());
        assert!(!group.is_ended);
    }

    #[test]
    fn the_token_total_includes_every_agents_unfinished_answer() {
        let mut events = vec![agent("a", 0), agent("b", 0)];
        for (agent, characters) in [("a", 30), ("b", 60)] {
            let mut counter = crate::tokens::Counter::default();
            counter.begin("answer", Tokens::default(), 0);
            counter.part(characters);
            events.push(RunnerEvent::Tokens {
                agent: agent.into(),
                count: counter.count(),
            });
        }
        let progress = Progress::new(&events);
        assert_eq!(progress.tokens(|_| true).output, 30);
    }

    #[test]
    fn only_an_explicit_raise_can_change_a_used_budget() {
        let mut progress = Progress {
            budget: Some(100.0),
            ..Progress::default()
        };
        assert!(progress.budget_for_resume(100.0, Some(200.0)).is_err());
        progress.add(&RunnerEvent::BudgetStopped);
        assert_eq!(progress.budget_for_resume(100.0, None), Ok((100.0, None)));
        assert!(progress.budget_for_resume(200.0, None).is_err());
        for too_little in [50.0, 100.0] {
            assert!(progress.budget_for_resume(100.0, Some(too_little)).is_err());
        }
        assert_eq!(
            progress.budget_for_resume(100.0, Some(200.0)),
            Ok((200.0, Some(100.0)))
        );
        progress.add(&RunnerEvent::Began {
            version: "1".into(),
            model: "model".into(),
            cache: "5m".into(),
            variables: vec![],
            settings: Some(harness::log::RunnerSettings {
                budget: 200.0,
                previous_budget: Some(100.0),
                options: serde_json::Value::Null,
            }),
        });
        assert!(!progress.budget_stopped);
        assert_eq!(progress.budget_raises, [(100.0, 200.0)]);
        assert_eq!(progress.budget_for_resume(200.0, None), Ok((200.0, None)));
    }

    #[test]
    fn a_cache_of_one_hour_costs_more_to_write_but_is_written_less_often() {
        let tokens = |name: &str, cache_write_5_minutes| RunnerEvent::Tokens {
            agent: name.into(),
            count: Count {
                total: Tokens {
                    cache_read: 1000,
                    cache_write_5_minutes,
                    ..Tokens::default()
                },
                ..Count::default()
            },
        };
        let wait = |again| RunnerEvent::Wait {
            agent: "a".into(),
            milliseconds: 1,
            again,
        };
        let progress = Progress::new(&[
            agent("a", 0),
            tokens("a", 100),
            // The last number counts.
            tokens("a", 700),
            wait(400),
            agent("b", 1),
            tokens("b", 50),
            wait(0),
        ]);
        assert_eq!(progress.tokens(|(round, _)| round == 1).cache_write(), 50);
        assert_eq!((progress.waits.count, progress.waits.again), (2, 400));
        let expected = Tokens {
            cache_read: 2400,
            cache_write_1_hour: 350,
            ..Tokens::default()
        };
        assert_eq!(progress.tokens_with_one_hour(), expected);
    }
}
