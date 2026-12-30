//! What the runner has done until now. Everything here follows from its events in the log
//! of the run, so a run continues in the same way as it would have gone on.
use std::collections::BTreeMap;

use harness::log::{Count, RunnerEvent, Tokens};

/// A round, and a group in it.
pub type Place = (usize, usize);

#[derive(Default)]
pub struct Progress {
    pub began: Option<Began>,
    /// The entries of each group of each round.
    pub rounds: Vec<Vec<Vec<String>>>,
    groups: BTreeMap<Place, Group>,
    agents: BTreeMap<String, Agent>,
    pub pause: Option<Pause>,
    /// The end of the last pause, also if it is over.
    pub last_pause: Option<u64>,
    pub waits: Waits,
    /// The processes whose last message had impossible numbers.
    pub wrong_ends: usize,
    /// Agents could change nothing any more. Whether the budget was the reason.
    pub finishing: Option<bool>,
}

/// What stays the same during a run, so that its results can be compared.
#[derive(Clone, Debug, PartialEq)]
pub struct Began {
    pub version: String,
    pub model: String,
    pub cache: String,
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

#[derive(Clone, Default)]
pub struct Group {
    /// The agent that works on it.
    pub agent: Option<String>,
    /// From the last agent, for the next one.
    pub note: Option<String>,
    pub failures: usize,
    /// How many agents it had.
    pub agents: usize,
    pub is_ended: bool,
}

#[derive(Clone)]
pub struct Agent {
    place: Place,
    pub system: String,
    pub first_message: String,
    pub session: Option<String>,
    pub count: Count,
}

impl Progress {
    pub fn new(events: &[RunnerEvent]) -> Self {
        let mut progress = Self::default();
        events.iter().for_each(|event| progress.add(event));
        progress
    }

    pub fn add(&mut self, event: &RunnerEvent) {
        match event.clone() {
            RunnerEvent::Began {
                version,
                model,
                cache,
                ..
            } => {
                self.began = Some(Began {
                    version,
                    model,
                    cache,
                });
            }
            RunnerEvent::Round { groups, .. } => self.rounds.push(groups),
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
                    count: Count::default(),
                };
                self.agents.insert(agent, new);
            }
            RunnerEvent::Session { agent, session } => {
                if let Some(agent) = self.agents.get_mut(&agent) {
                    agent.session = Some(session);
                }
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
            RunnerEvent::Replaced { agent, note } => {
                if let Some(group) = self.group_of(&agent) {
                    group.agent = None;
                    group.note = note;
                }
            }
            RunnerEvent::Lost { agent, .. } => {
                if let Some(group) = self.group_of(&agent) {
                    group.agent = None;
                }
            }
            RunnerEvent::Failed { agent, .. } => {
                if let Some(group) = self.group_of(&agent) {
                    group.failures += 1;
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
            RunnerEvent::Message { .. } | RunnerEvent::Stopped { .. } => {}
        }
    }

    fn group_of(&mut self, agent: &str) -> Option<&mut Group> {
        let place = self.agents.get(agent)?.place;
        self.groups.get_mut(&place)
    }

    pub fn group(&self, place: Place) -> Group {
        self.groups.get(&place).cloned().unwrap_or_default()
    }

    pub fn agent(&self, name: &str) -> Agent {
        self.agents[name].clone()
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

    /// The tokens of all agents that work on these groups.
    pub fn tokens(&self, is_counted: impl Fn(Place) -> bool) -> Tokens {
        let agents = self.agents.values();
        let agents = agents.filter(|agent| is_counted(agent.place));
        agents.map(|agent| agent.count.total).sum()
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

    #[test]
    fn a_cache_of_one_hour_costs_more_to_write_but_is_written_less_often() {
        let agent = |name: &str, round| RunnerEvent::Agent {
            agent: name.into(),
            round,
            group: 0,
            system: String::new(),
            first_message: String::new(),
            tools: String::new(),
        };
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
