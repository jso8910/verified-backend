//! The agents that may call tools now, and what each one is doing.
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Instant,
};

/// What an agent is doing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Activity {
    /// The tools that it waits for, and since when.
    pub running: Vec<(String, Instant)>,
    pub last_answer: Option<Instant>,
}

#[derive(Clone, Default)]
pub struct Agents(Arc<Mutex<State>>);

#[derive(Default)]
struct State {
    agents: BTreeMap<String, Agent>,
    next_call: u64,
}

/// Stays here after the agent is removed, because its calls can still run.
#[derive(Default)]
struct Agent {
    is_registered: bool,
    /// By the number of the call.
    running: BTreeMap<u64, (String, Instant)>,
    last_answer: Option<Instant>,
}

impl Agents {
    pub fn register(&self, name: &str) -> Result<(), String> {
        // The name is in a header, in the log and perhaps in the name of a file.
        let is_plain = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
        if name.is_empty() || !name.chars().all(is_plain) {
            return Err(format!(
                "`{name}` cannot be the name of an agent: use letters, digits, `-` and `_`"
            ));
        }
        let mut state = self.state();
        let agent = state.agents.entry(name.into()).or_default();
        if agent.is_registered {
            return Err(format!("the agent {name} is registered already"));
        }
        agent.is_registered = true;
        Ok(())
    }

    pub fn remove(&self, name: &str) {
        if let Some(agent) = self.state().agents.get_mut(name) {
            agent.is_registered = false;
        }
    }

    pub fn is_registered(&self, name: &str) -> bool {
        let state = self.state();
        state.agents.get(name).is_some_and(|a| a.is_registered)
    }

    pub fn activity(&self, name: &str) -> Activity {
        let state = self.state();
        let activity = state.agents.get(name).map(|agent| Activity {
            running: agent.running.values().cloned().collect(),
            last_answer: agent.last_answer,
        });
        activity.unwrap_or_default()
    }

    /// The call runs until the result is dropped. Nothing if the agent may not call.
    pub fn begin(&self, name: &str, tool: &str) -> Option<Running> {
        let mut state = self.state();
        let number = state.next_call;
        state.next_call += 1;
        let agent = state.agents.get_mut(name)?;
        if !agent.is_registered {
            return None;
        }
        agent.running.insert(number, (tool.into(), Instant::now()));
        Some(Running {
            agents: self.clone(),
            name: name.into(),
            number,
        })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        // Each change is complete before anything can panic.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A call of a tool that has no answer yet.
pub struct Running {
    agents: Agents,
    name: String,
    number: u64,
}

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(agent) = self.agents.state().agents.get_mut(&self.name) {
            agent.running.remove(&self.number);
            agent.last_answer = Some(Instant::now());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_registered_agents_call() {
        let agents = Agents::default();
        assert!(agents.begin("a", "check").is_none());
        agents.register("a").unwrap();
        assert!(agents.register("a").is_err());
        assert!(agents.begin("b", "check").is_none());
        for bad in ["", "a b", "a\r\nX-Other: 1", "ä", "../a"] {
            assert!(agents.register(bad).is_err(), "{bad:?}");
        }
        let running = agents.begin("a", "check").unwrap();
        agents.remove("a");
        assert!(!agents.is_registered("a"));
        assert!(agents.begin("a", "check").is_none());
        assert_eq!(agents.activity("a").running.len(), 1, "it still runs");
        agents.register("a").unwrap();
        assert!(agents.is_registered("a"));
        drop(running);
        assert!(agents.activity("a").running.is_empty());
    }

    #[test]
    fn shows_every_running_call() {
        let agents = Agents::default();
        agents.register("a").unwrap();
        assert_eq!(agents.activity("a"), Activity::default());
        let first = agents.begin("a", "check").unwrap();
        let second = agents.begin("a", "check").unwrap();
        let third = agents.begin("a", "submit_rule").unwrap();
        drop(second);
        let activity = agents.activity("a");
        let tools: Vec<_> = activity.running.iter().map(|(tool, _)| &**tool).collect();
        assert_eq!(tools, ["check", "submit_rule"]);
        assert!(activity.last_answer.unwrap() >= activity.running[0].1);
        drop((first, third));
        assert!(agents.activity("a").running.is_empty());
        assert_eq!(agents.activity("b"), Activity::default());
    }
}
