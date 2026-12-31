//! How long the solver may take for what the search asks it.
use std::time::Duration;

use prover::{Decision, Times};

/// How long the solver may take for one candidate, if nobody says otherwise. With it,
/// everything was decided on all eight ISAs, also on a very busy computer.
pub const LIMIT: Duration = Duration::from_secs(60);
/// The same for all proofs of one pattern together.
pub const PATTERN_LIMIT: Duration = Duration::from_secs(10 * 60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// For one candidate.
    pub candidate: Duration,
    /// For all proofs of one pattern together, without the time between them. The proof
    /// that uses it up goes on until its own limit, and no new one starts.
    pub pattern: Duration,
}

/// The limit for one candidate, with the default for a pattern.
impl From<Duration> for Limits {
    fn from(candidate: Duration) -> Self {
        Self {
            candidate,
            pattern: PATTERN_LIMIT,
        }
    }
}

impl Limits {
    /// For the next proof of a pattern whose proofs have taken `used` so far. `None` if
    /// none may start any more.
    pub(crate) fn next(&self, used: Duration) -> Option<Duration> {
        (used < self.pattern).then_some(self.candidate)
    }

    /// Why a candidate without a proof is not decided.
    pub(crate) fn is_over(&self) -> String {
        format!(
            "the {} seconds for all proofs of this pattern together were over",
            self.pattern.as_secs()
        )
    }
}

/// The solver's time for one candidate: whether the rule is right, and whether its result
/// may be in the stack pointer.
pub(crate) fn solver_time(decision: &Decision) -> Duration {
    let sum = |times: &Times| {
        let parts = [times.bits, times.whole_numbers];
        parts.into_iter().flatten().sum::<Duration>()
    };
    let stack_pointer = decision.stack_pointer.iter().flatten();
    sum(&decision.times) + stack_pointer.map(|(_, times)| sum(times)).sum::<Duration>()
}

#[cfg(test)]
mod tests {
    use prover::Answer;

    use super::*;

    /// Both methods and both questions count.
    #[test]
    fn adds_every_time_of_the_solver() {
        let times = |bits, whole: Option<u64>| Times {
            bits: Some(Duration::from_secs(bits)),
            whole_numbers: whole.map(Duration::from_secs),
        };
        let mut decision = Decision {
            tested: Ok(Default::default()),
            answer: Answer::Proved,
            times: times(1, Some(2)),
            stack_pointer: Some(Ok((Answer::Proved, times(4, None)))),
        };
        assert_eq!(solver_time(&decision), Duration::from_secs(7));
        decision.stack_pointer = None;
        assert_eq!(solver_time(&decision), Duration::from_secs(3));
    }
}
