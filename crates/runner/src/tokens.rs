//! Counting tokens, and what they cost of the budget.
use std::collections::BTreeMap;

use harness::log::Tokens;

/// What a token costs, compared with one of new input. Each model has its own values:
/// "Costs of the models" in `docs/next-steps.md`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Weights {
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
    pub cache_write_5_minutes: f64,
    pub cache_write_1_hour: f64,
}

impl Weights {
    pub fn of(&self, tokens: Tokens) -> f64 {
        tokens.input as f64 * self.input
            + tokens.output as f64 * self.output
            + tokens.cache_read as f64 * self.cache_read
            + tokens.cache_write_5_minutes as f64 * self.cache_write_5_minutes
            + tokens.cache_write_1_hour as f64 * self.cache_write_1_hour
    }
}

/// Counts the tokens of one agent, over all processes that continue its session.
///
/// The messages during a process have exact numbers for the input, but not for the output.
/// The last message has all of them. It can also include earlier processes of the session:
/// Claude Code (since 2.1.277) adds what it saved when the last one ended normally. Nothing
/// in the message says whether it did, so the counter compares it with the other messages.
#[derive(Clone, Debug, Default)]
pub struct Counter {
    /// Everything before the answers in `answers`.
    before: Tokens,
    /// The last numbers that Claude Code gave for the whole session.
    reported: Tokens,
    /// By the ID of the answer, because an answer can come in several messages.
    answers: BTreeMap<String, Tokens>,
    /// The ID of the last answer.
    last: String,
}

impl Counter {
    /// Continues with what the log says about this agent.
    pub fn new(before: Tokens, reported: Tokens) -> Self {
        Self {
            before,
            reported,
            ..Self::default()
        }
    }

    /// A later message about the same answer can only have higher numbers.
    pub fn add(&mut self, id: &str, tokens: Tokens) {
        let old = self.answers.entry(id.into()).or_default();
        *old = old.zip(tokens, u64::max);
        self.last = id.into();
    }

    /// How long the conversation was at the last answer, with this answer.
    pub fn conversation(&self) -> u64 {
        let last = self.answers.get(&self.last).copied().unwrap_or_default();
        last.input + last.cache_read + last.cache_write() + last.output
    }

    pub fn total(&self) -> Tokens {
        self.before + self.counted()
    }

    pub fn reported(&self) -> Tokens {
        self.reported
    }

    fn counted(&self) -> Tokens {
        self.answers.values().copied().sum()
    }

    /// Corrects the count with the last message of a process. Returns whether its numbers
    /// can be right. If not, the count stays as it is.
    ///
    /// The message includes at least the input of all answers of this process. So what was
    /// saved from earlier processes is the largest possible number that leaves room for it.
    pub fn correct(&mut self, reported: Tokens) -> bool {
        let counted = self.counted();
        let earlier = [self.before, self.reported, Tokens::default()];
        let new = earlier.into_iter().find_map(|earlier| {
            let new = reported.zip(earlier, u64::saturating_sub);
            includes(reported, earlier + counted).then_some(new)
        });
        let total = self.before + new.unwrap_or(counted);
        *self = Self::new(total, new.map_or(self.reported, |_| reported));
        new.is_some()
    }
}

/// Compares only the input, because the output of messages is not exact.
fn includes(all: Tokens, part: Tokens) -> bool {
    all.input >= part.input
        && all.cache_read >= part.cache_read
        && all.cache_write() >= part.cache_write()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens(input: u64, output: u64, cache_read: u64, cache_write_1_hour: u64) -> Tokens {
        Tokens {
            input,
            output,
            cache_read,
            cache_write_1_hour,
            ..Tokens::default()
        }
    }

    #[test]
    fn each_kind_of_token_has_its_weight() {
        let weights = Weights {
            input: 1.0,
            output: 5.0,
            cache_read: 0.05,
            cache_write_5_minutes: 1.25,
            cache_write_1_hour: 2.0,
        };
        let tokens = Tokens {
            input: 1000,
            output: 100,
            cache_read: 20_000,
            cache_write_5_minutes: 400,
            cache_write_1_hour: 300,
        };
        let expected = 1000.0 + 500.0 + 1000.0 + 500.0 + 600.0;
        assert!((weights.of(tokens) - expected).abs() < 1e-6);
    }

    #[test]
    fn an_answer_in_several_messages_counts_once() {
        let mut counter = Counter::default();
        counter.add("a", tokens(1, 1, 100, 10));
        counter.add("a", tokens(1, 1, 100, 10));
        counter.add("b", tokens(2, 1, 110, 10));
        counter.add("a", tokens(1, 3, 100, 10));
        assert_eq!(counter.total(), tokens(3, 4, 210, 20));
        assert_eq!(counter.conversation(), 1 + 3 + 100 + 10);
        assert!(counter.correct(tokens(3, 500, 210, 20)));
        assert_eq!(counter.total(), tokens(3, 500, 210, 20));
    }

    /// A first process that ended normally, and then a second one.
    fn second_process() -> Counter {
        let mut counter = Counter::default();
        counter.add("a", tokens(10, 1, 100, 50));
        assert!(counter.correct(tokens(10, 70, 100, 50)));
        counter.add("b", tokens(5, 1, 150, 20));
        assert_eq!(counter.total(), tokens(15, 71, 250, 70));
        counter
    }

    #[test]
    fn the_end_of_a_continued_session_may_or_may_not_include_the_start() {
        let expected = tokens(15, 100, 250, 70);
        for reported in [expected, tokens(5, 30, 150, 20)] {
            let mut counter = second_process();
            assert!(counter.correct(reported));
            assert_eq!(counter.total(), expected);
        }
    }

    #[test]
    fn a_killed_process_is_neither_lost_nor_counted_twice() {
        // The second process is killed, so only the first one was saved.
        let second = second_process();
        let mut third = Counter::new(second.total(), second.reported());
        third.add("c", tokens(1, 1, 170, 5));
        assert!(third.correct(tokens(11, 90, 270, 55)));
        // 71 before, and 90 - 70 for the third one.
        assert_eq!(third.total(), tokens(16, 91, 420, 75));
    }

    #[test]
    fn wrong_numbers_at_the_end_never_reduce_the_count() {
        for wrong in [
            Tokens::default(),
            tokens(4, 9, 150, 20),
            tokens(5, 9, 0, 20),
            tokens(5, 9, 150, 19),
        ] {
            let mut counter = second_process();
            assert!(!counter.correct(wrong), "{wrong:?}");
            assert_eq!(counter.total(), tokens(15, 71, 250, 70));
            assert_eq!(counter.reported(), tokens(10, 70, 100, 50));
        }
    }

    #[test]
    fn answers_after_a_correction_count_too() {
        let mut counter = second_process();
        assert!(counter.correct(tokens(15, 100, 250, 70)));
        counter.add("c", tokens(1, 1, 1, 1));
        assert_eq!(counter.total(), tokens(16, 101, 251, 71));
    }
}
